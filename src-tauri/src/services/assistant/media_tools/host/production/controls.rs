//! A control changes the saved approval before any external action. Only a
//! completed prefix with settled receipts can admit a new paid request.
use super::*;
use crate::services::assistant::{video::VideoActionRequest, video_budget::Action, video_cut};

enum Work {
    None,
    CancelRender,
    CancelRemote(String),
    Poll(String),
    Retry(String),
    Continue,
}

fn transition(
    plan: &mut VideoProject,
    action: Action,
    media: Option<&MediaRecord>,
    busy: bool,
) -> Result<Work, String> {
    let q = plan.production.as_mut().ok_or(STALE)?;
    let film = q.filming.as_mut().ok_or(STALE)?;
    if matches!(film.state.as_str(), "completed" | "cancelled" | "narrating")
        || (film.state == "cancelling" && !matches!(action, Action::Cancel))
    {
        return Err(STALE.into());
    }
    let last = film.jobs.last_mut().ok_or(STALE)?;
    let current = last.call_id.clone();
    if current.starts_with("local-") && (media.is_some() || last.status != "completed") {
        return Err(STALE.into());
    }
    let stopped = film.state == "paused";
    let rendering = film.state == "assembling";
    let active = matches!(
        last.status.as_str(),
        "queued" | "submitting" | "queryPaused" | "paused" | "unknown"
    );
    let interrupt = if rendering {
        Work::CancelRender
    } else {
        Work::None
    };
    if let Some(m) = media {
        if m.kind != "video" || m.apex != plan.apex || m.tool_call_id.as_ref() != Some(&current) {
            return Err(STALE.into());
        }
    }
    match action {
        Action::Pause if !stopped => {
            film.state = "paused".into();
            Ok(interrupt)
        }
        Action::Cancel => {
            film.state = "cancelled".into();
            if active {
                film.state = "cancelling".into();
                match media.map(|m| m.status.as_str()) {
                    Some("queued" | "in_progress" | "paused" | "query_expired")
                        if media.is_some_and(|m| m.job_id.is_some()) =>
                    {
                        return Ok(Work::CancelRemote(current))
                    }
                    Some("completed" | "cancelled" | "failed" | "download_failed") => {
                        sequence::reconcile(plan, media.ok_or(STALE)?, &current)?;
                    }
                    _ => {}
                }
            }
            Ok(interrupt)
        }
        Action::Resume if stopped && last.status != "completed" => {
            // Never infer a new generation from a failed POST, a gap in the
            // journal, or a request whose remote identifier was not saved.
            let m = media.filter(|m| m.job_id.is_some()).ok_or(STALE)?;
            match m.status.as_str() {
                "download_failed" | "query_expired" | "paused" => {
                    last.status = "queued".into();
                    Ok(Work::Retry(current))
                }
                "queued" | "in_progress" | "downloading" => Ok(Work::Poll(current)),
                "completed" => {
                    sequence::reconcile(plan, m, &current)?;
                    Ok(Work::None)
                }
                _ => Err(STALE.into()),
            }
        }
        _ if !stopped
            || busy
            || film
                .jobs
                .iter()
                .any(|j| j.status != "completed" || j.output_id.is_none()) =>
        {
            Err(STALE.into())
        }
        Action::Limit { limit_usd } => {
            q.set_limit(&limit_usd)?;
            Ok(Work::None)
        }
        Action::Switch { shot_id, model } => {
            let index = q
                .rows
                .iter()
                .position(|r| r.shot_id == shot_id)
                .filter(|i| *i >= film.jobs.len())
                .ok_or(STALE)?;
            let row = &mut q.rows[index];
            if row.is_local() || model == LOCAL_MODEL {
                return Err(STALE.into());
            }
            let mut selected = row
                .options
                .iter()
                .find(|o| o.model == model)
                .cloned()
                .ok_or(STALE)?;
            let estimate = std::mem::replace(
                &mut selected.cost_usd,
                row.selected.as_ref().ok_or(STALE)?.cost_usd.clone(),
            );
            row.requested_model = Some(model);
            row.selected = Some(selected);
            q.reprice_shot(index, estimate)?;
            Ok(Work::None)
        }
        Action::Resume | Action::ResumeOnce => {
            if q.narration
                .as_ref()
                .is_some_and(|n| !matches!(n.status.as_str(), "planned" | "completed"))
            {
                return Err(STALE.into());
            }
            let count = film.jobs.len();
            let done = count == plan.shots.len();
            let unknown = q
                .rows
                .get(count..)
                .ok_or(STALE)?
                .iter()
                .any(|r| r.selected.as_ref().is_some_and(|o| o.cost_usd.is_none()));
            if unknown != matches!(action, Action::ResumeOnce) || (unknown && q.narration.is_some())
            {
                return Err(STALE.into());
            }
            film.one_only = unknown;
            film.state = if done { "assembling" } else { "running" }.into();
            local::validate(&plan.shots, q)?;
            let local_only = done && q.narration.as_ref().is_none_or(|n| n.status == "completed");
            if !local_only && !sequence::within_limit(q)? {
                return Err(STALE.into());
            }
            q.price_change = None;
            Ok(Work::Continue)
        }
        _ => Err(STALE.into()),
    }
}

impl AssistantHost {
    pub(super) async fn settle_stopped_shot(
        self: &Arc<Self>,
        run: &Arc<RunControl>,
        generation: u64,
        call: &str,
    ) -> Result<(), String> {
        let record = self.load(run).await?;
        let m = &record.messages[project_index(&record, &run.message_id, &run.identity.apex)?];
        let film = m
            .video_project
            .as_ref()
            .and_then(|p| p.production.as_ref())
            .and_then(|q| q.filming.as_ref())
            .ok_or(STALE)?;
        if film.jobs.last().is_none_or(|j| j.call_id != call)
            || !matches!(film.state.as_str(), "paused" | "cancelling")
        {
            return Ok(());
        }
        let media = m.media_for(Some(call)).ok_or(STALE)?;
        if film.state == "cancelling" && matches!(media.status.as_str(), "queued" | "in_progress") {
            let request = VideoActionRequest {
                authority: DeleteRequest {
                    expected_owner: run.identity.owner.clone(),
                    session_id: run.session_id.clone(),
                    expected_generation: generation,
                },
                message_id: run.message_id.clone(),
                tool_call_id: Some(call.into()),
            };
            let _ = self.cancel_video(request).await;
        }
        let host = self.clone();
        let run = run.clone();
        let call = call.to_owned();
        blocking(move || {
            host.store(&run.identity.owner)?
                .mutate(&run.session_id, |record| {
                    host.admit(generation)?;
                    let idx = project_index(record, &run.message_id, &run.identity.apex)?;
                    let m = &mut record.messages[idx];
                    let media = m.media_for(Some(&call)).cloned().ok_or(STALE)?;
                    let p = m.video_project.as_mut().ok_or(STALE)?;
                    if p.production
                        .as_ref()
                        .and_then(|q| q.filming.as_ref())
                        .is_some_and(|f| matches!(f.state.as_str(), "paused" | "cancelling"))
                    {
                        sequence::reconcile(p, &media, &call)?;
                    }
                    Ok(())
                })
        })
        .await
    }

    pub(in crate::services::assistant) async fn control_production(
        self: &Arc<Self>,
        identity: Identity,
        a: DeleteRequest,
        mid: String,
        original: VideoProject,
        action: Action,
    ) -> Result<Budget, String> {
        let generation = a.expected_generation;
        let sid = a.session_id.clone();
        let expected = original.production.as_ref().ok_or(STALE)?.version.clone();
        let store = self.store(&identity.owner)?;
        let (work, plan) = blocking({
            let (host, store, sid, mid, apex, version) = (
                self.clone(),
                store.clone(),
                sid.clone(),
                mid.clone(),
                identity.apex.clone(),
                expected.clone(),
            );
            move || {
                store.mutate(&sid, |record| {
                    host.admit(generation)?;
                    let idx = project_index(record, &mid, &apex)?;
                    let message = &record.messages[idx];
                    let mut plan = message.video_project.clone().ok_or(STALE)?;
                    let q = plan
                        .production
                        .as_mut()
                        .filter(|q| q.version == version)
                        .ok_or(STALE)?;
                    let call = &q
                        .filming
                        .as_ref()
                        .and_then(|f| f.jobs.last())
                        .ok_or(STALE)?
                        .call_id;
                    let media = message.media_for(Some(call));
                    q.version = id();
                    let work = transition(
                        &mut plan,
                        action,
                        media,
                        record.session.active_run.is_some(),
                    )?;
                    if matches!(work, Work::Continue) && !video_cut::can_finish_production(&plan) {
                        return Err("assistant_video_existing_edit".into());
                    }
                    record.messages[idx].video_project = Some(plan.clone());
                    Ok((work, plan))
                })
            }
        })
        .await?;
        self.ensure_current(&identity, generation).await?;
        let request = |call: String| VideoActionRequest {
            authority: a.clone(),
            message_id: mid.clone(),
            tool_call_id: Some(call),
        };
        match work {
            Work::CancelRender => {
                let scope = video_cut::Scope {
                    session_id: sid.clone(),
                    message_id: mid.clone(),
                    expected_owner: identity.owner.clone(),
                    expected_generation: generation,
                };
                let _ = self
                    .video_cut(
                        video_cut::Request {
                            scope,
                            action: video_cut::Action::Cancel { job_id: expected },
                        },
                        || Ok(None),
                    )
                    .await;
            }
            Work::CancelRemote(call) => {
                if self.cancel_video(request(call.clone())).await.is_ok() {
                    let _ = self
                        .finish_project_shot(
                            identity.clone(),
                            generation,
                            sid.clone(),
                            mid.clone(),
                            call,
                        )
                        .await;
                }
            }
            Work::Retry(call) => self.resume_video(request(call)).await?,
            Work::Poll(call) => self.start_video_poll(
                identity.clone(),
                generation,
                sid.clone(),
                mid.clone(),
                Some(call),
            ),
            Work::Continue => {
                self.queue_continuation(
                    identity.clone(),
                    generation,
                    sid.clone(),
                    mid.clone(),
                    plan,
                );
            }
            Work::None => {}
        }
        self.ensure_current(&identity, generation).await?;
        blocking(move || {
            let record = store.load_record(&sid)?;
            let idx = project_index(&record, &mid, &identity.apex)?;
            record.messages[idx]
                .video_project
                .as_ref()
                .and_then(|p| p.production.clone())
                .ok_or_else(|| STALE.into())
        })
        .await
    }
}

#[cfg(test)]
mod narration_guard {
    use super::*;
    #[test]
    fn video_narration_unresolved_audio_never_restarts_the_assembly_transition() {
        for status in ["tooLong", "unknown", "failed", "submitting"] {
            let mut plan:VideoProject=serde_json::from_value(json!({
                "title":"Bottle","shots":[{"id":"s","duration":5,"sellingPoint":"glass","composition":"front","camera":"hold"}],
                "production":{"version":id(),"quotedAt":0,"inputIds":[],"planningUsd":"0","videoUsd":"0.15","firstUsd":"0.152","reserveUsd":"0.02","limitUsd":"1","customLimit":false,"belowEstimate":false,"complete":true,
                "rows":[{"shotId":"s","options":[]}],
                "review":{"state":"ready","frames":[],"spentUsd":"0"},
                "narration":{"script":{"text":"voice","model":"model","voice":"v","language":"en","offsetMs":0},"estimateUsd":"0.002","costUsd":"0.002","status":status},
                "filming":{"state":"paused","jobs":[{"shotId":"s","callId":"call","status":"completed","heldUsd":"0","costUsd":"0.15","outputId":"o"}]}}
            })).unwrap();
            assert!(
                transition(&mut plan, Action::Resume, None, false).is_err(),
                "{status}"
            );
        }
    }
}

#[cfg(test)]
mod mixed {
    use super::*;

    #[test]
    fn video_mixed_production_paused_receipt_preserves_binding_and_blocks_model_switch() {
        let mut plan = mixed_tests::approved("paused", true);
        assert!(!sequence::reconcile(&mut plan, &mixed_tests::receipt(), "shot-a").unwrap());
        let q = plan.production.as_mut().unwrap();
        let option = q.rows[0].selected.clone().unwrap();
        q.rows[1].options.push(option.clone());
        assert!(transition(
            &mut plan,
            Action::Switch {
                shot_id: "b".into(),
                model: option.model
            },
            None,
            false
        )
        .is_err());
        assert!(transition(&mut plan, Action::ResumeOnce, None, false).is_err());
        assert!(matches!(
            transition(&mut plan, Action::Resume, None, false),
            Ok(Work::Continue)
        ));
        let q = plan.production.as_mut().unwrap();
        assert_eq!(local::advance(&plan.shots, q).unwrap(), 2);
        assert_eq!(q.filming.as_ref().unwrap().jobs[0].call_id, "shot-a");
        assert_eq!(
            q.filming.as_ref().unwrap().jobs[1].cost_usd.as_deref(),
            Some("0")
        );
    }

    #[test]
    fn video_mixed_production_local_resume_checks_review_and_narration_before_assembly() {
        let mut plan = mixed_tests::all_local();
        let q = plan.production.as_mut().unwrap();
        local::advance(&plan.shots, q).unwrap();
        q.filming.as_mut().unwrap().state = "assembling".into();
        assert!(matches!(
            transition(&mut plan, Action::Pause, None, false),
            Ok(Work::CancelRender)
        ));
        let mut altered = plan.clone();
        altered
            .production
            .as_mut()
            .unwrap()
            .review
            .as_mut()
            .unwrap()
            .frames[0]
            .attachment_id = "other".into();
        assert!(transition(&mut altered, Action::Resume, None, false).is_err());
        let mut narrated = plan.clone();
        narrated.production.as_mut().unwrap().narration = Some(
            serde_json::from_value(json!({
                "script":{"text":"voice","model":"model","voice":"v","language":"en","offsetMs":0},
                "estimateUsd":"0.002","status":"planned"
            }))
            .unwrap(),
        );
        assert!(transition(&mut narrated, Action::Resume, None, false).is_err());
        assert!(matches!(
            transition(&mut plan, Action::Resume, None, false),
            Ok(Work::Continue)
        ));
        assert_eq!(
            plan.production
                .as_ref()
                .unwrap()
                .filming
                .as_ref()
                .unwrap()
                .state,
            "assembling"
        );
        assert!(matches!(
            transition(&mut plan, Action::Cancel, None, false),
            Ok(Work::CancelRender)
        ));
    }
}
