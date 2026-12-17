//! Each update consumes exactly one approved revision. Local changes have no
//! key access, and paid actions cannot change any other opening or end frame.
use super::*;
use crate::services::assistant::video_budget::{
    frame::{self, Edge, FrameEdit, FrameSource},
    photo,
};

fn assign(
    budget: &mut Budget,
    index: usize,
    edge: Edge,
    file: Option<String>,
) -> Result<(), String> {
    let target = budget
        .review
        .as_mut()
        .and_then(|r| r.frames.get_mut(index))
        .ok_or(STALE)?;
    let opposite = match edge {
        Edge::Start => target.end_id.as_ref(),
        Edge::End => Some(&target.attachment_id),
    };
    if file.is_some() && file.as_ref() == opposite {
        return Err("assistant_video_frame_duplicate".into());
    }
    match edge {
        Edge::Start => target.attachment_id = file.ok_or(STALE)?,
        Edge::End if file.is_none() && target.end_id.is_none() => return Err(STALE.into()),
        Edge::End => target.end_id = file,
    }
    Ok(())
}

impl AssistantHost {
    pub(in crate::services::assistant) async fn edit_preview_frame(
        self: &Arc<Self>,
        identity: Identity,
        a: DeleteRequest,
        mid: String,
        project: VideoProject,
        materials: materials::Plan,
        edit: FrameEdit,
    ) -> Result<Budget, String> {
        let index = frame::editable(&project, &edit.shot_id)?;
        let mut next = project.production.clone().ok_or(STALE)?;
        let expected = std::mem::replace(&mut next.version, id());
        let generation = a.expected_generation;
        self.ensure_current(&identity, generation).await?;
        let offer = match edit.source {
            FrameSource::Generate { offer } => offer,
            local => {
                let source = match local {
                    FrameSource::Replace { attachment_id } => Some(attachment_id),
                    FrameSource::Remove => None,
                    _ => return Err(STALE.into()),
                };
                let store = self.store(&identity.owner)?;
                let host = self.clone();
                let apex = identity.apex.clone();
                let result = blocking(move || {
                    let root = store.attachment_root(&a.session_id)?;
                    store.mutate(&a.session_id, |record| {
                        if record.session.active_run.is_some() {
                            return Err(STALE.into());
                        }
                        project_index(record, &mid, &apex)?;
                        if let Some(aid) = source.as_ref() {
                            frame::check_import(record, root, &mid, aid)?;
                        }
                        assign(&mut next, index, edit.edge, source)?;
                        host.admit(generation)?;
                        replace_budget(record, &mid, &apex, &expected, next.clone())?;
                        Ok(next)
                    })
                })
                .await?;
                self.ensure_current(&identity, generation).await?;
                return Ok(result);
            }
        };
        let models = self.models(&identity.apex).await?;
        let fresh = frame::offer(
            &models.models,
            &project,
            &materials,
            &edit.shot_id,
            edit.edge,
        )?;
        if fresh != offer || fresh.over_limit {
            return Err(STALE.into());
        }
        let model = models
            .models
            .iter()
            .find(|m| m.id == offer.model && m.kind == Kind::Image)
            .ok_or(STALE)?;
        let caps = model.image.as_ref().ok_or(STALE)?;
        let aspect = next.rows[index]
            .selected
            .as_ref()
            .and_then(|s| s.aspect_ratio.as_ref())
            .filter(|r| caps.aspect_ratios.contains(r));
        let position = if edit.edge == Edge::Start {
            "opening"
        } else {
            "closing"
        };
        let scene = description(&project, &project.shots[index], offer.opening_id.is_some());
        let input = next
            .product
            .as_ref()
            .and_then(|p| p.source(&edit.shot_id))
            .or_else(|| photo(&materials));
        let prompt = if project.noncommercial_script() {
            format!("Draw the {position} frame of this scene. Preserve the approved subjects and markings. No added lettering.\n{scene}")
        } else {
            format!(
                "Draw the {position} frame of this commercial shot. Keep the product \
             silhouette, material and markings consistent. No added lettering.\n{scene}"
            )
        };
        let args: ImageArgs = serde_json::from_value(json!({
            "model": offer.model,
            "prompt": prompt,
            "image_ids": input.into_iter().collect::<Vec<_>>(),
            "aspect_ratio": aspect,
        }))
        .map_err(|_| STALE)?;
        let (prompt, params) = image_request(model, None, &args, 0)?;
        next.review.as_mut().ok_or(STALE)?.state = ReviewState::Making;
        let run = self.project_run(identity, a, &mid, &project, &next).await?;
        let work: Result<(), String> = async {
            self.ensure_current(&run.identity, generation).await?;
            self.validate_run(&run)?;
            let prompt = scrub_secrets(&prompt, &run.secrets());
            let result = self
                .make_image(
                    &run,
                    (&mid, &format!("preview-{}", id())),
                    model,
                    &prompt,
                    &params,
                    offer
                        .opening_id
                        .as_ref()
                        .map(|_| ImageContext::Opening(&offer)),
                )
                .await
                .map_err(|(e, _)| e)?;
            let receipt = amount(result["estimatedCostUsd"].as_str().ok_or(STALE)?)?;
            let review = next.review.as_mut().ok_or(STALE)?;
            review.spent_usd = money(
                amount(&review.spent_usd)?
                    .checked_add(receipt)
                    .ok_or(STALE)?,
            );
            next.preview_usd = Some(review.spent_usd.clone());
            next.preview_model = Some(offer.model.clone());
            let total = amount(&next.first_usd)?.checked_add(receipt).ok_or(STALE)?;
            next.first_usd = money(total);
            let limit = amount(&next.limit_usd)?;
            next.below_estimate = total > limit;
            next.reserve_usd = money((limit - total).max(rust_decimal::Decimal::ZERO));
            let file = result["files"]
                .as_array()
                .filter(|v| v.len() == 1)
                .and_then(|v| v[0]["id"].as_str())
                .ok_or(STALE)?;
            assign(&mut next, index, edit.edge, Some(file.into()))?;
            if receipt > amount(&offer.cost_usd)? || next.below_estimate {
                return Err(STALE.into());
            }
            Ok(())
        }
        .await;
        if let Some(review) = next.review.as_mut() {
            review.state = if work.is_ok() {
                ReviewState::Ready
            } else {
                ReviewState::Paused
            };
        }
        let saved = self.save_project(&run, &next).await;
        self.end_regeneration(&run, work.is_ok() && saved.is_ok())
            .await;
        saved?;
        self.ensure_current(&run.identity, generation).await?;
        Ok(next)
    }
}
