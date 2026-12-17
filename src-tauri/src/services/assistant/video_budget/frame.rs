//! A quote for one replacement never admits an operation or changes the project.
use super::*;
use crate::services::assistant::{media_host, types::Attachment};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Edge {
    Start,
    End,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FrameOffer {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opening_id: Option<String>,
    pub version: String,
    pub shot_id: String,
    pub edge: Edge,
    pub model: String,
    pub cost_usd: String,
    pub total_usd: String,
    pub limit_usd: String,
    pub over_limit: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum FrameSource {
    Replace { attachment_id: String },
    Remove,
    Generate { offer: FrameOffer },
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FrameEdit {
    pub shot_id: String,
    pub edge: Edge,
    pub source: FrameSource,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FrameQuoteRequest {
    #[serde(flatten)]
    authority: DeleteRequest,
    version: String,
    message_id: String,
    shot_id: String,
    edge: Edge,
}

// Project imports are private until bound. A current quote may show those
// images to its owner, without granting general attachment or download access.
pub(in crate::services::assistant) fn can_bind(budget: &Budget) -> bool {
    budget.filming.is_none()
        && budget.review.as_ref().is_none_or(|review| {
            review.state == ReviewState::Declined
                && review.frames.is_empty()
                && review.spent_usd == "0"
        })
        && budget
            .product
            .as_ref()
            .is_none_or(|p| p.admissible() && !p.has_photos())
}

pub(in crate::services::assistant) fn imported<'a>(
    record: &'a SessionRecord,
    mid: &str,
    aid: &str,
) -> Result<&'a Attachment, String> {
    validate_id(aid)?;
    let owned = record
        .messages
        .iter()
        .any(|m| m.id == mid && m.attachments.iter().any(|attachment| attachment.id == aid));
    record
        .attachments
        .iter()
        .find(|file| {
            owned
                && file.id == aid
                && file.status == "ready"
                && file.origin.as_deref() == Some("video-input")
                && file.source_message_id.as_deref() == Some(mid)
                && file
                    .details
                    .as_ref()
                    .is_none_or(|d| d.get("videoLayer").is_none())
                && matches!(
                    file.mime_type.as_str(),
                    "image/png" | "image/jpeg" | "image/webp"
                )
        })
        .ok_or_else(|| STALE.into())
}

pub(in crate::services::assistant) fn check_import(
    record: &SessionRecord,
    root: std::path::PathBuf,
    mid: &str,
    aid: &str,
) -> Result<(), String> {
    let file = imported(record, mid, aid)?;
    let image = media_host::read_frame(root, file)?;
    if image.bytes.len() as u64 != file.size_bytes || image.mime != file.mime_type {
        return Err(STALE.into());
    }
    Ok(())
}

// Stage a complete, ordered assignment on the request's private copy. Reprice
// the actual i2v inputs and validate files in the final versioned transaction.
pub(super) fn bind(project: &mut VideoProject, frames: &[Frame]) -> Result<(), String> {
    let budget = project.production.as_mut().ok_or(STALE)?;
    if !can_bind(budget)
        || budget.input_ids != project.input_ids
        || frames.is_empty()
        || frames.len() != project.shots.len()
        || frames.len() != budget.rows.len()
        || frames
            .iter()
            .zip(&project.shots)
            .zip(&budget.rows)
            .any(|((f, s), r)| {
                f.shot_id != s.id || r.shot_id != s.id || f.end_id.is_some() || r.is_local()
            })
    {
        return Err(STALE.into());
    }
    budget.generate_frames = false;
    budget.preview_model = None;
    budget.review = Some(Review {
        state: ReviewState::Ready,
        frames: frames.to_vec(),
        spent_usd: "0".into(),
    });
    Ok(())
}

pub(in crate::services::assistant) fn editable(
    project: &VideoProject,
    shot_id: &str,
) -> Result<usize, String> {
    let budget = project.production.as_ref().ok_or(STALE)?;
    let review = budget
        .review
        .as_ref()
        .filter(|r| r.state == ReviewState::Ready)
        .ok_or(STALE)?;
    let index = project
        .shots
        .iter()
        .position(|s| s.id == shot_id)
        .ok_or(STALE)?;
    if budget.filming.is_some()
        || project.input_ids != budget.input_ids
        || review.frames.len() != project.shots.len()
        || review.frames[index].shot_id != shot_id
        || budget
            .rows
            .get(index)
            .is_none_or(|r| r.shot_id != shot_id || r.is_local())
    {
        return Err(STALE.into());
    }
    Ok(index)
}

// A frame edit can use a private opening only from this exact reviewed
// shot. Keep the normal product view when there is an original photo.
pub(super) fn edit_materials(
    record: &SessionRecord,
    root: std::path::PathBuf,
    mid: &str,
    project: &VideoProject,
    shot_id: &str,
    plan: &mut materials::Plan,
) -> Result<(), String> {
    let index = editable(project, shot_id)?;
    if photo(plan).is_some() {
        return Ok(());
    }
    let review = project
        .production
        .as_ref()
        .and_then(|q| q.review.as_ref())
        .ok_or(STALE)?;
    let opening = &review.frames[index].attachment_id;
    let file = record
        .attachments
        .iter()
        .find(|f| &f.id == opening)
        .ok_or(STALE)?;
    if file.origin.as_deref() == Some("video-input") {
        check_import(record, root, mid, opening)?;
        plan.first_frame = Some(opening.clone());
    }
    Ok(())
}

pub(in crate::services::assistant) fn offer(
    models: &[Model],
    project: &VideoProject,
    materials: &materials::Plan,
    shot_id: &str,
    edge: Edge,
) -> Result<FrameOffer, String> {
    editable(project, shot_id)?;
    let budget = project.production.as_ref().ok_or(STALE)?;
    if !budget.complete {
        return Err(STALE.into());
    }
    let (model, cost) = preview(models, materials, 1, true);
    let price = cost.ok_or(INVALID)?;
    let total = amount(&budget.first_usd)?
        .checked_add(price)
        .ok_or(INVALID)?;
    Ok(FrameOffer {
        opening_id: materials
            .first_frame
            .as_ref()
            .filter(|id| !project.input_ids.contains(id))
            .cloned(),
        version: budget.version.clone(),
        shot_id: shot_id.into(),
        edge,
        model: model.ok_or(INVALID)?,
        cost_usd: money(price),
        total_usd: money(total),
        limit_usd: budget.limit_usd.clone(),
        over_limit: total > amount(&budget.limit_usd)?,
    })
}

impl AssistantHost {
    pub async fn video_frame_quote(
        self: &Arc<Self>,
        request: FrameQuoteRequest,
    ) -> Result<FrameOffer, String> {
        let identity = self.identity().await?;
        let a = request.authority;
        let generation = a.expected_generation;
        if identity.owner != a.expected_owner {
            return Err(IDENTITY_CHANGED.into());
        }
        self.ensure_current(&identity, generation).await?;
        validate_id(&a.session_id)?;
        validate_id(&request.message_id)?;
        let store = self.store(&identity.owner)?;
        let apex = identity.apex.clone();
        let shot_id = request.shot_id.clone();
        let (project, materials) = blocking(move || {
            let record = store.load_record(&a.session_id)?;
            let index = project_index(&record, &request.message_id, &apex)?;
            let project = record.messages[index].video_project.clone().ok_or(STALE)?;
            if project
                .production
                .as_ref()
                .is_none_or(|p| p.version != request.version)
                || record.session.active_run.is_some()
            {
                return Err(STALE.into());
            }
            let (_, items) = media_tools::host::read_materials(
                &record,
                store.attachment_root(&a.session_id)?,
                &project.input_ids,
            )?;
            let mut plan = materials::plan(&items, materials::Use::Auto)?;
            edit_materials(
                &record,
                store.attachment_root(&a.session_id)?,
                &request.message_id,
                &project,
                &shot_id,
                &mut plan,
            )?;
            Ok((project, plan))
        })
        .await?;
        let models = self.models(&identity.apex).await?;
        self.ensure_current(&identity, generation).await?;
        offer(
            &models.models,
            &project,
            &materials,
            &request.shot_id,
            request.edge,
        )
    }
}
