//! Local-only storyboard assembly. Never grants generation or network access.
pub mod blender;
pub mod brand;
pub(in crate::services::assistant) mod continuity;
mod delivery;
mod engine;
mod framing;
pub use framing::Framing;
pub mod mix;
pub mod quality;
mod review;
mod subtitles;
mod timeline;
pub(in crate::services::assistant) use timeline::can_finish_production;
pub use timeline::{Timeline, TimelineClip};
pub(crate) mod render;
use super::{
    attachments,
    host::{blocking, AssistantHost, IDENTITY_CHANGED, STATE},
    store::{AssistantStore, SessionRecord},
    types::{id, validate_id, Attachment, VideoProject},
    video::MAX_VIDEO_BYTES,
    video_budget::{frame, ReviewState},
};
use crate::config::FileTxn;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs,
    io::{Read, Seek},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tokio::sync::watch;

const FAILED: &str = "assistant_video_cut_failed";
const CANCELLED: &str = "assistant_video_cut_cancelled";
const UNAVAILABLE: &str = "assistant_video_cut_unavailable";

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Scope {
    pub session_id: String,
    pub message_id: String,
    pub expected_owner: String,
    pub expected_generation: u64,
}

#[derive(Deserialize)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Action {
    /// Only a completed, host-scheduled retake may publish this change.
    #[serde(skip)]
    ReplaceShot {
        job_id: String,
        version: String,
        shot_id: String,
        previous: String,
        source_id: String,
        change: Option<mix::MixChange>,
    },
    ReplacePhoto {
        source_id: String,
        job_id: String,
        version: String,
        shot_id: String,
        motion: super::video_budget::LocalMotion,
    },
    Inspect,
    Deliver {
        job_id: String,
        version: String,
    },
    BlenderStatus,
    Previs {
        job_id: String,
        shot_id: String,
        scene: blender::Scene,
    },
    Edit {
        version: Option<String>,
        clips: Vec<TimelineClip>,
        mix: Option<mix::Mix>,
    },
    Restore {
        version: Option<String>,
        attachment_id: String,
    },
    Assemble {
        version: String,
        job_id: String,
    },
    Import,
    ImportAudio,
    ImportImage,
    ImportModel,
    Reframe {
        version: String,
        job_id: String,
        framing: Framing,
    },
    Package {
        version: String,
        job_id: String,
        brand: brand::Brand,
        atlas: Option<String>,
    },
    Remix {
        version: String,
        job_id: String,
        change: mix::MixChange,
    },
    PhotoCut {
        version: Option<String>,
        job_id: String,
        source_id: String,
        push_in: bool,
        zoom: u16,
        x: u8,
        y: u8,
    },
    Render {
        job_id: String,
        source_ids: Vec<String>,
    },
    /// Only the host may finalize an approved automatic production.
    #[serde(skip)]
    FinishProduction {
        job_id: String,
        source_ids: Vec<String>,
    },
    Cancel {
        job_id: String,
    },
}

#[derive(Deserialize)]
pub struct Request {
    #[serde(flatten)]
    pub scope: Scope,
    #[serde(flatten)]
    pub action: Action,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_ids: Option<Vec<String>>,
}

#[derive(Serialize, Debug)]
pub struct Library {
    #[serde(rename = "canMatchEdges", skip_serializing_if = "std::ops::Not::not")]
    pub can_match_edges: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery: Option<delivery::ResultFiles>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blender: Option<String>,
    pub previews: Vec<blender::Preview>,
    pub models: Vec<blender::model::Model>,
    pub timeline: Option<Timeline>,
    pub audio: Vec<Entry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub narration: Option<Entry>,
    pub logos: Vec<Entry>,
    pub images: Vec<Entry>,
    pub layouts: std::collections::BTreeMap<String, Framing>,
    pub variants: std::collections::BTreeMap<String, brand::Exports>,
    #[serde(skip)]
    stills: std::collections::HashSet<String>,
    #[serde(
        rename = "repairSources",
        skip_serializing_if = "std::collections::BTreeMap::is_empty"
    )]
    repair_sources: std::collections::BTreeMap<String, String>,
    pub sources: Vec<Entry>,
    pub outputs: Vec<Entry>,
}

pub(super) struct Job {
    scope: Scope,
    id: String,
    cancel: watch::Sender<bool>,
}

// One local encoder per host. A stale cancel may never interrupt another job.
struct Lease<'a>(&'a Mutex<Option<Job>>);
impl Drop for Lease<'_> {
    fn drop(&mut self) {
        if let Ok(mut active) = self.0.lock() {
            active.take();
        }
    }
}

struct Project {
    store: AssistantStore,
    scope: Scope,
    apex: String,
}
impl Project {
    fn plan<'a>(&self, record: &'a SessionRecord) -> Result<&'a VideoProject, String> {
        if record.session.deleted_at.is_some() {
            return Err("assistant_session_deleted".into());
        }
        let plan = record
            .messages
            .iter()
            .find(|m| {
                m.id == self.scope.message_id
                    && m.role == "assistant"
                    && m.status == "completed"
                    && !m.superseded
            })
            .and_then(|m| m.video_project.as_ref())
            .ok_or(FAILED)?;
        if plan.apex.as_ref() != Some(&self.apex) {
            return Err(IDENTITY_CHANGED.into());
        }
        Ok(plan)
    }

    fn collect(&self, record: &SessionRecord) -> Result<Library, String> {
        let plan = self.plan(record)?;
        let mut lib = Library {
            can_match_edges: plan.timeline.as_ref().is_some_and(|t| {
                (0..t.clips.len()).any(|i| continuity::join(plan, &t.clips, i, None).is_some())
            }),
            delivery: None,
            blender: None,
            previews: vec![],
            models: vec![],
            timeline: plan.timeline.clone(),
            audio: vec![],
            narration: None,
            logos: vec![],
            images: vec![],
            layouts: Default::default(),
            variants: Default::default(),
            stills: Default::default(),
            repair_sources: Default::default(),
            sources: vec![],
            outputs: vec![],
        };
        // A stopped preview can still be cut locally. Never change the
        // review state or grant the imported still to a cloud tool.
        let local_recovery = plan.production.as_ref().is_some_and(|q| {
            q.input_ids == plan.input_ids
                && q.filming.is_none()
                && q.review
                    .as_ref()
                    .is_some_and(|r| r.state == ReviewState::Paused)
        });
        for file in &record.attachments {
            if file.status != "ready" || validate_id(&file.id).is_err() {
                continue;
            }
            if file.mime_type == blender::model::MIME {
                if let Some(model) =
                    blender::model::Model::from_file(file, record, &self.scope.message_id)
                {
                    lib.models.push(model);
                }
                continue;
            }
            if matches!(file.mime_type.as_str(), "audio/wav" | "audio/mpeg") {
                if file.mime_type == "audio/wav"
                    && file.origin.as_deref() == Some("generated")
                    && file.source_message_id.as_ref() == Some(&self.scope.message_id)
                    && plan
                        .production
                        .as_ref()
                        .and_then(|q| q.narration.as_ref())
                        .is_some_and(|n| {
                            matches!(n.status.as_str(), "completed" | "tooLong")
                                && n.output_id.as_ref() == Some(&file.id)
                                && n.call_id.as_deref().is_some_and(|call| {
                                    record.messages.iter().any(|m| {
                                        m.id == self.scope.message_id
                                            && m.attachments.iter().any(|a| a.id == file.id)
                                            && m.media_for(Some(call)).is_some_and(|media| {
                                                media.kind == "speech"
                                                    && media.apex.as_ref() == Some(&self.apex)
                                                    && media.model == n.script.model
                                                    && media.status == "completed"
                                                    && media.tool_call_id.as_deref() == Some(call)
                                                    && media.outputs.as_slice()
                                                        == [file.id.as_str()]
                                            })
                                    })
                                })
                        })
                {
                    lib.narration = Some(Entry {
                        id: file.id.clone(),
                        name: file.name.clone(),
                        source_ids: None,
                    });
                }
                if file.origin.as_deref() == Some("video-input")
                    && file.source_message_id.as_ref() == Some(&self.scope.message_id)
                    && record.messages.iter().any(|m| {
                        m.id == self.scope.message_id
                            && m.attachments.iter().any(|f| f.id == file.id)
                    })
                {
                    lib.audio.push(Entry {
                        id: file.id.clone(),
                        name: file.name.clone(),
                        source_ids: None,
                    });
                }
                continue;
            }
            if file
                .details
                .as_ref()
                .is_some_and(|d| d.get("videoLayer").is_some())
                || file.origin.as_deref() == Some(super::video_reference::ORIGIN)
                || demuxer(file).is_none()
            {
                continue;
            }
            if !record
                .messages
                .iter()
                .any(|m| !m.superseded && m.attachments.iter().any(|a| a.id == file.id))
            {
                continue;
            }
            if file
                .details
                .as_ref()
                .is_some_and(|d| d.get("videoPrevis").is_some())
            {
                let Some(preview) = blender::Preview::read(file, plan) else {
                    continue;
                };
                if file.source_message_id.as_ref() != Some(&self.scope.message_id)
                    || !record.messages.iter().any(|m| {
                        m.id == self.scope.message_id
                            && m.attachments.iter().any(|a| a.id == file.id)
                    })
                {
                    continue;
                }
                lib.previews.push(preview);
            }
            if let Some(cut) = file.details.as_ref().and_then(|d| d.get("videoCut")) {
                if file.source_message_id.as_ref() == Some(&self.scope.message_id)
                    && file.origin.as_deref() == Some("generated")
                    && file.mime_type == "video/mp4"
                    && cut["apex"] == self.apex
                {
                    if let Some(value) = cut.get("framing") {
                        let framing = serde_json::from_value(value.clone()).map_err(|_| FAILED)?;
                        lib.layouts.insert(file.id.clone(), framing);
                    }
                    if !cut["variants"].is_null() {
                        let extra =
                            serde_json::from_value(cut["variants"].clone()).map_err(|_| FAILED)?;
                        lib.variants.insert(file.id.clone(), extra);
                    }
                    lib.outputs.push(Entry {
                        id: file.id.clone(),
                        name: file.name.clone(),
                        source_ids: Some(
                            serde_json::from_value(cut["sourceIds"].clone()).unwrap_or_default(),
                        ),
                    });
                }
                continue;
            }
            if file.origin.as_deref() == Some("video-input")
                && file.source_message_id.as_ref() != Some(&self.scope.message_id)
            {
                continue;
            }
            if record
                .messages
                .iter()
                .flat_map(|m| m.media.iter().chain(&m.generations))
                .any(|m| {
                    m.outputs.contains(&file.id) && m.apex.as_ref().is_some_and(|a| a != &self.apex)
                })
            {
                continue;
            }
            if file.mime_type.starts_with("image/")
                && matches!(file.origin.as_deref(), None | Some("video-input"))
            {
                lib.logos.push(Entry {
                    id: file.id.clone(),
                    name: file.name.clone(),
                    source_ids: None,
                });
                if file.origin.as_deref() == Some("video-input") {
                    lib.images.push(Entry {
                        id: file.id.clone(),
                        name: file.name.clone(),
                        source_ids: None,
                    });
                    let reviewed = plan
                        .shots
                        .iter()
                        .any(|s| timeline::reviewed(plan, &s.id) == Some(file.id.as_str()));
                    if !(reviewed
                        || local_recovery
                            && frame::imported(record, &self.scope.message_id, &file.id).is_ok())
                    {
                        continue;
                    }
                }
            }
            if file.mime_type.starts_with("image/") {
                lib.stills.insert(file.id.clone());
            }
            lib.sources.push(Entry {
                id: file.id.clone(),
                name: file.name.clone(),
                source_ids: None,
            });
        }
        for shot in &plan.shots {
            if let Some(source) =
                timeline::repair_source(plan, &shot.id).filter(|id| lib.stills.contains(*id))
            {
                lib.repair_sources
                    .insert(shot.id.clone(), source.to_owned());
            }
        }
        Ok(lib)
    }

    fn inspect(&self) -> Result<Library, String> {
        self.collect(&self.store.load_record(&self.scope.session_id)?)
    }

    // Render private, numbered snapshots, reusing a file selected more than
    // once. Original files and past exports are never opened for writing.
    fn prepare(&self, action: &Action) -> Result<Prepared, String> {
        let sid = &self.scope.session_id;
        self.store.with_attachment_lock(sid, || {
            let record = self.store.load_record(sid)?;
            let plan = self.plan(&record)?;
            let library = self.collect(&record)?;
            let sequence = timeline::for_render(plan, &library, action)?;
            let ids = sequence
                .iter()
                .map(|c| c.source_id.clone().ok_or(FAILED))
                .collect::<Result<Vec<_>, _>>()?;
            let folder = self.store.attachment_root(sid)?;
            let stage = tempfile::tempdir().map_err(|_| FAILED)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(stage.path(), fs::Permissions::from_mode(0o700))
                    .map_err(|_| FAILED)?;
            }
            let mut clips = Vec::new();
            for (index, (shot, source)) in sequence.iter().zip(&ids).enumerate() {
                let file = record
                    .attachments
                    .iter()
                    .find(|f| &f.id == source)
                    .ok_or(FAILED)?;
                let input = ids.iter().position(|id| id == source).ok_or(FAILED)?;
                if input == index {
                    let (reader, len) =
                        attachments::open_written(&folder.join(source), MAX_VIDEO_BYTES)?;
                    if len != file.size_bytes || len == 0 {
                        return Err(FAILED.into());
                    }
                    let mut dest = fs::File::create_new(stage.path().join(format!("input{input}")))
                        .map_err(|_| FAILED)?;
                    if std::io::copy(&mut reader.take(len + 1), &mut dest).map_err(|_| FAILED)?
                        != len
                    {
                        return Err(FAILED.into());
                    }
                }
                clips.push(engine::Clip {
                    input,
                    join: continuity::join(plan, &sequence, index, Some(action)),
                    source_size: None,
                    photo_move: shot.photo_move,
                    hold_frames: shot.hold_frames,
                    start_frame: shot.start_frame,
                    frames: shot.frames,
                    // Some providers return an audible AAC track even when
                    // generateAudio was explicitly false. Keep the original
                    // attachment intact and silence only that clip in the cut.
                    audio: file.mime_type == "video/mp4"
                        && !record
                            .messages
                            .iter()
                            .flat_map(|m| m.media.iter().chain(&m.generations))
                            .any(|m| {
                                m.kind == "video"
                                    && m.outputs.contains(source)
                                    && m.params["generateAudio"] == false
                            }),
                    demuxer: demuxer(file).ok_or(FAILED)?,
                });
            }
            let mut mix = plan
                .timeline
                .as_ref()
                .map(|t| t.mix.clone())
                .unwrap_or_default();
            if plan.timeline.is_none() || matches!(action, Action::FinishProduction { .. }) {
                if let Some(n) = plan
                    .production
                    .as_ref()
                    .and_then(|q| q.narration.as_ref())
                    .filter(|n| n.status == "completed")
                {
                    mix.include_narration(
                        n.output_id.as_deref().ok_or(FAILED)?,
                        n.script.offset_ms,
                    );
                }
            }
            if let Action::Remix { change, .. }
            | Action::ReplaceShot {
                change: Some(change),
                ..
            } = action
            {
                mix.apply(*change)?;
            }
            let audio = mix.prepare(stage.path(), &folder, &library, &sequence)?;
            let mut design = brand::Design::prepare(
                stage.path(),
                &folder,
                &record,
                &library,
                action,
                &sequence,
                &self.scope.message_id,
            )?;
            if let Some(layer) = &design.layer {
                layer.brand.check_copy(plan)?;
            }
            let layout = plan
                .timeline
                .as_ref()
                .map(|t| t.framing)
                .unwrap_or_default();
            design.framing = match action {
                Action::Reframe { framing, .. } => framing.manual(),
                Action::FinishProduction { .. } if clips.iter().any(|c| c.join.is_some()) => {
                    layout.for_mixed_cut()
                }
                _ => layout,
            };
            Ok(Prepared {
                stage,
                clips,
                audio,
                cut: Cut {
                    production: match action {
                        Action::FinishProduction { job_id, .. } => Some(job_id.clone()),
                        _ => None,
                    },
                    design,
                    mix,
                    sources: ids,
                    timeline: timeline(plan),
                    version: timeline::version(plan).map(str::to_owned),
                    revision: timeline::revision(plan).map(str::to_owned),
                    sequence,
                },
            })
        })
    }

    /// Commit an imported clip or successful cut as a fresh, private attachment.
    /// No assistant generation, tool call or usage line is synthesized here.
    fn publish(
        &self,
        path: &Path,
        cut: Option<Cut>,
        check: impl Fn() -> Result<(), String>,
    ) -> Result<Library, String> {
        self.publish_file(path, cut, None, check)
    }

    fn publish_file(
        &self,
        path: &Path,
        cut: Option<Cut>,
        mut preview: Option<blender::Preview>,
        check: impl Fn() -> Result<(), String>,
    ) -> Result<Library, String> {
        let sid = &self.scope.session_id;
        let mut model = None;
        let (reader, len, mime): (Box<dyn Read>, u64, String) = if cut.is_none()
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("obj"))
        {
            let (metadata, geometry) = blender::model::Model::import(path)?;
            model = Some(metadata);
            let len = geometry.len() as u64;
            (
                Box::new(std::io::Cursor::new(geometry)),
                len,
                blender::model::MIME.into(),
            )
        } else if cut.is_none() && brand::is_logo(path) {
            brand::import(path)?
        } else if cut.is_none()
            && !path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("mp4"))
        {
            let input = super::audio_input::Input::from_path(path)?;
            let len = input.bytes.len() as u64;
            (
                Box::new(std::io::Cursor::new(input.bytes)),
                len,
                input.info.mime_type,
            )
        } else {
            let (mut reader, len) = attachments::open_written(path, MAX_VIDEO_BYTES)?;
            let mut head = [0; 12];
            reader.read_exact(&mut head).map_err(|_| FAILED)?;
            if &head[4..8] != b"ftyp" {
                return Err(FAILED.into());
            }
            reader.rewind().map_err(|_| FAILED)?;
            if let Some(p) = preview.as_mut() {
                use sha2::{Digest, Sha256};
                let mut hash = Sha256::new();
                if std::io::copy(&mut reader.by_ref().take(len + 1), &mut hash)
                    .map_err(|_| FAILED)?
                    != len
                {
                    return Err(FAILED.into());
                }
                p.digest = Some(format!("{:x}", hash.finalize()));
                reader.rewind().map_err(|_| FAILED)?;
            }
            (Box::new(reader), len, "video/mp4".into())
        };
        self.store.with_attachment_lock(sid, || {
            check()?;
            let record = self.store.load_record(sid)?;
            let lib = self.collect(&record)?;
            let extras = if let Some(cut) = &cut {
                cut.design.extra_files(
                    path.parent().ok_or(FAILED)?,
                    &self.scope.message_id,
                    lib.outputs.len() + 1,
                )?
            } else {
                vec![]
            };
            let total = len + extras.iter().map(|(f, _)| f.size_bytes).sum::<u64>();
            attachments::tool_room(&record, 1 + extras.len(), total)?;
            let name = if let Some(preview) = &preview {
                preview.name.clone()
            } else if cut.is_some() {
                format!("cut-{}.mp4", lib.outputs.len() + 1)
            } else {
                let name = path.file_name().and_then(|n| n.to_str()).ok_or(FAILED)?;
                attachments::clean_name(&crate::redact::scrub(name))
            };
            let attachment = Attachment {
                id: preview
                    .as_ref()
                    .map(|p| p.id.clone())
                    .or_else(|| model.as_ref().map(|m| m.id.clone()))
                    .unwrap_or_else(id),
                name,
                size_bytes: len,
                mime_type: mime,
                status: "ready".into(),
                reason: None,
                preview_url: None,
                origin: Some(
                    if cut.is_some() {
                        "generated"
                    } else {
                        "video-input"
                    }
                    .into(),
                ),
                source_message_id: Some(self.scope.message_id.clone()),
                details: cut
                    .as_ref()
                    .map(|c| {
                        json!({"videoCut":{
                            "sourceIds":c.sources,
                            "clips":c.sequence,
                            "mix":c.mix,
                            "layer":c.design.layer,
                            "framing":c.design.framing,
                            "variants":c.design.exports,
                            "timeline":c.timeline,
                            "apex":self.apex
                        }})
                    })
                    .or_else(|| preview.as_ref().map(|p| json!({"videoPrevis":p})))
                    .or_else(|| model.as_ref().map(|m| json!({"videoModel":m}))),
            };
            let target = self.store.attachment_dir(sid)?.join(&attachment.id);
            if fs::symlink_metadata(&target).is_ok() {
                return Err(FAILED.into());
            }
            let mut txn = FileTxn::new();
            let result = (|| {
                txn.copy_with_mode(&target, &mut reader.take(len + 1), 0o600)
                    .map_err(|_| FAILED)?;
                if fs::metadata(&target).map_err(|_| FAILED)?.len() != len {
                    return Err(FAILED.into());
                }
                for (extra, source) in &extras {
                    let (file, len) = attachments::open_written(source, MAX_VIDEO_BYTES)?;
                    let path = self.store.attachment_dir(sid)?.join(&extra.id);
                    if fs::symlink_metadata(&path).is_ok() || len != extra.size_bytes {
                        return Err(FAILED.into());
                    }
                    txn.copy_with_mode(&path, &mut file.take(len + 1), 0o600)
                        .map_err(|_| FAILED)?;
                    if fs::metadata(path).map_err(|_| FAILED)?.len() != len {
                        return Err(FAILED.into());
                    }
                }
                self.store.mutate(sid, |current| {
                    let plan = self.plan(current)?;
                    if preview.as_ref().is_some_and(|p| {
                        !p.matches(plan) || p.revision.as_deref() != timeline::revision(plan)
                    }) {
                        return Err(timeline::STALE.into());
                    }
                    if let Some(cut) = &cut {
                        let current_files = self.collect(current)?;
                        if timeline::version(plan) != cut.version.as_deref()
                            || timeline::revision(plan) != cut.revision.as_deref()
                        {
                            return Err(timeline::STALE.into());
                        }
                        timeline::validate(plan, &current_files, &cut.sequence)?;
                        if cut.production.is_none() && timeline::filming(plan) {
                            return Err(timeline::STALE.into());
                        }
                        cut.mix.validate(&current_files, &cut.sequence)?;
                        if let Some(layer) = &cut.design.layer {
                            layer.brand.check_copy(plan)?;
                            let frames = cut.sequence.iter().map(|c| c.frames).sum();
                            layer.brand.validate(&current_files, frames)?;
                        }
                        if timeline(plan) != cut.timeline
                            || !cut
                                .sources
                                .iter()
                                .all(|id| current_files.sources.iter().any(|f| &f.id == id))
                        {
                            return Err(FAILED.into());
                        }
                    }
                    if current.session.active_run.is_some() {
                        return Err("assistant_session_busy".into());
                    }
                    attachments::tool_room(current, 1 + extras.len(), total)?;
                    check()?;
                    let message = current
                        .messages
                        .iter_mut()
                        .find(|m| m.id == self.scope.message_id)
                        .ok_or(FAILED)?;
                    if let Some(cut) = cut {
                        let project = message.video_project.as_mut().ok_or(FAILED)?;
                        // Publish the MP4, its timeline and its approval receipt
                        // atomically. An interrupted render leaves no stale cut.
                        if let Some(expected) = cut.production {
                            let q = project
                                .production
                                .as_mut()
                                .filter(|q| q.version == expected)
                                .ok_or(timeline::STALE)?;
                            let film = q
                                .filming
                                .as_mut()
                                .filter(|f| f.state == "assembling")
                                .ok_or(timeline::STALE)?;
                            film.state = "completed".into();
                            film.output_id = Some(attachment.id.clone());
                            q.version = id();
                        }
                        project.timeline = Some(Timeline {
                            mix: cut.mix,
                            layer: cut.design.layer,
                            framing: cut.design.framing,
                            version: id(),
                            clips: cut.sequence,
                            output_id: Some(attachment.id.clone()),
                        });
                    }
                    for (extra, _) in extras {
                        message.attachments.push(extra.clone());
                        current.attachments.push(extra);
                    }
                    message.attachments.push(attachment.clone());
                    current.attachments.push(attachment);
                    self.collect(current)
                })
            })();
            if result.is_err() {
                let _ = txn.rollback();
            }
            result
        })
    }
}

struct Prepared {
    stage: tempfile::TempDir,
    clips: Vec<engine::Clip>,
    audio: Vec<mix::Source>,
    cut: Cut,
}
struct Cut {
    production: Option<String>,
    revision: Option<String>,
    design: brand::Design,
    mix: mix::Mix,
    version: Option<String>,
    sequence: Vec<TimelineClip>,
    sources: Vec<String>,
    timeline: Vec<(String, u32)>,
}

fn timeline(plan: &VideoProject) -> Vec<(String, u32)> {
    plan.shots
        .iter()
        .map(|s| (s.id.clone(), s.duration))
        .collect()
}

pub(in crate::services::assistant) fn demuxer(file: &Attachment) -> Option<&'static str> {
    match file.mime_type.as_str() {
        "video/mp4" => Some("mov"),
        "image/png" => Some("png_pipe"),
        "image/jpeg" => Some("jpeg_pipe"),
        "image/webp" => Some("webp_pipe"),
        _ => None,
    }
}

impl AssistantHost {
    pub async fn video_cut(
        self: &Arc<Self>,
        request: Request,
        pick: impl FnOnce() -> Result<Option<PathBuf>, String> + Send + 'static,
    ) -> Result<Option<Library>, String> {
        let scope = request.scope;
        let generation = scope.expected_generation;
        self.admit(generation)?;
        validate_id(&scope.session_id)?;
        validate_id(&scope.message_id)?;
        let mut revoke = self.video_revocation.subscribe();
        let registered = if let Action::Render { job_id, .. }
        | Action::ReplacePhoto { job_id, .. }
        | Action::PhotoCut { job_id, .. }
        | Action::Deliver { job_id, .. }
        | Action::FinishProduction { job_id, .. }
        | Action::Previs { job_id, .. }
        | Action::Assemble { job_id, .. }
        | Action::ReplaceShot { job_id, .. }
        | Action::Reframe { job_id, .. }
        | Action::Package { job_id, .. }
        | Action::Remix { job_id, .. } = &request.action
        {
            validate_id(job_id)?;
            let mut slot = self.video_cut_job.lock().map_err(|_| STATE)?;
            if slot.is_some() {
                return Err("assistant_session_busy".into());
            }
            let (cancel, signal) = watch::channel(false);
            *slot = Some(Job {
                scope: scope.clone(),
                id: job_id.clone(),
                cancel,
            });
            Some((Lease(&self.video_cut_job), signal))
        } else {
            None
        };
        let identity = self.identity().await?;
        if identity.owner != scope.expected_owner {
            return Err(IDENTITY_CHANGED.into());
        }
        self.admit(generation)?;
        let project = Arc::new(Project {
            store: self.store(&identity.owner)?,
            apex: identity.apex.clone(),
            scope,
        });
        let host = self.clone();
        let library = match request.action {
            Action::Cancel { job_id } => {
                let slot = self.video_cut_job.lock().map_err(|_| STATE)?;
                let job = slot
                    .as_ref()
                    .filter(|j| j.scope == project.scope && j.id == job_id)
                    .ok_or(FAILED)?;
                job.cancel.send_replace(true);
                return Ok(None);
            }
            Action::Inspect => blocking(move || project.inspect()).await?,
            Action::Deliver { version, .. } => {
                let (_lease, mut signal) = registered.ok_or(STATE)?;
                let task = Box::pin(delivery::choose(
                    host,
                    project.clone(),
                    version,
                    pick,
                    signal.clone(),
                ));
                let exported = tokio::select! {
                    biased;
                    _=signal.changed()=>return Err(CANCELLED.into()),
                    _=revoke.changed()=>return Err(IDENTITY_CHANGED.into()),
                    result=tokio::time::timeout(std::time::Duration::from_secs(1800),task)=>result.map_err(|_|FAILED)??,
                };
                let Some(exported) = exported else {
                    return Ok(None);
                };
                let mut lib = blocking(move || project.inspect()).await?;
                lib.delivery = Some(exported);
                lib
            }
            Action::BlenderStatus => {
                let mut lib = blocking(move || project.inspect()).await?;
                lib.blender = Some(blender::status().await);
                lib
            }
            Action::Previs { shot_id, scene, .. } => {
                let (_lease, mut signal) = registered.ok_or(STATE)?;
                let scope = project.clone();
                let (stage, preview) = blocking(move || scope.preview(shot_id, scene)).await?;
                self.ensure_current(&identity, generation).await?;
                let timeout = if preview.scene.model.is_some() {
                    360
                } else {
                    180
                };
                tokio::select! {
                    biased;
                    _=signal.changed()=>return Err(CANCELLED.into()),
                    _=revoke.changed()=>return Err(IDENTITY_CHANGED.into()),
                    result=tokio::time::timeout(std::time::Duration::from_secs(timeout),blender::render(stage.path(),&preview))=>result.map_err(|_|blender::ERROR)?.map_err(|_|blender::ERROR)?,
                }
                self.ensure_current(&identity, generation).await?;
                blocking(move || {
                    project.publish_file(
                        &stage.path().join("previs.mp4"),
                        None,
                        Some(preview),
                        || {
                            host.admit(generation)?;
                            if *signal.borrow() {
                                return Err(CANCELLED.into());
                            }
                            Ok(())
                        },
                    )
                })
                .await?
            }
            action @ (Action::Import
            | Action::ImportAudio
            | Action::ImportImage
            | Action::ImportModel) => {
                let scope = project.clone();
                let Some(path) = blocking(move || {
                    scope.inspect()?;
                    pick()
                })
                .await?
                else {
                    return Ok(None);
                };
                self.ensure_current(&identity, generation).await?;
                if !path.extension().is_some_and(|s| match action {
                    Action::ImportAudio => {
                        s.eq_ignore_ascii_case("wav") || s.eq_ignore_ascii_case("mp3")
                    }
                    Action::ImportImage => brand::is_logo(&path),
                    Action::ImportModel => s.eq_ignore_ascii_case("obj"),
                    _ => s.eq_ignore_ascii_case("mp4"),
                }) {
                    return Err(FAILED.into());
                }
                blocking(move || project.publish(&path, None, || host.admit(generation))).await?
            }
            action @ (Action::Edit { .. } | Action::Restore { .. }) => {
                blocking(move || project.edit(action, || host.admit(generation))).await?
            }
            action @ (Action::Render { .. }
            | Action::ReplacePhoto { .. }
            | Action::PhotoCut { .. }
            | Action::FinishProduction { .. }
            | Action::Assemble { .. }
            | Action::ReplaceShot { .. }
            | Action::Remix { .. }
            | Action::Reframe { .. }
            | Action::Package { .. }) => {
                let (_lease, mut signal) = registered.ok_or(STATE)?;
                let scope = project.clone();

                let Prepared {
                    stage,
                    clips,
                    audio,
                    cut,
                } = blocking(move || scope.prepare(&action)).await?;
                self.ensure_current(&identity, generation).await?;
                tokio::select! {
                    biased;
                    _=signal.changed()=>return Err(CANCELLED.into()),
                    _=revoke.changed()=>return Err(IDENTITY_CHANGED.into()),
                    result=tokio::time::timeout(std::time::Duration::from_secs(1800),render::render(stage.path(),clips,&cut.mix,&audio,&cut.design))=>result.map_err(|_|FAILED)??,
                }
                self.ensure_current(&identity, generation).await?;
                blocking(move || {
                    project.publish(&stage.path().join("cut.mp4"), Some(cut), || {
                        host.admit(generation)?;
                        if *signal.borrow() {
                            return Err(CANCELLED.into());
                        }
                        Ok(())
                    })
                })
                .await?
            }
        };
        self.ensure_current(&identity, generation).await?;
        Ok(Some(library))
    }
}

#[cfg(test)]
mod tests;
