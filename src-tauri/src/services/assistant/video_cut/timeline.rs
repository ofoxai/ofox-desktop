//! Non-destructive editing. Shot identity follows the storyboard, display
//! order and in/out points follow a separate, revision-checked timeline.
use super::super::video_budget::{LocalMotion, ReviewState};
use super::*;
use std::collections::HashSet;
pub(super) const STALE: &str = "assistant_video_cut_stale";

/// Relative magnification and focal point on a single immutable still.
/// These numbers are never interpreted as filter expressions supplied by a client.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PhotoMove {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ambient: bool,
    pub start_zoom: u16,
    pub end_zoom: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak_zoom: Option<u16>,
    pub x: u8,
    pub y: u8,
}
impl PhotoMove {
    fn valid(self) -> bool {
        if self.ambient {
            return (self.start_zoom, self.end_zoom, self.x, self.y) == (100, 100, 50, 50)
                && self.peak_zoom.is_none();
        }
        (100..=300).contains(&self.start_zoom)
            && (100..=300).contains(&self.end_zoom)
            && self.peak_zoom.is_none_or(|peak| {
                self.start_zoom == 100 && self.end_zoom == 100 && (101..=300).contains(&peak)
            })
            && self.x <= 100
            && self.y <= 100
    }
}

fn zero(value: &u64) -> bool {
    *value == 0
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TimelineClip {
    pub shot_id: String,
    pub source_id: Option<String>,
    pub start_frame: u64,
    pub frames: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub photo_move: Option<PhotoMove>,
    #[serde(default, skip_serializing_if = "zero")]
    pub hold_frames: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Timeline {
    #[serde(default)]
    pub framing: Framing,
    #[serde(default)]
    pub mix: mix::Mix,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<brand::Layer>,
    pub version: String,
    pub clips: Vec<TimelineClip>,
    pub output_id: Option<String>,
}

pub(super) fn version(plan: &VideoProject) -> Option<&str> {
    plan.timeline.as_ref().map(|t| t.version.as_str())
}

// A text edit preserves clip identity and the last export. The timeline
// version alone therefore cannot authorize completion of an older render.
pub(super) fn revision(plan: &VideoProject) -> Option<&str> {
    plan.edit_history.last().map(|edit| edit.id.as_str())
}

fn from_sources(plan: &VideoProject, ids: &[String]) -> Result<Vec<TimelineClip>, String> {
    if ids.len() != plan.shots.len() {
        return Err(FAILED.into());
    }
    Ok(plan
        .shots
        .iter()
        .zip(ids)
        .map(|(s, source)| TimelineClip {
            shot_id: s.id.clone(),
            source_id: Some(source.clone()),
            start_frame: 0,
            photo_move: None,
            hold_frames: 0,
            frames: u64::from(s.duration) * 24,
        })
        .collect())
}

// Construct the same local framing and holds before the cloud outputs exist.
// Cloud slots have no source and cannot be passed to the renderer.
pub(super) fn planned_clips(plan: &VideoProject) -> Result<Vec<TimelineClip>, String> {
    let frames = &plan
        .production
        .as_ref()
        .and_then(|b| b.review.as_ref())
        .ok_or(STALE)?
        .frames;
    let ids = frames
        .iter()
        .map(|f| f.attachment_id.clone())
        .collect::<Vec<_>>();
    let mut clips = from_sources(plan, &ids)?;
    timed_holds(plan, &mut clips);
    apply_local_motion(plan, &mut clips)?;
    for c in &mut clips {
        if c.photo_move.is_none() {
            c.source_id = None;
        }
    }
    Ok(clips)
}

// A new approved sequence may follow a saved full-length photo version.
// Drafts and arbitrary timeline edits must be resolved before any charge.
pub(in crate::services::assistant) fn can_finish_production(plan: &VideoProject) -> bool {
    plan.timeline.as_ref().is_none_or(|t| {
        t.output_id.is_some()
            && t.layer
                .as_ref()
                .is_none_or(|l| l.brand.check_copy(plan).is_ok())
            && (plan
                .production
                .as_ref()
                .is_none_or(|q| q.narration.is_none())
                || t.mix.can_include_narration())
            && t.clips.len() == plan.shots.len()
            && t.clips.iter().zip(&plan.shots).all(|(c, s)| {
                c.photo_move.is_some()
                    && c.shot_id == s.id
                    && c.start_frame == 0
                    && c.frames == u64::from(s.duration) * 24
            })
    })
}

pub(super) fn filming(plan: &VideoProject) -> bool {
    plan.production
        .as_ref()
        .and_then(|q| q.filming.as_ref())
        .is_some_and(|f| !matches!(f.state.as_str(), "completed" | "cancelled" | "paused"))
}

fn still(plan: &VideoProject, lib: &Library, source: &str) -> bool {
    plan.input_ids.as_slice() == [source]
        && lib.logos.iter().any(|item| item.id == source)
        && plan.shots.iter().all(|s| s.photo.unwrap_or(1) == 1)
}

// Use the per-shot verified view when available. Never resolve a multi-image
// selection by arbitrary attachment order.
fn original<'a>(plan: &'a VideoProject, shot_id: &str) -> Option<&'a str> {
    let shot = plan.shots.iter().find(|s| s.id == shot_id)?;
    if let Some(product) = plan.production.as_ref().and_then(|q| q.product.as_ref()) {
        return product
            .source(shot_id)
            .filter(|id| plan.input_ids.iter().any(|v| v == id));
    }
    let number = shot
        .photo
        .or_else(|| (plan.input_ids.len() == 1).then_some(1))?;
    plan.input_ids
        .get(usize::from(number.checked_sub(1)?))
        .map(String::as_str)
}

pub(super) fn reviewed<'a>(plan: &'a VideoProject, shot_id: &str) -> Option<&'a str> {
    let q = plan
        .production
        .as_ref()
        .filter(|q| q.input_ids == plan.input_ids)?;
    let review = q
        .review
        .as_ref()
        .filter(|r| r.state == ReviewState::Ready)?;
    Some(
        &review
            .frames
            .iter()
            .find(|f| f.shot_id == shot_id)?
            .attachment_id,
    )
}

pub(super) fn repair_source<'a>(plan: &'a VideoProject, shot_id: &str) -> Option<&'a str> {
    original(plan, shot_id).or_else(|| reviewed(plan, shot_id))
}

fn bound_still(plan: &VideoProject, lib: &Library, shot_id: &str, source: &str) -> bool {
    lib.stills.contains(source)
        && (original(plan, shot_id) == Some(source)
            || reviewed(plan, shot_id) == Some(source)
            || still(plan, lib, source))
}

fn local_move(motion: &LocalMotion, paired: bool) -> PhotoMove {
    let push = motion.kind == "push";
    PhotoMove {
        ambient: motion.kind == "ambient",
        start_zoom: if motion.kind == "pull" {
            motion.zoom
        } else {
            100
        },
        end_zoom: if push && paired { motion.zoom } else { 100 },
        peak_zoom: (push && !paired).then_some(motion.zoom),
        x: motion.x,
        y: motion.y,
    }
}

// Match adjacent cut points only when the exact picture, crop and zoom agree.
// An isolated push returns to the full picture before the next cut or hold.
fn apply_local_motion(plan: &VideoProject, clips: &mut [TimelineClip]) -> Result<(), String> {
    let Some(q) = plan.production.as_ref() else {
        return Ok(());
    };
    for (index, row) in q.rows.iter().enumerate() {
        let Some(motion) = &row.local_motion else {
            continue;
        };
        let source = reviewed(plan, &row.shot_id).ok_or(STALE)?;
        let paired = q.rows.get(index + 1).is_some_and(|next| {
            reviewed(plan, &next.shot_id) == Some(source)
                && next.local_motion.as_ref().is_some_and(|m| {
                    m.kind == "pull" && (m.zoom, m.x, m.y) == (motion.zoom, motion.x, motion.y)
                })
        });
        let clip = clips.get_mut(index).ok_or(STALE)?;
        if !motion.valid()
            || clip.shot_id != row.shot_id
            || clip.source_id.as_deref() != Some(source)
            || q.review
                .as_ref()
                .and_then(|r| r.frames.get(index))
                .is_none_or(|frame| frame.shot_id != row.shot_id || frame.end_id.is_some())
        {
            return Err(STALE.into());
        }
        clip.photo_move = Some(local_move(motion, paired));
    }
    Ok(())
}

// Each seam has one shared zoom value. Never reset the framing between shots.
fn movement(
    plan: &VideoProject,
    lib: &Library,
    action: &Action,
) -> Result<Vec<TimelineClip>, String> {
    let Action::PhotoCut {
        version: base,
        source_id,
        push_in,
        zoom,
        x,
        y,
        ..
    } = action
    else {
        return Err(FAILED.into());
    };
    if base.as_deref() != version(plan)
        || plan
            .timeline
            .as_ref()
            .is_some_and(|t| t.output_id.is_none())
        || filming(plan)
    {
        return Err(STALE.into());
    }
    if !(2..=60).contains(&plan.shots.len())
        || !still(plan, lib, source_id)
        || !(101..=300).contains(zoom)
    {
        return Err(FAILED.into());
    }
    let mut clips = match &plan.timeline {
        Some(t) => t.clips.clone(),
        None => from_sources(plan, &vec![source_id.clone(); plan.shots.len()])?,
    };
    validate(plan, lib, &clips)?;
    timed_holds(plan, &mut clips);
    // A full-shot hold shares its framing on both boundaries.
    let moves = |c: &TimelineClip| c.frames > 1 && c.hold_frames < c.frames;
    let count = clips.iter().filter(|c| moves(c)).count();
    let first = usize::from(*push_in && count > 1);
    let level = |at: usize| -> u16 {
        if at < first || count == 0 {
            100
        } else {
            100 + ((count - at) * usize::from(*zoom - 100) / (count - first)) as u16
        }
    };
    let mut position = 0;
    for c in &mut clips {
        let start_zoom = level(position);
        position += usize::from(moves(c));
        c.source_id = Some(source_id.clone());
        c.photo_move = Some(PhotoMove {
            ambient: false,
            start_zoom,
            end_zoom: level(position),
            peak_zoom: None,
            x: *x,
            y: *y,
        });
    }
    Ok(clips)
}

fn timed_holds(plan: &VideoProject, clips: &mut [TimelineClip]) {
    for c in clips {
        c.hold_frames = 0;
        if let Some(shot) = plan.shots.iter().find(|s| s.id == c.shot_id) {
            if let Some(hold) = quality::closing_hold_frames(shot) {
                let before = u64::from(shot.duration)
                    .saturating_mul(24)
                    .saturating_sub(hold as u64);
                c.hold_frames = (c.start_frame + c.frames)
                    .saturating_sub(before)
                    .min(c.frames);
            }
        }
    }
}

pub(super) fn validate(
    plan: &VideoProject,
    lib: &Library,
    clips: &[TimelineClip],
) -> Result<(), String> {
    if clips.len() != plan.shots.len() || !(2..=60).contains(&clips.len()) {
        return Err(FAILED.into());
    }
    let mut seen = HashSet::new();
    for clip in clips {
        let shot = plan
            .shots
            .iter()
            .find(|s| s.id == clip.shot_id)
            .ok_or(FAILED)?;
        let end = clip.start_frame.checked_add(clip.frames).ok_or(FAILED)?;
        if !seen.insert(&clip.shot_id)
            || clip.frames == 0
            || clip.hold_frames > clip.frames
            || clip.photo_move.is_some_and(|movement| {
                !movement.valid()
                    || clip
                        .source_id
                        .as_deref()
                        .is_none_or(|source| !bound_still(plan, lib, &shot.id, source))
            })
            || end > u64::from(shot.duration) * 24
            || clip
                .source_id
                .as_ref()
                .is_some_and(|id| !lib.sources.iter().any(|f| &f.id == id))
        {
            return Err(FAILED.into());
        }
    }
    Ok(())
}

pub(super) fn for_render(
    plan: &VideoProject,
    lib: &Library,
    action: &Action,
) -> Result<Vec<TimelineClip>, String> {
    let mut clips = match action {
        Action::Assemble { version, .. }
        | Action::ReplacePhoto { version, .. }
        | Action::ReplaceShot { version, .. }
        | Action::Remix { version, .. }
        | Action::Reframe { version, .. }
        | Action::Package { version, .. } => plan
            .timeline
            .as_ref()
            .filter(|t| &t.version == version)
            .ok_or(STALE)?
            .clips
            .clone(),
        Action::PhotoCut { .. } => movement(plan, lib, action)?,
        Action::Render { source_ids, .. } | Action::FinishProduction { source_ids, .. } => {
            if !can_finish_production(plan)
                || (plan.timeline.is_some() && matches!(action, Action::Render { .. }))
            {
                return Err(STALE.into());
            }
            from_sources(plan, source_ids)?
        }
        _ => return Err(FAILED.into()),
    };
    if matches!(action, Action::FinishProduction { .. }) {
        timed_holds(plan, &mut clips);
        apply_local_motion(plan, &mut clips)?;
    }
    if let Action::ReplacePhoto {
        shot_id,
        motion,
        source_id,
        ..
    } = action
    {
        if !motion.valid()
            || filming(plan)
            || plan.timeline.as_ref().is_none_or(|t| t.output_id.is_none())
            || plan
                .production
                .as_ref()
                .and_then(|b| b.filming.as_ref())
                .is_some_and(|f| !matches!(f.state.as_str(), "completed" | "cancelled"))
        {
            return Err(STALE.into());
        }
        let source = lib
            .repair_sources
            .get(shot_id)
            .filter(|id| *id == source_id)
            .ok_or(STALE)?
            .as_str();
        let index = clips
            .iter()
            .position(|c| c.shot_id == *shot_id)
            .ok_or(STALE)?;
        let next = clips.get(index + 1);
        let paired = next.is_some_and(|c| {
            c.source_id.as_deref() == Some(source)
                && c.photo_move
                    .is_some_and(|m| (m.start_zoom, m.x, m.y) == (motion.zoom, motion.x, motion.y))
        });
        let clip = &mut clips[index];
        clip.source_id = Some(source.to_owned());
        clip.photo_move = Some(local_move(motion, paired));
        timed_holds(plan, std::slice::from_mut(clip));
    }
    if let Action::ReplaceShot {
        shot_id,
        previous,
        source_id,
        ..
    } = action
    {
        let clip = clips
            .iter_mut()
            .find(|c| c.shot_id == *shot_id && c.source_id.as_ref() == Some(previous))
            .ok_or(STALE)?;
        clip.photo_move = None;
        clip.source_id = Some(source_id.clone());
    }
    validate(plan, lib, &clips)?;
    Ok(clips)
}

impl Project {
    pub(super) fn edit(
        &self,
        action: Action,
        check: impl FnOnce() -> Result<(), String>,
    ) -> Result<Library, String> {
        self.store.mutate(&self.scope.session_id, |record| {
            let plan = self.plan(record)?;
            let lib = self.collect(record)?;
            let (base, clips, output_id, mix, layer, framing) = match action {
                Action::Edit {
                    version,
                    clips,
                    mix,
                } => (
                    version,
                    clips,
                    None,
                    mix.or_else(|| plan.timeline.as_ref().map(|t| t.mix.clone()))
                        .unwrap_or_default(),
                    plan.timeline.as_ref().and_then(|t| t.layer.clone()),
                    plan.timeline
                        .as_ref()
                        .map(|t| t.framing)
                        .unwrap_or_default(),
                ),
                Action::Restore {
                    version,
                    attachment_id,
                } => {
                    let output = lib
                        .outputs
                        .iter()
                        .find(|e| e.id == attachment_id)
                        .ok_or(FAILED)?;
                    let file = record
                        .attachments
                        .iter()
                        .find(|f| f.id == attachment_id)
                        .ok_or(FAILED)?;
                    let details = file.details.as_ref().ok_or(FAILED)?;
                    let clips = match details["videoCut"].get("clips") {
                        Some(data) => serde_json::from_value(data.clone()).map_err(|_| FAILED)?,
                        None => from_sources(plan, output.source_ids.as_deref().ok_or(FAILED)?)?,
                    };
                    let path = self
                        .store
                        .attachment_root(&self.scope.session_id)?
                        .join(&file.id);
                    let (_, len) = attachments::open_written(&path, MAX_VIDEO_BYTES)?;
                    if len != file.size_bytes || len == 0 {
                        return Err(FAILED.into());
                    }
                    let mix = details["videoCut"]
                        .get("mix")
                        .cloned()
                        .map(serde_json::from_value)
                        .transpose()
                        .map_err(|_| FAILED)?
                        .unwrap_or_default();
                    let layer = serde_json::from_value(details["videoCut"]["layer"].clone())
                        .map_err(|_| FAILED)?;
                    let framing = lib.layouts.get(&attachment_id).copied().unwrap_or_default();
                    (version, clips, Some(attachment_id), mix, layer, framing)
                }
                _ => return Err(FAILED.into()),
            };
            if base.as_deref() != version(plan) || filming(plan) {
                return Err(STALE.into());
            }
            if record.session.active_run.is_some() {
                return Err("assistant_session_busy".into());
            }
            validate(plan, &lib, &clips)?;
            mix.validate(&lib, &clips)?;
            // Restoring publishes an existing cut as current. Editing only
            // saves a draft, so the user can remove an orphaned voice track
            // before correcting its captions. Rendering rechecks the layer.
            if let (Some(_), Some(layer)) = (&output_id, &layer) {
                layer.brand.check_copy(plan)?;
            }
            check()?;
            let project = record
                .messages
                .iter_mut()
                .find(|m| m.id == self.scope.message_id)
                .and_then(|m| m.video_project.as_mut())
                .ok_or(FAILED)?;
            project.timeline = Some(Timeline {
                framing,
                layer,
                mix,
                version: id(),
                clips,
                output_id,
            });
            self.collect(record)
        })
    }
}
