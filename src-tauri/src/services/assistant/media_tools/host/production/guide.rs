//! One explicit motion-reference request. Do not make previews selectable in
//! ordinary chat, regeneration or any other project's material list.
use super::*;
use crate::services::assistant::video_cut::blender::{motion_reference, Preview};

pub(super) fn authorize(q: &mut Budget, g: &MotionGuide, apex: &str) -> Result<(), String> {
    validate_id(&g.preview_id)?;
    let index = q.filming.as_ref().map_or(0, |f| f.jobs.len());
    let row = q
        .rows
        .iter()
        .skip(index)
        .find(|row| !row.is_local())
        .ok_or(STALE)?;
    let selected = row.selected.as_ref().ok_or(STALE)?;
    if !g.accept_unknown_cost
        || g.apex != apex
        || selected.model == LOCAL_MODEL
        || !selected.supports_guide
        || g.shot_id != row.shot_id
        || g.model != selected.model
        || q.narration.is_some()
        || !q.retakes.is_empty()
        || q.below_estimate
        || q.review
            .as_ref()
            .is_none_or(|r| r.state != ReviewState::Ready)
        || q.product
            .as_ref()
            .is_none_or(|p| !p.allows_motion(&g.shot_id))
        || q.filming.as_ref().is_some_and(|f| {
            f.state != "paused"
                || f.jobs.iter().any(|j| {
                    j.status != "completed" || j.output_id.is_none() || j.cost_usd.is_none()
                })
        })
    {
        return Err(STALE.into());
    }
    q.filming.get_or_insert_with(Filming::default).one_only = true;
    if !sequence::within_limit(q)? {
        return Err(STALE.into());
    }
    Ok(())
}

/// Retain the media journal. A declined request never consumes a shot, but
/// an ambiguous response must keep blocking both another guide and fallback.
pub(super) fn release_refused(q: &mut Budget, media: &MediaRecord, call: &str) -> bool {
    let Some(f) = q.filming.as_mut() else {
        return false;
    };
    if media.kind != "video"
        || media.tool_call_id.as_deref() != Some(call)
        || media.status != "failed"
        || media.cost.as_deref() != Some("0")
        || f.jobs
            .last()
            .is_none_or(|j| j.call_id != call || j.guide.is_none())
    {
        return false;
    }
    f.jobs.pop();
    f.state = "paused".into();
    if f.jobs.is_empty() {
        q.filming = None;
    }
    q.guide_refused = true;
    true
}

impl AssistantHost {
    pub(super) async fn prepare_guided(
        &self,
        identity: &Identity,
        sid: &str,
        mid: &str,
        guide: &MotionGuide,
        shot: &mut PreparedVideo,
    ) -> Result<(), String> {
        let bytes = blocking({
            let store = self.store(&identity.owner)?;
            let sid = sid.to_owned();
            let mid = mid.to_owned();
            let g = guide.clone();
            move || {
                let record = store.load_record(&sid)?;
                let message = &record.messages[project_index(&record, &mid, &g.apex)?];
                let project = message.video_project.as_ref().ok_or(STALE)?;
                let file = record
                    .attachments
                    .iter()
                    .find(|f| {
                        f.id == g.preview_id
                            && f.source_message_id.as_deref() == Some(mid.as_str())
                            && message.attachments.iter().any(|a| a.id == f.id)
                    })
                    .ok_or(STALE)?;
                Preview::read(file, project)
                    .filter(|p| {
                        p.shot_id == g.shot_id
                            && p.digest.as_deref() == Some(g.digest.as_str())
                            && (!p.changes_view() || g.confirm_views)
                    })
                    .ok_or(STALE)?;
                use std::io::Read;
                let path = store.attachment_root(&sid)?.join(&file.id);
                let (reader, len) = attachments::open_written(&path, VIDEO_REFERENCE_BYTES)?;
                let mut bytes = Vec::new();
                reader
                    .take(len + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|_| STALE)?;
                if file.size_bytes != len
                    || len != bytes.len() as u64
                    || bytes.len() < 12
                    || &bytes[4..8] != b"ftyp"
                    || format!("{:x}", Sha256::digest(&bytes)) != g.digest
                {
                    return Err(STALE.into());
                }
                Ok(bytes)
            }
        })
        .await?;
        let mut items: Vec<_> = shot
            .plan
            .ids()
            .into_iter()
            .map(|id| Material {
                id,
                kind: materials::Kind::Image,
                duration_ms: None,
            })
            .collect();
        items.push(Material {
            id: guide.preview_id.clone(),
            kind: materials::Kind::Video,
            duration_ms: None,
        });
        let plan = materials::plan(&items, materials::Use::Reference)?;
        if plan.mode() != "v2v" {
            return Err(STALE.into());
        }
        let catalog = self.models(&identity.apex).await?;
        let model = pick_model(&catalog.models, Kind::Video, Some(&guide.model), None)?;
        if model.id != guide.model || shot.model != guide.model {
            return Err(STALE.into());
        }
        let args = VideoArgs {
            model: Some(model.id.clone()),
            duration: Some(shot.request.duration),
            resolution: Some(shot.request.resolution.clone()),
            aspect_ratio: shot.request.aspect_ratio.clone(),
            generate_audio: Some(shot.request.generate_audio),
            material_ids: plan.ids(),
            material_use: materials::Use::Reference,
            prompt: format!(
                "Follow only the camera motion of the reference video. \
                 Use the image references for subject appearance.\n{}",
                shot.prompt
            ),
        };
        let (prompt, request) = video_request(model, None, &args, &plan)?;
        let prices = self
            .env
            .provider_prices(&identity.apex, &guide.model)
            .await
            .ok();
        if prices
            .as_ref()
            .and_then(|p| video::estimate_for_plan(p, &request, &plan))
            .is_some()
        {
            // A future priced route must present its quote first.
            return Err(STALE.into());
        }
        // Only transform the verified snapshot. Never reopen the original
        // attachment or change the preview the user approved.
        let bytes =
            motion_reference(&guide.model, bytes, request.duration, VIDEO_REFERENCE_BYTES).await?;
        shot.prompt = prompt;
        shot.request = request;
        shot.plan = plan;
        shot.estimate = None;
        shot.files
            .insert(guide.preview_id.clone(), ("video/mp4".into(), bytes));
        Ok(())
    }
}
