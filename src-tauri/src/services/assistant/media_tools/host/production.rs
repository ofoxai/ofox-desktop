//! A project approval belongs to one saved revision. It cannot be supplied
//! through a tool call or inferred from the conversation's permission mode.
mod controls;
mod frames;
mod guide;
mod local;
#[cfg(test)]
mod mixed_tests;
mod narration;
mod restart;
mod retake;
mod sequence;
use super::*;
use crate::services::assistant::{
    types::{id, DeleteRequest, VideoProject, VideoShot},
    video_budget::{amount, money, project_index, Budget, Frame, ReviewState, LOCAL_MODEL, STALE},
};

fn replace_budget(
    record: &mut SessionRecord,
    mid: &str,
    apex: &str,
    expected: &str,
    next: Budget,
) -> Result<(), String> {
    let index = project_index(record, mid, apex)?;
    let project = record.messages[index].video_project.as_mut().ok_or(STALE)?;
    // Both approvals authorize the same immutable cut. A local edit that
    // arrives during repricing must win before the remote submission.
    let submitting = next
        .filming
        .as_ref()
        .is_some_and(|f| matches!(f.state.as_str(), "submitting" | "assembling" | "narrating"))
        || next
            .review
            .as_ref()
            .is_some_and(|r| r.state == ReviewState::Making);
    if submitting && !crate::services::assistant::video_cut::can_finish_production(project) {
        return Err("assistant_video_existing_edit".into());
    }
    if next.retakes.last().is_some_and(|r| {
        r.status == "submitting"
            && project
                .timeline
                .as_ref()
                .is_none_or(|t| t.version != r.offer.timeline_version)
    }) {
        return Err(STALE.into());
    }
    if project
        .production
        .as_ref()
        .is_none_or(|b| b.version != expected)
        || project.input_ids != next.input_ids
    {
        return Err(STALE.into());
    }
    project.production = Some(next);
    Ok(())
}

fn description(plan: &VideoProject, shot: &VideoShot, imported: bool) -> String {
    let concept = plan
        .direction
        .as_ref()
        .and_then(|d| d.concepts.get(d.recommended))
        .map(|c| c.premise.as_str())
        .unwrap_or("");
    let context = [plan.title.as_str(), concept]
        .into_iter()
        .filter(|v| *v != "…" && plan.matches_cast(&shot.id, v))
        .collect::<Vec<_>>()
        .join("\n");
    let mut description =
        crate::services::assistant::video_budget::product::describe(plan, shot, &context, imported);
    if let Some(notes) = plan.visual_notes(&shot.id, imported) {
        description
            .push_str("\nVisual references for this shot. Keep approved source constraints.\n");
        description.push_str(&notes);
    }
    description
}

fn preview_prompt(plan: &VideoProject, shot: &VideoShot) -> String {
    let scene = description(plan, shot, false);
    if plan.noncommercial_script() {
        format!("Draw the opening frame of this scene. No added lettering.\n{scene}")
    } else {
        format!("Draw the opening frame of this commercial shot. Preserve the supplied product, markings and proportions. No added lettering.\n{scene}")
    }
}

fn next_starts_on_original(
    plan: &VideoProject,
    budget: &Budget,
    frame: &Frame,
    index: usize,
) -> bool {
    // Retakes must use the saved edit, not the original storyboard order.
    if budget
        .filming
        .as_ref()
        .is_some_and(|f| f.state == "completed")
    {
        return plan.timeline.as_ref().is_some_and(|cut| {
            cut.clips.windows(2).any(|pair| {
                pair[0].shot_id == frame.shot_id
                    && pair[1].source_id.as_ref() == Some(&frame.attachment_id)
                    && pair[1].start_frame == 0
                    && pair[1].photo_move.is_some_and(|m| m.start_zoom == 100)
            })
        });
    }
    let Some(next) = budget.review.as_ref().and_then(|r| r.frames.get(index + 1)) else {
        return false;
    };
    next.attachment_id == frame.attachment_id
        && budget.rows.get(index + 1).is_some_and(|row| {
            row.shot_id == next.shot_id
                && row
                    .local_motion
                    .as_ref()
                    .is_some_and(|m| matches!(m.kind.as_str(), "still" | "push" | "ambient"))
        })
}

fn video_prompt(
    plan: &VideoProject,
    budget: &Budget,
    shot: &VideoShot,
    frame: &Frame,
    index: usize,
    imported: bool,
) -> String {
    let opening = if plan.noncommercial_script() {
        "Create one continuous shot. Preserve the approved frame's subjects and composition."
    } else {
        "Create one continuous commercial shot. Preserve the product and its markings from the approved frame."
    };
    let mut prompt = format!("{opening}\n{}", description(plan, shot, imported));
    if frame.end_id.is_none() && (imported || !plan.standalone_script()) {
        // A conditional cue keeps deliberate camera and subject motion available.
        prompt.push_str(
            "\nIf the sole motion is a subtle background light change, keep camera, subject, reflections and exposure fixed and vary existing light without bloom or spill.",
        );
        if next_starts_on_original(plan, budget, frame, index) {
            prompt.push_str(
                " The next shot starts on this same still. Unless directed otherwise, settle back to its exact framing and brightness before the cut.",
            );
        }
    }
    prompt
}

impl AssistantHost {
    // Repricing and local assembly both publish a new, versioned checkpoint
    // without opening a paid media run.
    async fn save_checkpoint(
        self: &Arc<Self>,
        identity: &Identity,
        a: &DeleteRequest,
        mid: &str,
        plan: &VideoProject,
        next: Budget,
    ) -> Result<Budget, String> {
        let generation = a.expected_generation;
        self.ensure_current(identity, generation).await?;
        let store = self.store(&identity.owner)?;
        let previous = plan.production.as_ref().ok_or(STALE)?.version.clone();
        let host = self.clone();
        let (sid, mid, apex) = (a.session_id.clone(), mid.to_owned(), identity.apex.clone());
        blocking(move || {
            store.mutate(&sid, |record| {
                host.admit(generation)?;
                if record.session.active_run.is_some() {
                    return Err(STALE.into());
                }
                replace_budget(record, &mid, &apex, &previous, next.clone())?;
                Ok(next)
            })
        })
        .await
    }

    async fn project_run(
        self: &Arc<Self>,
        identity: Identity,
        a: DeleteRequest,
        mid: &str,
        plan: &VideoProject,
        budget: &Budget,
    ) -> Result<Arc<RunControl>, String> {
        self.ensure_idle(&a.session_id)?;
        let previous = plan.production.as_ref().ok_or(STALE)?.version.clone();
        let next = budget.clone();
        let record = blocking({
            let store = self.store(&identity.owner)?;
            let sid = a.session_id.clone();
            move || store.load_record(&sid)
        })
        .await?;
        let message = mid.to_owned();
        let apex = identity.apex.clone();
        self.start_direct_media(
            identity,
            a.expected_generation,
            (&a.session_id, &id(), mid),
            &record,
            move |record| replace_budget(record, &message, &apex, &previous, next),
        )
        .await
    }

    async fn save_project(&self, run: &Arc<RunControl>, budget: &Budget) -> Result<(), String> {
        let store = self.store(&run.identity.owner)?;
        let run = run.clone();
        let next = budget.clone();
        blocking(move || {
            store.mutate(&run.session_id, |record| {
                still_running(record, &run)?;
                replace_budget(
                    record,
                    &run.message_id,
                    &run.identity.apex,
                    &next.version.clone(),
                    next,
                )
            })
        })
        .await
    }

    pub(in crate::services::assistant) async fn produce_preview(
        self: &Arc<Self>,
        identity: Identity,
        a: DeleteRequest,
        mid: String,
        plan: VideoProject,
        mut budget: Budget,
        photo: Option<String>,
    ) -> Result<Budget, String> {
        if budget.rows.iter().any(|row| row.is_local()) {
            return Err(STALE.into());
        }
        let generation = a.expected_generation;
        // A large cast in a late shot must fail before the first paid image.
        for shot in &plan.shots {
            prompt(&preview_prompt(&plan, shot))?;
        }
        let run = self.project_run(identity, a, &mid, &plan, &budget).await?;
        let work = self
            .preview_images(&run, generation, &plan, &mut budget, photo)
            .await;
        if let Some(review) = budget.review.as_mut() {
            review.state = if work.is_ok() {
                ReviewState::Ready
            } else {
                ReviewState::Paused
            };
        }
        let saved = self.save_project(&run, &budget).await;
        self.end_regeneration(&run, work.is_ok() && saved.is_ok())
            .await;
        saved?;
        self.ensure_current(&run.identity, generation).await?;
        Ok(budget)
    }

    async fn preview_images(
        &self,
        run: &Arc<RunControl>,
        generation: u64,
        plan: &VideoProject,
        budget: &mut Budget,
        photo: Option<String>,
    ) -> Result<(), String> {
        let preview_limit = amount(budget.preview_usd.as_deref().ok_or(STALE)?)?;
        let model_id = budget.preview_model.clone().ok_or(STALE)?;
        for (shot, row) in plan.shots.iter().zip(&budget.rows) {
            let photo = budget
                .product
                .as_ref()
                .and_then(|p| p.source(&shot.id))
                .or(photo.as_deref());
            let catalog = self.models(&run.identity.apex).await?;
            let model = catalog
                .models
                .iter()
                .find(|m| m.id == model_id && m.kind == Kind::Image)
                .ok_or(STALE)?;
            let caps = model.image.as_ref().ok_or(STALE)?;
            let cost = media::cost(caps, &Value::Null, 1, photo.is_some()).ok_or(STALE)?;
            let spent = amount(&budget.review.as_ref().ok_or(STALE)?.spent_usd)?;
            let subtotal = spent.checked_add(cost).ok_or(STALE)?;
            if subtotal > preview_limit
                || cost.checked_mul((plan.shots.len() as u64).into()) != Some(preview_limit)
            {
                return Err(STALE.into());
            }
            let aspect = row
                .selected
                .as_ref()
                .and_then(|c| c.aspect_ratio.as_ref())
                .filter(|v| caps.aspect_ratios.contains(v));
            let args: ImageArgs = serde_json::from_value(json!({
                "model":model_id,
                "prompt":preview_prompt(plan,shot),
                "image_ids":photo.into_iter().collect::<Vec<_>>(),
                "aspect_ratio":aspect,
            }))
            .map_err(|_| STALE)?;
            let (prompt, params) = image_request(model, None, &args, 0)?;
            self.ensure_current(&run.identity, generation).await?;
            self.validate_run(run)?;
            let prompt = scrub_secrets(&prompt, &run.secrets());
            let result = self
                .make_image(
                    run,
                    (&run.message_id, &format!("preview-{}", id())),
                    model,
                    &prompt,
                    &params,
                    None,
                )
                .await
                .map_err(|(e, _)| e)?;
            let receipt = amount(result["estimatedCostUsd"].as_str().ok_or(STALE)?)?;
            let review = budget.review.as_mut().ok_or(STALE)?;
            review.spent_usd = money(spent.checked_add(receipt).ok_or(STALE)?);
            let file = result["files"]
                .as_array()
                .filter(|v| v.len() == 1)
                .and_then(|v| v[0]["id"].as_str())
                .ok_or(STALE)?;
            review.frames.push(Frame {
                shot_id: shot.id.clone(),
                attachment_id: file.into(),
                end_id: None,
            });
            if receipt > cost {
                return Err(STALE.into());
            }
            self.save_project(run, budget).await?;
        }
        Ok(())
    }
}

use crate::services::assistant::video_budget::{Filming, MotionGuide, ShotJob};

impl AssistantHost {
    async fn prepare_project_shot(
        &self,
        identity: &Identity,
        authority: &DeleteRequest,
        mid: &str,
        plan: &VideoProject,
        budget: &Budget,
        index: usize,
    ) -> Result<PreparedVideo, String> {
        let review = budget
            .review
            .as_ref()
            .filter(|r| r.state == ReviewState::Ready && r.frames.len() == plan.shots.len())
            .ok_or(STALE)?;
        let shot = plan.shots.get(index).ok_or(STALE)?;
        let row = budget
            .rows
            .get(index)
            .filter(|r| r.shot_id == shot.id && !r.is_local())
            .ok_or(STALE)?;
        let choice = row
            .selected
            .as_ref()
            .filter(|choice| choice.model != LOCAL_MODEL)
            .ok_or(STALE)?;
        let frame = review
            .frames
            .get(index)
            .filter(|f| f.shot_id == shot.id)
            .ok_or(STALE)?;
        let ids: Vec<_> = std::iter::once(&frame.attachment_id)
            .chain(frame.end_id.iter())
            .cloned()
            .collect();
        let mut record = blocking({
            let store = self.store(&identity.owner)?;
            let sid = authority.session_id.clone();
            move || store.load_record(&sid)
        })
        .await?;
        project_index(&record, mid, &identity.apex)?;
        // An imported frame remains project-private. Only this in-memory
        // validation view may use a reviewed still in its own shot.
        // The last model used for a keyframe says nothing about other shots.
        let mut imported = false;
        for aid in &ids {
            let input = record
                .attachments
                .iter_mut()
                .find(|f| &f.id == aid)
                .ok_or(STALE)?;
            if input.origin.as_deref() == Some("video-input")
                && input.source_message_id.as_deref() == Some(mid)
                && input
                    .details
                    .as_ref()
                    .is_none_or(|d| d.get("videoLayer").is_none())
                && materials::Kind::of_mime(&input.mime_type) == Some(materials::Kind::Image)
            {
                imported = true;
                input.origin = None;
            }
        }
        let args = VideoArgs {
            model: Some(choice.model.clone()),
            duration: Some(shot.duration.into()),
            resolution: Some(choice.resolution.clone()),
            aspect_ratio: choice.aspect_ratio.clone(),
            generate_audio: Some(choice.generate_audio),
            material_ids: ids,
            material_use: materials::Use::Frames,
            prompt: video_prompt(plan, budget, shot, frame, index, imported),
        };
        let prepared = self
            .prepare_video_shot(identity, record, None, args)
            .await?;
        if prepared.model != choice.model
            || prepared.request.first_frame_id.as_ref() != Some(&frame.attachment_id)
            || prepared.request.last_frame_id != frame.end_id
            || prepared.request.resolution != choice.resolution
            || prepared.request.aspect_ratio != choice.aspect_ratio
            || prepared.request.generate_audio != choice.generate_audio
        {
            return Err(STALE.into());
        }
        Ok(prepared)
    }

    /// A missing later still must not cost the user a successful first shot.
    async fn check_review_files(
        self: &Arc<Self>,
        identity: &Identity,
        authority: &DeleteRequest,
        mid: &str,
        project: &VideoProject,
        retake: Option<&str>,
    ) -> Result<(), String> {
        use crate::services::assistant::video_cut::continuity::still_checks;
        let previous = project.production.as_ref().ok_or(STALE)?;
        let checks = still_checks(project, retake)?;
        let local = checks.sources;
        if !local.is_empty() {
            self.check_local_sources(authority, mid, &local).await?;
        } else if retake.is_some() {
            return Ok(());
        }
        let store = self.store(&identity.owner)?;
        let sid = authority.session_id.clone();
        let apex = identity.apex.clone();
        let mid = mid.to_owned();
        let version = previous.version.clone();
        let (stage, formats) = blocking(move || {
            let record = store.load_record(&sid)?;
            let message = &record.messages[project_index(&record, &mid, &apex)?];
            let plan = message.video_project.as_ref().ok_or(STALE)?;
            let review = plan
                .production
                .as_ref()
                .filter(|p| p.version == version)
                .and_then(|p| p.review.as_ref())
                .ok_or(STALE)?;
            if review.frames.len() != plan.shots.len() {
                return Err(STALE.into());
            }
            let stage = (!local.is_empty())
                .then(tempfile::tempdir)
                .transpose()
                .map_err(|_| STALE)?;
            #[cfg(unix)]
            if let Some(dir) = &stage {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700))
                    .map_err(|_| STALE)?;
            }
            let mut formats = Vec::new();
            let mut seen = HashSet::new();
            let root = store.attachment_root(&sid)?;
            let budget = plan.production.as_ref().ok_or(STALE)?;
            for (index, (frame, shot)) in review.frames.iter().zip(&plan.shots).enumerate() {
                if frame.shot_id != shot.id || frame.end_id.as_ref() == Some(&frame.attachment_id) {
                    return Err(STALE.into());
                }
                if plan.visual_direction.is_some()
                    && !budget.rows.get(index).ok_or(STALE)?.is_local()
                {
                    let imported = record.attachments.iter().any(|file| {
                        file.origin.as_deref() == Some("video-input")
                            && (file.id == frame.attachment_id
                                || frame.end_id.as_ref() == Some(&file.id))
                    });
                    prompt(&video_prompt(plan, budget, shot, frame, index, imported))?;
                }
            }
            let images = review
                .frames
                .iter()
                .flat_map(|frame| std::iter::once(&frame.attachment_id).chain(frame.end_id.iter()));
            for aid in images.chain(&local) {
                if !seen.insert(aid) {
                    continue;
                }
                validate_id(aid)?;
                let file = record
                    .attachments
                    .iter()
                    .find(|f| f.id == *aid)
                    .ok_or(STALE)?;
                let imported = matches!(file.origin.as_deref(), Some("generated" | "video-input"))
                    && file.source_message_id.as_deref() == Some(&mid)
                    && message.attachments.iter().any(|a| &a.id == aid)
                    && file
                        .details
                        .as_ref()
                        .is_none_or(|d| d.get("videoLayer").is_none());
                if !(imported || plan.input_ids.contains(aid) && file.selectable()) {
                    return Err(STALE.into());
                }
                let image = media_host::read_frame(root.clone(), file)?;
                if image.mime != file.mime_type || image.bytes.len() as u64 != file.size_bytes {
                    return Err(STALE.into());
                }
                if let Some(dir) = stage.as_ref().filter(|_| local.contains(aid)) {
                    std::fs::write(
                        dir.path().join(format!("input{}", formats.len())),
                        image.bytes,
                    )
                    .map_err(|_| STALE)?;
                    formats
                        .push(crate::services::assistant::video_cut::demuxer(file).ok_or(STALE)?);
                }
            }
            Ok((stage, formats))
        })
        .await?;
        if let Some(dir) = stage {
            crate::services::assistant::video_cut::render::preflight_stills(
                dir.path(),
                &formats,
                checks.ambient,
                checks.edges,
            )
            .await?;
        }
        Ok(())
    }

    pub(in crate::services::assistant) async fn start_production(
        self: &Arc<Self>,
        identity: Identity,
        a: DeleteRequest,
        mid: String,
        plan: VideoProject,
        budget: Budget,
    ) -> Result<Budget, String> {
        self.start_with_guide(identity, a, mid, plan, budget, None)
            .await
    }

    pub(in crate::services::assistant) async fn start_with_guide(
        self: &Arc<Self>,
        identity: Identity,
        a: DeleteRequest,
        mid: String,
        plan: VideoProject,
        mut budget: Budget,
        guide: Option<MotionGuide>,
    ) -> Result<Budget, String> {
        if !crate::services::assistant::video_cut::can_finish_production(&plan) {
            return Err("assistant_video_existing_edit".into());
        }
        if let Some(selected) = &guide {
            guide::authorize(&mut budget, selected, &identity.apex)?;
        }
        self.check_review_files(&identity, &a, &mid, &plan, None)
            .await?;
        let first = budget.filming.as_ref().is_none_or(|f| f.jobs.is_empty());
        let index = local::advance(&plan.shots, &mut budget)?;
        if index == plan.shots.len() {
            return self
                .assemble_local_suffix(identity, a, mid, plan, budget)
                .await;
        }
        let mut shot = self
            .prepare_project_shot(&identity, &a, &mid, &plan, &budget, index)
            .await?;
        let generation = a.expected_generation;
        if shot.estimate != budget.rows[index].selected.as_ref().ok_or(STALE)?.cost_usd {
            if first {
                budget.filming = None
            }
            budget.reprice_shot(index, shot.estimate)?;
            return self
                .save_checkpoint(&identity, &a, &mid, &plan, budget)
                .await;
        }
        if let Some(selected) = &guide {
            self.prepare_guided(&identity, &a.session_id, &mid, selected, &mut shot)
                .await?;
        }
        budget.guide_refused = false;
        if shot.estimate.is_none() && !budget.filming.as_ref().is_some_and(|f| f.one_only) {
            return Err(STALE.into());
        }
        let call = if budget.filming.as_ref().is_some_and(|f| f.one_only) {
            format!("shot-once-{}", id())
        } else {
            format!("shot-{}", id())
        };
        let guided = guide.is_some();
        let film = budget.filming.get_or_insert_with(Filming::default);
        film.state = "submitting".into();
        film.jobs.push(ShotJob {
            guide,
            shot_id: plan.shots[index].id.clone(),
            call_id: call.clone(),
            status: "submitting".into(),
            held_usd: shot.estimate.clone().unwrap_or_default(),
            cost_usd: None,
            output_id: None,
        });
        let run = self.project_run(identity, a, &mid, &plan, &budget).await?;
        let outcome = async {
            self.ensure_current(&run.identity, generation).await?;
            self.validate_run(&run)?;
            self.tool_video(&run, run.media.as_ref().ok_or(STATE)?, &mid, &call, shot)
                .await
        }
        .await;
        if let Some(film) = budget.filming.as_mut() {
            let status = if outcome.is_ok() { "queued" } else { "paused" };
            film.state = status.into();
            film.jobs[index].status = status.into();
        }
        if guided && outcome.is_err() {
            let record = self.load(&run).await.ok();
            let refusal = record
                .as_ref()
                .and_then(|r| r.messages.iter().find(|m| m.id == mid))
                .and_then(|m| m.media_for(Some(&call)))
                .filter(|m| m.apex.as_ref() == Some(&run.identity.apex) && m.job_id.is_none());
            if let Some(media) = refusal {
                guide::release_refused(&mut budget, media, &call);
            }
        }
        let saved = self.save_project(&run, &budget).await;
        self.end_regeneration(&run, outcome.is_ok() && saved.is_ok())
            .await;
        if saved.is_err() {
            // A pause or cancellation may have claimed the version while
            // the POST was in flight. Keep the saved remote identifier.
            self.settle_stopped_shot(&run, generation, &call).await?;
        }
        saved?;
        self.ensure_current(&run.identity, generation).await?;
        Ok(budget)
    }
}
