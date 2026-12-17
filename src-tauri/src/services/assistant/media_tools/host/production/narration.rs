//! A single delivery-bound read of the reviewed script. Neither a model
//! tool call nor a later cut may create or renew this authorization.
use super::*;

impl AssistantHost {
    pub(in crate::services::assistant::media_tools::host) async fn verify_project_narration(
        &self,
        run: &RunControl,
        version: &str,
        call: &str,
        request: &SpeechRequest,
        model: &Model,
    ) -> Result<(), String> {
        let record = self.load(run).await?;
        still_running(&record, run)?;
        let idx = project_index(&record, &run.message_id, &run.identity.apex)?;
        let plan = record.messages[idx].video_project.as_ref().ok_or(STALE)?;
        let q = plan
            .production
            .as_ref()
            .filter(|q| q.version == version)
            .ok_or(STALE)?;
        let film = q
            .filming
            .as_ref()
            .filter(|f| f.state == "narrating")
            .ok_or(STALE)?;
        let n = q.narration.as_ref().ok_or(STALE)?;
        if n.status != "submitting"
            || n.call_id.as_deref() != Some(call)
            || n.script.model != request.model_id
            || n.script.voice != request.voice
            || n.script.text != request.input
            || Some(&n.script.language) != request.language.as_ref()
            || request.response_format != "wav"
            || request.instructions.is_some()
            || speech::estimate(model, &request.input).as_ref() != Some(&n.estimate_usd)
            || film.jobs.len() != plan.shots.len()
            || film.jobs.iter().any(|j| j.status != "completed")
        {
            return Err(STALE.into());
        }
        self.ensure_current(&run.identity, request.expected_generation)
            .await?;
        self.validate_run(run)
    }

    pub(super) async fn ensure_project_narration(
        self: &Arc<Self>,
        identity: &Identity,
        generation: u64,
        sid: &str,
        mid: &str,
        plan: &mut VideoProject,
    ) -> Result<(), String> {
        let mut budget = plan.production.clone().ok_or(STALE)?;
        let Some(n) = &mut budget.narration else {
            return Ok(());
        };
        let film = budget.filming.as_mut().ok_or(STALE)?;
        if film.state != "assembling"
            || film.jobs.len() != plan.shots.len()
            || film.jobs.iter().any(|j| j.status != "completed")
        {
            return Err(STALE.into());
        }
        if n.status == "completed" && n.output_id.is_some() {
            return Ok(());
        }
        if n.status != "planned"
            || n.call_id.is_some()
            || n.output_id.is_some()
            || !budget.complete
            || film.one_only
        {
            return Err(STALE.into());
        }
        let script = n.script.clone();
        let call = format!("narration-{}", id());
        let args = SpeechArgs {
            text: script.text.clone(),
            model: Some(script.model.clone()),
            voice: Some(script.voice.clone()),
            format: Some("wav".into()),
            language: Some(script.language.clone()),
            style: None,
        };
        n.call_id = Some(call.clone());
        n.status = "submitting".into();
        film.state = "narrating".into();
        budget.version = id();
        let a = DeleteRequest {
            session_id: sid.into(),
            expected_owner: identity.owner.clone(),
            expected_generation: generation,
        };
        let run = self
            .project_run(identity.clone(), a, mid, plan, &budget)
            .await?;
        let work = async {
            let catalog = self.models(&identity.apex).await?;
            let live = script.quote(&catalog.models, plan)?;
            if live.estimate_usd != budget.narration.as_ref().ok_or(STALE)?.estimate_usd {
                return Err(STALE.into());
            }
            self.ensure_current(identity, generation).await?;
            self.validate_run(&run)?;
            Box::pin(self.synthesize_speech(
                &run,
                run.media.as_ref().ok_or(STALE)?,
                mid,
                &call,
                args,
                Some(&budget.version),
            ))
            .await
        }
        .await;
        let receipt = self
            .load(&run)
            .await
            .ok()
            .and_then(|r| r.messages.into_iter().find(|m| m.id == mid))
            .and_then(|m| m.media_for(Some(&call)).cloned())
            .filter(|r| {
                r.apex.as_ref() == Some(&identity.apex)
                    && r.kind == "speech"
                    && r.model == script.model
                    && r.tool_call_id.as_deref() == Some(&call)
            });
        let total_ms = plan
            .shots
            .iter()
            .map(|s| u64::from(s.duration) * 1000)
            .sum::<u64>();
        let n = budget.narration.as_mut().expect("initialized above");
        n.status = "unknown".into();
        if let Some(media) = receipt {
            n.cost_usd = media.cost;
            if work.is_ok()
                && media.status == "completed"
                && media.outputs.len() == 1
                && n.cost_usd.as_ref() == Some(&n.estimate_usd)
            {
                if let Some(info) = media.audio.and_then(|a| a.output) {
                    n.output_id = media.outputs.first().cloned();
                    n.duration_ms = Some(info.duration_ms);
                    n.status = if info.duration_ms.saturating_add(u64::from(script.offset_ms))
                        > total_ms
                    {
                        "tooLong"
                    } else {
                        "completed"
                    }
                    .into();
                }
            } else if media.status == "error" && n.cost_usd.as_deref() == Some("0") {
                n.status = "failed".into();
            }
        }
        let ok = n.status == "completed";
        budget.filming.as_mut().expect("initialized above").state =
            if ok { "assembling" } else { "paused" }.into();
        let saved = self.save_project(&run, &budget).await;
        self.end_regeneration(&run, work.is_ok() && saved.is_ok())
            .await;
        saved?;
        self.ensure_current(identity, generation).await?;
        plan.production = Some(budget);
        if ok {
            Ok(())
        } else {
            Err(STALE.into())
        }
    }
}
