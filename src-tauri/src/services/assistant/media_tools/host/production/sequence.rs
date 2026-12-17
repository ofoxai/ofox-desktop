//! Advance only the job named by the saved approval. Queueing a shot, a
//! remote completion and publishing the final cut are distinct transitions.
use super::*;
use crate::services::assistant::video_cut;
use rust_decimal::Decimal;

pub(super) fn within_limit(q: &Budget) -> Result<bool, String> {
    let film = q.filming.as_ref().ok_or(STALE)?;
    let review = q.review.as_ref().ok_or(STALE)?;
    let mut total = amount(q.planning_usd.as_deref().unwrap_or("0"))?
        .checked_add(amount(&review.spent_usd)?)
        .ok_or(STALE)?;
    total = total
        .checked_add(crate::services::assistant::video_budget::narration::reserved(q)?)
        .ok_or(STALE)?;
    for (i, row) in q.rows.iter().enumerate() {
        let price = match film.jobs.get(i) {
            Some(j) if j.shot_id == row.shot_id && j.status == "completed" => j.cost_usd.as_deref(),
            Some(_) => return Ok(false),
            None => {
                let choice = row.selected.as_ref().ok_or(STALE)?;
                if film.one_only && choice.cost_usd.is_none() {
                    continue;
                }
                choice.cost_usd.as_deref()
            }
        }
        .ok_or(STALE)?;
        total = total.checked_add(amount(price)?).ok_or(STALE)?;
    }
    Ok(total <= amount(&q.limit_usd)?)
}

pub(super) fn reconcile(
    project: &mut VideoProject,
    media: &MediaRecord,
    call: &str,
) -> Result<bool, String> {
    let budget = project.production.as_mut().ok_or(STALE)?;
    let film = budget.filming.as_mut().ok_or(STALE)?;
    let halted = film.state == "paused";
    let cancelling = film.state == "cancelling";
    let job = film
        .jobs
        .last_mut()
        .filter(|j| {
            j.call_id == call
                && !call.starts_with("local-")
                && matches!(
                    j.status.as_str(),
                    "queued" | "submitting" | "downloadFailed" | "queryPaused" | "paused"
                )
        })
        .ok_or(STALE)?;
    if media.kind != "video"
        || media.apex != project.apex
        || media.tool_call_id.as_deref() != Some(call)
    {
        return Err(STALE.into());
    }
    if matches!(
        media.status.as_str(),
        "submitting" | "queued" | "in_progress" | "downloading"
    ) {
        return Ok(false);
    }
    let paid = media
        .cost
        .as_deref()
        .and_then(|v| amount(v).ok())
        .map(money);
    if paid.is_some() {
        job.cost_usd = paid;
        job.held_usd = money(Decimal::ZERO);
    }
    let ok = media.status == "completed" && media.outputs.len() == 1;
    job.status = match media.status.as_str() {
        "completed" if ok => "completed",
        "cancelled" => "stopped",
        "download_failed" => "downloadFailed",
        "paused" | "query_expired" => "queryPaused",
        "failed" => "failed",
        _ => "unknown",
    }
    .into();
    job.output_id = media.outputs.first().cloned();
    film.state = if cancelling {
        if matches!(
            media.status.as_str(),
            "completed" | "cancelled" | "failed" | "download_failed"
        ) {
            "cancelled"
        } else {
            "cancelling"
        }
    } else {
        "paused"
    }
    .into();
    let one_only = film.one_only;
    budget.version = id();
    if !cancelling && guide::release_refused(budget, media, call) {
        return Ok(false);
    }
    if halted || cancelling || !ok {
        return Ok(false);
    }
    // Keep the receipt and stay paused if any saved binding is invalid.
    let Ok(cursor) = local::advance(&project.shots, budget) else {
        return Ok(false);
    };
    let done = cursor == project.shots.len();
    if (one_only && !done) || !within_limit(budget).unwrap_or(false) {
        return Ok(false);
    }
    budget.filming.as_mut().ok_or(STALE)?.state =
        if done { "assembling" } else { "running" }.into();
    Ok(true)
}

impl AssistantHost {
    pub(super) fn queue_continuation(
        self: &Arc<Self>,
        identity: Identity,
        generation: u64,
        sid: String,
        mid: String,
        plan: VideoProject,
    ) {
        let host = self.clone();
        self.track(format!("production:{}", id()), async move {
            let _ = host
                .continue_project(identity, generation, sid, mid, plan)
                .await;
        });
    }

    pub(in crate::services::assistant) async fn finish_project_shot(
        self: &Arc<Self>,
        identity: Identity,
        generation: u64,
        sid: String,
        mid: String,
        call: String,
    ) -> Result<(), String> {
        self.ensure_current(&identity, generation).await?;
        let store = self.store(&identity.owner)?;
        let plan = blocking({
            let host = self.clone();
            let store = store.clone();
            let sid = sid.clone();
            let mid = mid.clone();
            let apex = identity.apex.clone();
            move || {
                store.mutate(&sid, |record| {
                    host.admit(generation)?;
                    let idx = project_index(record, &mid, &apex)?;
                    let message = &mut record.messages[idx];
                    let media = message.media_for(Some(&call)).cloned().ok_or(STALE)?;
                    let project = message.video_project.as_mut().ok_or(STALE)?;
                    let advance = reconcile(project, &media, &call)?;
                    Ok(advance.then(|| project.clone()))
                })
            }
        })
        .await?;
        let Some(plan) = plan else { return Ok(()) };
        self.continue_project(identity, generation, sid, mid, plan)
            .await
    }

    pub(super) async fn continue_project(
        self: &Arc<Self>,
        identity: Identity,
        generation: u64,
        sid: String,
        mid: String,
        mut plan: VideoProject,
    ) -> Result<(), String> {
        let store = self.store(&identity.owner)?;
        let a = DeleteRequest {
            session_id: sid.clone(),
            expected_owner: identity.owner.clone(),
            expected_generation: generation,
        };
        let budget = plan.production.as_ref().ok_or(STALE)?;
        if budget
            .filming
            .as_ref()
            .is_some_and(|f| f.state == "assembling")
        {
            if !video_cut::can_finish_production(&plan) {
                return Err("assistant_video_existing_edit".into());
            }
            local::validate(&plan.shots, budget)?;
            // A long cloud job or a restart can outlive a reviewed still.
            // Pause before paying for narration if it can no longer be cut.
            if budget.rows.iter().any(|row| row.is_local())
                && budget
                    .narration
                    .as_ref()
                    .is_some_and(|n| n.status == "planned")
                && self
                    .check_review_files(&identity, &a, &mid, &plan, None)
                    .await
                    .is_err()
            {
                let mut next = budget.clone();
                next.version = id();
                next.filming.as_mut().ok_or(STALE)?.state = "paused".into();
                self.save_checkpoint(&identity, &a, &mid, &plan, next)
                    .await?;
                return Ok(());
            }
            self.ensure_project_narration(&identity, generation, &sid, &mid, &mut plan)
                .await?;
        }
        let mut next = plan.production.clone().ok_or(STALE)?;
        let expected = std::mem::replace(&mut next.version, id());
        let scope = video_cut::Scope {
            session_id: sid.clone(),
            message_id: mid.clone(),
            expected_owner: identity.owner.clone(),
            expected_generation: generation,
        };
        let film = next.filming.as_ref().ok_or(STALE)?;
        if film.jobs.len() == plan.shots.len() {
            let source_ids = film
                .jobs
                .iter()
                .map(|j| j.output_id.clone().ok_or(STALE))
                .collect::<Result<Vec<_>, _>>()?;
            let request = video_cut::Request {
                scope,
                action: video_cut::Action::FinishProduction {
                    job_id: expected.clone(),
                    source_ids,
                },
            };
            if let Ok(Some(_)) = self.video_cut(request, || Ok(None)).await {
                return Ok(());
            }
        } else if self
            .start_production(identity.clone(), a, mid.clone(), plan, next.clone())
            .await
            .is_ok()
        {
            return Ok(());
        }
        self.ensure_current(&identity, generation).await?;
        let film = next.filming.as_mut().ok_or(STALE)?;
        film.state = "paused".into();
        let host = self.clone();
        blocking(move || {
            store.mutate(&sid, |record| {
                host.admit(generation)?;
                replace_budget(record, &mid, &identity.apex, &expected, next)
            })
        })
        .await
    }
}
