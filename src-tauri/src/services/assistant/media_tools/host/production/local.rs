//! A local shot binds an approved still to its storyboard position. Rendering
//! happens in the final cut. Only real video requests have media receipts.
use super::*;
use crate::services::assistant::video_cut;

/// Check the entire route before the first charge and on every continuation.
/// In particular a resumed local job must still point at the frozen opening.
pub(super) fn validate(shots: &[VideoShot], q: &Budget) -> Result<(), String> {
    let jobs = q.filming.as_ref().map_or(&[][..], |f| f.jobs.as_slice());
    let review = q
        .review
        .as_ref()
        .filter(|r| r.state == ReviewState::Ready)
        .ok_or(STALE)?;
    if jobs.len() > shots.len() || shots.len() != q.rows.len() || shots.len() != review.frames.len()
    {
        return Err(STALE.into());
    }
    for (i, ((shot, row), frame)) in shots.iter().zip(&q.rows).zip(&review.frames).enumerate() {
        let choice = row.selected.as_ref().ok_or(STALE)?;
        if row.shot_id != shot.id
            || frame.shot_id != shot.id
            || row.is_local() != (choice.model == LOCAL_MODEL)
        {
            return Err(STALE.into());
        }
        if row.is_local()
            && (row
                .local_motion
                .as_ref()
                .is_none_or(|motion| !motion.valid())
                || choice.resolution != "source"
                || choice.cost_usd.as_deref() != Some("0")
                || choice.generate_audio
                || choice.supports_guide
                || frame.end_id.is_some()
                || frame.attachment_id.is_empty())
        {
            return Err(STALE.into());
        }
        if let Some(job) = jobs.get(i) {
            if job.shot_id != shot.id
                || job.status != "completed"
                || job.output_id.is_none()
                || job.call_id.starts_with("local-") != row.is_local()
                || (row.is_local()
                    && (job.output_id.as_ref() != Some(&frame.attachment_id)
                        || job.cost_usd.as_deref() != Some("0")
                        || job.held_usd != "0"
                        || job.guide.is_some()))
            {
                return Err(STALE.into());
            }
        }
    }
    Ok(())
}

/// Extend the settled prefix only up to the next cloud request. This keeps a
/// single-use approval tied to one POST even when local shots surround it.
pub(super) fn advance(shots: &[VideoShot], q: &mut Budget) -> Result<usize, String> {
    validate(shots, q)?;
    let frames = &q.review.as_ref().ok_or(STALE)?.frames;
    let film = q.filming.get_or_insert_with(Filming::default);
    while let Some(row) = q.rows.get(film.jobs.len()).filter(|row| row.is_local()) {
        let frame = &frames[film.jobs.len()];
        film.jobs.push(ShotJob {
            shot_id: row.shot_id.clone(),
            call_id: format!("local-{}", id()),
            status: "completed".into(),
            held_usd: "0".into(),
            cost_usd: Some("0".into()),
            output_id: Some(frame.attachment_id.clone()),
            guide: None,
        });
    }
    Ok(film.jobs.len())
}

impl AssistantHost {
    /// A readable file can still be excluded by the editor (e.g. an old
    /// branch, a different region, or an unrelated project's private import).
    pub(super) async fn check_local_sources(
        self: &Arc<Self>,
        authority: &DeleteRequest,
        mid: &str,
        sources: &HashSet<String>,
    ) -> Result<(), String> {
        let request = video_cut::Request {
            scope: video_cut::Scope {
                session_id: authority.session_id.clone(),
                message_id: mid.into(),
                expected_owner: authority.expected_owner.clone(),
                expected_generation: authority.expected_generation,
            },
            action: video_cut::Action::Inspect,
        };
        let library = Box::pin(self.video_cut(request, || Ok(None)))
            .await?
            .ok_or(STALE)?;
        if sources
            .iter()
            .any(|source| !library.sources.iter().any(|file| &file.id == source))
        {
            return Err(STALE.into());
        }
        Ok(())
    }

    /// No paid run is needed to journal an entirely local remainder. Publish
    /// the checkpoint before queuing normal narration and final-cut handling.
    pub(super) async fn assemble_local_suffix(
        self: &Arc<Self>,
        identity: Identity,
        a: DeleteRequest,
        mid: String,
        mut plan: VideoProject,
        mut budget: Budget,
    ) -> Result<Budget, String> {
        let generation = a.expected_generation;
        self.ensure_idle(&a.session_id)?;
        if plan.shots.is_empty() || !sequence::within_limit(&budget)? {
            return Err(STALE.into());
        }
        budget.filming.as_mut().ok_or(STALE)?.state = "assembling".into();
        let budget = self
            .save_checkpoint(&identity, &a, &mid, &plan, budget)
            .await?;
        self.ensure_current(&identity, generation).await?;
        plan.production = Some(budget.clone());
        self.queue_continuation(identity, generation, a.session_id, mid, plan);
        Ok(budget)
    }
}
