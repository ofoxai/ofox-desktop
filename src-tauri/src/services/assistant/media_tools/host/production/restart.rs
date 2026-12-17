//! Close the crash window between the media receipt and the project cursor.
//! A restart can account for an old job but cannot authorize another POST.
use super::*;
use crate::services::assistant::{
    store::AssistantStore, types::Message, video_host::pollable_video,
};

fn interrupted(message: &Message, apex: &str) -> bool {
    let Some(film) = message
        .video_project
        .as_ref()
        .filter(|p| {
            p.apex.as_deref() == Some(apex) && !message.superseded && message.status == "completed"
        })
        .and_then(|p| p.production.as_ref())
        .and_then(|q| q.filming.as_ref())
    else {
        return false;
    };
    if matches!(film.state.as_str(), "completed" | "cancelled") {
        return false;
    }
    if matches!(film.state.as_str(), "running" | "assembling" | "narrating") {
        return true;
    }
    let Some(job) = film
        .jobs
        .last()
        .filter(|j| matches!(j.status.as_str(), "queued" | "submitting"))
    else {
        return false;
    };
    // A saved remote ID permits polling, never the next shot or narration.
    // Avoid rewriting a checkpoint already held for settlement.
    !matches!(film.state.as_str(), "paused" | "cancelling")
        || !message
            .media_for(Some(&job.call_id))
            .is_some_and(|m| pollable_video(m, apex))
}

fn restore_message(message: &mut Message, apex: &str) -> Result<(), String> {
    if let Some(saved) = retake::interrupted(message, apex) {
        let q = message
            .video_project
            .as_mut()
            .and_then(|p| p.production.as_mut())
            .ok_or(STALE)?;
        *q.retakes.last_mut().ok_or(STALE)? = saved;
        q.version = id();
    }
    if !interrupted(message, apex) {
        return Ok(());
    }
    let mut plan = message.video_project.clone().ok_or(STALE)?;
    let q = plan.production.as_mut().ok_or(STALE)?;
    q.interrupt();
    let film = q.filming.as_mut().ok_or(STALE)?;
    if film.state != "cancelling" {
        film.state = "paused".into();
    }
    q.version = id();
    if let Some(job) = film
        .jobs
        .last_mut()
        .filter(|j| matches!(j.status.as_str(), "queued" | "submitting"))
    {
        let call = job.call_id.clone();
        let media = message
            .media_for(Some(&call))
            .filter(|m| m.kind == "video" && m.apex.as_deref() == Some(apex));
        match media {
            Some(m) if pollable_video(m, apex) => {}
            Some(m)
                if !matches!(
                    m.status.as_str(),
                    "submitting" | "queued" | "in_progress" | "downloading"
                ) =>
            {
                sequence::reconcile(&mut plan, m, &call)?;
            }
            _ => job.status = "unknown".into(),
        }
    }
    message.video_project = Some(plan);
    Ok(())
}

// A project poll is safe only when its exact job can settle without consuming
// any prior permission to submit another shot, narration or automatic repair.
fn held(message: &Message, call: &str, apex: &str) -> Option<bool> {
    let q = message
        .video_project
        .as_ref()
        .filter(|p| {
            p.apex.as_deref() == Some(apex)
                && !message.superseded
                && message.role == "assistant"
                && message.status == "completed"
        })?
        .production
        .as_ref()?;
    if call.starts_with("retake-") {
        let item = q.retakes.last().filter(|r| r.call_id == call)?;
        return Some(item.stopped || item.offer.repair.is_none());
    }
    let film = q.filming.as_ref()?;
    if film.jobs.last().is_none_or(|job| job.call_id != call) {
        return None;
    }
    Some(matches!(film.state.as_str(), "paused" | "cancelling"))
}

impl AssistantHost {
    /// Sign-in and region changes also resume polling, without necessarily
    /// running startup recovery first. Only settle the job that was scanned.
    pub(in crate::services::assistant) fn hold_recovered_poll(
        &self,
        store: &AssistantStore,
        sid: &str,
        message: &Message,
        call: &str,
        identity: &Identity,
        generation: u64,
    ) -> Result<bool, String> {
        let apex = &identity.apex;
        match held(message, call, apex) {
            Some(true) => return Ok(true),
            None => return Ok(false),
            Some(false) => {}
        }
        store.mutate(sid, |record| {
            self.admit(generation)?;
            if record.session.active_run.is_some() {
                return Ok(false);
            }
            let index = project_index(record, &message.id, apex)?;
            let current = &mut record.messages[index];
            if held(current, call, apex).is_none()
                || !current
                    .media_for(Some(call))
                    .is_some_and(|m| pollable_video(m, apex))
            {
                return Ok(false);
            }
            restore_message(current, apex)?;
            Ok(held(current, call, apex) == Some(true))
        })
    }

    pub(in crate::services::assistant) fn recover_film_checkpoints(
        store: &AssistantStore,
        sid: &str,
        apex: &str,
    ) -> Result<(), String> {
        let record = store.load_record(sid)?;
        if record.session.deleted_at.is_some()
            || record.session.active_run.is_some()
            || !record
                .messages
                .iter()
                .any(|m| interrupted(m, apex) || retake::interrupted(m, apex).is_some())
        {
            return Ok(());
        }
        store.mutate(sid, |record| {
            if record.session.deleted_at.is_some() || record.session.active_run.is_some() {
                return Ok(());
            }
            for message in &mut record.messages {
                restore_message(message, apex)?;
            }
            Ok(())
        })
    }
}

#[test]
fn video_mixed_production_restart_pauses_local_assembly_without_polling() {
    let mut plan = mixed_tests::all_local();
    let q = plan.production.as_mut().unwrap();
    local::advance(&plan.shots, q).unwrap();
    for (state, recover) in [
        ("assembling", true),
        ("running", true),
        ("paused", false),
        ("completed", false),
    ] {
        q.filming.as_mut().unwrap().state = state.into();
        let message: Message = serde_json::from_value(json!({
            "id":id(),"role":"assistant","content":"","createdAt":1,"status":"completed",
            "videoProject":{"title":"Test","apex":"ofox.ai","shots":plan.shots,"production":q}
        }))
        .unwrap();
        assert_eq!(interrupted(&message, "ofox.ai"), recover);
        assert!(!interrupted(&message, "ofox.io"));
        assert!(message.all_media().next().is_none());
    }
}

#[test]
fn video_mixed_production_restart_inflight_only_settles_the_saved_id() {
    let temp = tempfile::tempdir().unwrap();
    let store = AssistantStore::for_owner(temp.path(), &"a".repeat(64)).unwrap();
    for status in ["queued", "in_progress", "downloading", "paused"] {
        for tail in ["cloud", "narration", "cancelling"] {
            let state = if tail == "cancelling" {
                "cancelling"
            } else {
                "queued"
            };
            let mut plan = mixed_tests::approved(state, false);
            if tail == "narration" {
                plan.shots.pop();
                let q = plan.production.as_mut().unwrap();
                q.rows.pop();
                q.review.as_mut().unwrap().frames.pop();
                q.narration = Some(serde_json::from_value(json!({
                    "script":{"text":"voice","model":"model","voice":"v","language":"en","offsetMs":0},
                    "estimateUsd":"0.002","status":"planned"
                })).unwrap());
            } else {
                mixed_tests::append_cloud(&mut plan);
            }
            let mut media = mixed_tests::receipt();
            media.job_id = Some("remote-id".into());
            media.status = status.into();
            media.outputs.clear();
            media.cost = None;
            let sid = store.create("test", false).unwrap().session.id;
            let message: Message = serde_json::from_value(json!({
                "id":id(),"role":"assistant","content":"","createdAt":1,"status":"completed",
                "videoProject":plan,"generations":[media]
            }))
            .unwrap();
            store
                .mutate(&sid, |record| {
                    record.messages.push(message);
                    Ok(())
                })
                .unwrap();
            AssistantHost::recover_film_checkpoints(&store, &sid, "ofox.ai").unwrap();
            let record = store.load_record(&sid).unwrap();
            let message = record.messages.last().unwrap();
            assert_eq!(
                message.media_for(Some("shot-a")).unwrap().job_id.as_deref(),
                Some("remote-id")
            );
            let mut plan = message.video_project.clone().unwrap();
            let film = plan.production.as_ref().unwrap().filming.as_ref().unwrap();
            let cancelling = tail == "cancelling";
            assert_eq!(
                film.state,
                if cancelling { "cancelling" } else { "paused" },
                "{tail} {status}"
            );
            assert_eq!(film.jobs[0].status, "queued");
            assert!(!sequence::reconcile(&mut plan, &mixed_tests::receipt(), "shot-a").unwrap());
            let q = plan.production.unwrap();
            let film = q.filming.unwrap();
            assert_eq!(film.state, if cancelling { "cancelled" } else { "paused" });
            assert_eq!(film.jobs.len(), 1);
            assert_eq!(film.jobs[0].cost_usd.as_deref(), Some("0.1"));
            if tail == "narration" {
                let narration = q.narration.unwrap();
                assert_eq!(narration.status, "planned");
                assert!(narration.call_id.is_none());
            }
        }
    }
}
