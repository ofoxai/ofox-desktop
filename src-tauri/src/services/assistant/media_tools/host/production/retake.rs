mod checkpoint;
mod repair;
use super::*;
use crate::services::assistant::host::IDENTITY_CHANGED;
use crate::services::assistant::{
    video_budget::{
        product,
        retake::{Action, Offer, Repair, Request, Retake},
    },
    video_cut::{self, Scope},
};

pub(super) fn interrupted(
    message: &crate::services::assistant::types::Message,
    apex: &str,
) -> Option<Retake> {
    if message.role != "assistant" || message.status != "completed" || message.superseded {
        return None;
    }
    let plan = message
        .video_project
        .as_ref()
        .filter(|p| p.apex.as_deref() == Some(apex))?;
    let item = plan.production.as_ref()?.retakes.last()?;
    // Recover the previous receipt, never a pending permission to spend.
    let stop = item.offer.repair.is_some()
        && !item.stopped
        && checkpoint::suspend(
            &item.status,
            item.comparison.as_ref().is_some_and(|c| c.next),
        );
    let media = message.media_for(Some(&item.call_id)).filter(|m| {
        m.kind == "video"
            && m.apex.as_deref() == Some(apex)
            && m.tool_call_id.as_ref() == Some(&item.call_id)
    });
    let next = checkpoint::restore(
        &item.status,
        media.map(|m| m.status.as_str()),
        media.is_some_and(|m| m.job_id.is_some()),
    );
    if next.is_none() && !stop {
        return None;
    }
    let mut updated = item.clone();
    if stop {
        updated.stopped = true;
        if let Some(c) = &mut updated.comparison {
            c.next = false;
        }
    }
    if let Some(next) = next {
        updated.status = next.into();
    } else {
        return Some(updated);
    }
    if let Some(media) = media {
        if let Some(paid) = media.cost.as_deref().and_then(|s| amount(s).ok()) {
            updated.cost_usd = Some(money(paid));
        }
        if media.status == "completed" && media.outputs.len() == 1 {
            let output = &media.outputs[0];
            updated.output_id = Some(output.clone());
            if let Some(cut) = plan.timeline.as_ref().filter(|t| {
                t.output_id.is_some()
                    && t.clips.iter().any(|clip| {
                        clip.shot_id == item.offer.shot_id
                            && clip.source_id.as_ref() == Some(output)
                    })
            }) {
                updated.cut_id = cut.output_id.clone();
                updated.status = "completed".into();
            }
        }
    }
    Some(updated)
}

impl AssistantHost {
    pub async fn video_retake(self: &Arc<Self>, request: Request) -> Result<Value, String> {
        Box::pin(self.retake_authorized(request, None)).await
    }

    async fn retake_authorized(
        self: &Arc<Self>,
        request: Request,
        continuation: Option<(String, String)>,
    ) -> Result<Value, String> {
        let scope = request.scope;
        let generation = scope.expected_generation;
        let identity = self.identity().await?;
        if identity.owner != scope.expected_owner {
            return Err(IDENTITY_CHANGED.into());
        }
        self.ensure_current(&identity, generation).await?;
        self.ensure_accepting_runs()?;
        validate_id(&scope.session_id)?;
        validate_id(&scope.message_id)?;
        let auto = matches!(
            &request.action,
            Action::Assess { .. } | Action::Repair { .. }
        );
        let (timeline_version, number, instruction, change, approval) = match request.action {
            Action::StopRepair { call_id } => {
                return self.stop_repair(identity, scope, call_id).await
            }
            Action::Assess {
                timeline_version,
                number,
            } => (timeline_version, number, String::new(), None, None),
            Action::Repair { offer } => (
                offer.timeline_version.clone(),
                offer.number,
                String::new(),
                None,
                Some((offer, false)),
            ),
            Action::Quote {
                timeline_version,
                number,
                instruction,
                change,
            } => (timeline_version, number, instruction, change, None),
            Action::Submit { offer, raise } => (
                offer.timeline_version.clone(),
                offer.number,
                offer.instruction.clone(),
                offer.change,
                Some((offer, raise)),
            ),
        };
        if instruction.chars().count() > 400
            || instruction.chars().any(char::is_control)
            || crate::redact::scrub(&instruction) != instruction.as_str()
            || scrub_secrets(&instruction, &self.known_keys()) != instruction
            || !product::supported_edit(&instruction)
        {
            return Err(STALE.into());
        }
        let project = blocking({
            let store = self.store(&identity.owner)?;
            let apex = identity.apex.clone();
            let scope = scope.clone();
            move || {
                let record = store.load_record(&scope.session_id)?;
                let i = project_index(&record, &scope.message_id, &apex)?;
                if record.session.active_run.is_some() {
                    return Err(STALE.into());
                }
                let plan = record.messages[i].video_project.clone().ok_or(STALE)?;
                let timeline = plan
                    .timeline
                    .as_ref()
                    .filter(|t| t.version == timeline_version)
                    .ok_or(STALE)?;
                if timeline.clips.len() != plan.shots.len()
                    || timeline.clips.iter().any(|clip| clip.source_id.is_none())
                {
                    return Err(STALE.into());
                }
                Ok(plan)
            }
        })
        .await?;
        let mut budget = project.production.clone().ok_or(STALE)?;
        let clip = project
            .timeline
            .as_ref()
            .and_then(|t| t.clips.get(number.checked_sub(1)?))
            .ok_or(STALE)?;
        let index = project
            .shots
            .iter()
            .position(|s| s.id == clip.shot_id)
            .ok_or(STALE)?;
        if clip.photo_move.is_some() || budget.rows.get(index).is_none_or(|row| row.is_local()) {
            return Err(STALE.into());
        }
        let quality = if auto {
            Some(
                video_cut::quality::candidate(
                    self.store(&identity.owner)?,
                    scope.clone(),
                    identity.apex.clone(),
                    clip.shot_id.clone(),
                    clip.source_id.clone().ok_or(STALE)?,
                    Some((clip.start_frame, clip.frames)),
                )
                .await?,
            )
        } else {
            None
        };
        let a = DeleteRequest {
            session_id: scope.session_id,
            expected_owner: scope.expected_owner,
            expected_generation: generation,
        };
        let mid = scope.message_id;
        let mut shot =
            Box::pin(self.prepare_project_shot(&identity, &a, &mid, &project, &budget, index))
                .await?;
        let mut offer = Offer::calculate(
            &project,
            number,
            instruction,
            change,
            shot.model.clone(),
            shot.estimate.clone().ok_or(STALE)?,
        )?;
        if let Some(report) = quality {
            let mut repair = Repair::calculate(&project, &offer, &report)?;
            if let Some((call, version)) = &continuation {
                let prior = budget
                    .retakes
                    .last()
                    .filter(|r| &r.call_id == call && budget.version == *version)
                    .ok_or(STALE)?;
                repair.continue_from(prior, &offer)?;
            }
            shot.prompt.push_str(
                "\nCorrect this shot only, keeping the approved subject and framing constraints. ",
            );
            shot.prompt.push_str(repair.strategy()?);
            offer.repair = Some(repair);
        }
        if !offer.instruction.is_empty() {
            shot.prompt.push_str("\nThis shot only, preserve the approved subject and framing constraints. Apply this requested visual change: ");
            shot.prompt.push_str(&offer.instruction);
        }
        if shot.prompt.chars().count() > MAX_PROMPT_CHARS {
            return Err(STALE.into());
        }
        self.ensure_current(&identity, generation).await?;
        let raise = match approval {
            Some((approved, raise)) if *approved == offer => raise,
            Some(_) => return Err(STALE.into()),
            None if continuation.is_some() && auto => false,
            None => return Ok(json!(offer)),
        };
        self.check_review_files(&identity, &a, &mid, &project, Some(&offer.shot_id))
            .await?;
        let call = offer.book(&mut budget, raise)?;
        let store = self.store(&identity.owner)?;
        let run = self
            .project_run(identity, a, &mid, &project, &budget)
            .await?;
        let outcome = async {
            self.ensure_current(&run.identity, generation).await?;
            self.validate_run(&run)?;
            Box::pin(self.tool_video(&run, run.media.as_ref().ok_or(STATE)?, &mid, &call, shot))
                .await
        }
        .await;
        let item = budget.retakes.last_mut().expect("just reserved a retake");
        item.status = if outcome.is_ok() { "queued" } else { "paused" }.into();
        if outcome.is_err() {
            // Only an explicit, persisted refusal can release this reservation.
            // An interrupted POST with no receipt must remain unpriced.
            let run = run.clone();
            let refused = blocking(move || {
                let record = store.load_record(&run.session_id)?;
                let index = project_index(&record, &mid, &run.identity.apex)?;
                Ok(record.messages[index]
                    .media_for(Some(&call))
                    .is_some_and(|m| {
                        m.kind == "video"
                            && m.apex.as_ref() == Some(&run.identity.apex)
                            && m.tool_call_id.as_ref() == Some(&call)
                            && m.status == "failed"
                            && m.cost.as_deref() == Some("0")
                    }))
            })
            .await;
            if matches!(refused, Ok(true)) {
                item.cost_usd = Some("0".into());
            }
        }
        let response = json!(item);
        let saved = self.save_project(&run, &budget).await;
        self.end_regeneration(&run, outcome.is_ok() && saved.is_ok())
            .await;
        saved?;
        self.ensure_current(&run.identity, generation).await?;
        Ok(response)
    }

    pub(in crate::services::assistant) async fn finish_retake(
        self: &Arc<Self>,
        identity: Identity,
        generation: u64,
        sid: String,
        mid: String,
        call: String,
    ) -> Result<(), String> {
        self.ensure_current(&identity, generation).await?;
        let store = self.store(&identity.owner)?;
        let (mut budget, media) = blocking({
            let store = store.clone();
            let sid = sid.clone();
            let mid = mid.clone();
            let apex = identity.apex.clone();
            let call = call.clone();
            move || {
                let record = store.load_record(&sid)?;
                let message = &record.messages[project_index(&record, &mid, &apex)?];
                let budget = message
                    .video_project
                    .as_ref()
                    .and_then(|p| p.production.clone())
                    .ok_or(STALE)?;
                let media = message.media_for(Some(&call)).cloned().ok_or(STALE)?;
                Ok((budget, media))
            }
        })
        .await?;
        let item = budget
            .retakes
            .last_mut()
            .filter(|r| {
                r.call_id == call
                    && matches!(
                        r.status.as_str(),
                        "submitting" | "queued" | "downloadFailed" | "queryPaused"
                    )
            })
            .ok_or(STALE)?;
        if media.tool_call_id.as_deref() != Some(&call)
            || media.kind != "video"
            || media.apex.as_ref() != Some(&identity.apex)
        {
            return Err(STALE.into());
        }
        if matches!(
            media.status.as_str(),
            "queued" | "submitting" | "in_progress" | "downloading"
        ) {
            return Ok(());
        }
        let paid = media
            .cost
            .as_deref()
            .and_then(|n| amount(n).ok())
            .map(money);
        if paid.is_some() {
            item.cost_usd = paid;
        }
        item.status = match media.status.as_str() {
            "download_failed" => "downloadFailed",
            "query_expired" | "paused" => "queryPaused",
            _ => "paused",
        }
        .into();
        let scope = Scope {
            session_id: sid.clone(),
            message_id: mid.clone(),
            expected_owner: identity.owner.clone(),
            expected_generation: generation,
        };
        let mut timeline_version = item.offer.timeline_version.clone();
        let number = item.offer.number;
        if media.status == "completed" && media.outputs.len() == 1 {
            let source_id = media.outputs[0].clone();
            item.output_id = Some(source_id.clone());
            if let Some(grant) = item.offer.repair.as_ref().filter(|_| !item.stopped) {
                let report = video_cut::quality::candidate(
                    store.clone(),
                    scope.clone(),
                    identity.apex.clone(),
                    item.offer.shot_id.clone(),
                    source_id.clone(),
                    Some((grant.start_frame, grant.frames)),
                )
                .await;
                if let Ok(report) = report {
                    let mut comparison = grant.compare(&report);
                    if item
                        .cost_usd
                        .as_deref()
                        .is_none_or(|v| v != item.offer.cost_usd)
                    {
                        comparison.next = false;
                    }
                    item.comparison = Some(comparison);
                }
            }
            let use_candidate =
                item.offer.repair.is_none() || item.comparison.as_ref().is_some_and(|c| c.selected);
            if use_candidate && !item.stopped {
                let action = video_cut::Action::ReplaceShot {
                    version: timeline_version.clone(),
                    shot_id: item.offer.shot_id.clone(),
                    previous: item.offer.source_id.clone(),
                    source_id,
                    change: item.offer.change,
                    job_id: id(),
                };
                if let Ok(Some(lib)) = Box::pin(self.video_cut(
                    video_cut::Request {
                        scope: scope.clone(),
                        action,
                    },
                    || Ok(None),
                ))
                .await
                {
                    if let Some(t) = lib.timeline.filter(|t| t.output_id.is_some()) {
                        item.cut_id = t.output_id;
                        timeline_version = t.version;
                        item.status = "completed".into();
                    }
                }
                if item.cut_id.is_none() {
                    if let Some(c) = &mut item.comparison {
                        c.next = false;
                        c.selected = false;
                        c.unresolved = true;
                    }
                }
            }
        }
        let again = item.comparison.as_ref().is_some_and(|c| c.next);
        self.ensure_current(&identity, generation).await?;
        let previous = std::mem::replace(&mut budget.version, id());
        let version = budget.version.clone();
        let host = self.clone();
        let apex = identity.apex.clone();
        let advance = blocking(move || {
            store.mutate(&sid, |record| {
                host.admit(generation)?;
                let i = project_index(record, &mid, &apex)?;
                let saved = record.messages[i]
                    .video_project
                    .as_ref()
                    .and_then(|p| p.production.as_ref())
                    .ok_or(STALE)?;
                let latest = budget.retakes.last_mut().ok_or(STALE)?;
                // A user stop can race the final status GET. Merge only that
                // stop into the same call and still account for its receipt.
                let stopped = saved
                    .retakes
                    .last()
                    .is_some_and(|r| r.call_id == latest.call_id && r.stopped);
                if stopped {
                    latest.stopped = true;
                    if let Some(c) = &mut latest.comparison {
                        c.next = false;
                    }
                }
                let expected = if stopped {
                    saved.version.clone()
                } else {
                    previous
                };
                replace_budget(record, &mid, &apex, &expected, budget)?;
                Ok(again && !stopped)
            })
        })
        .await?;
        if advance {
            self.ensure_current(&identity, generation).await?;
            let next = Request {
                scope: scope.clone(),
                action: Action::Assess {
                    timeline_version,
                    number,
                },
            };
            if Box::pin(self.retake_authorized(next, Some((call.clone(), version.clone()))))
                .await
                .is_err()
            {
                self.block_repair(scope, identity, call, version).await?;
            }
        }
        Ok(())
    }
}
