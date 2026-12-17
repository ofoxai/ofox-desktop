//! Resolve only the shot's own generation and the exact images in its
//! approved budget. All FFmpeg arguments refer to fixed temporary names.
use super::*;
use crate::services::assistant::{media_host, video_budget::ReviewState};

fn workspace() -> Result<tempfile::TempDir, String> {
    let dir = tempfile::tempdir().map_err(|_| FAILED)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).map_err(|_| FAILED)?;
    }
    Ok(dir)
}

pub(super) struct Sample {
    dir: tempfile::TempDir,
    pub(super) frames: usize,
    pub(super) camera: String,
    pub(super) reference: Vec<Reference>,
}
pub(super) struct Output {
    pub(super) timeline: Timeline,
    pub(super) sample: Option<Sample>,
    pub(super) budget_version: Option<String>,
    pub(super) cues: Vec<Cue>,
}
pub(super) struct Cue {
    pub(super) hold: usize,
    pub(super) photo: Option<Reference>,
}

fn cue(plan: &VideoProject, clip: &TimelineClip) -> Cue {
    let hold = if clip.hold_frames > 0 {
        clip.hold_frames as usize
    } else {
        // Old timelines had no hold field. Only apply the original shot
        // instruction when its ending survived the trim.
        plan.shots
            .iter()
            .find(|s| {
                s.id == clip.shot_id && clip.start_frame + clip.frames == u64::from(s.duration) * 24
            })
            .and_then(closing_hold_frames)
            .unwrap_or_default()
    };
    let photo = clip
        .source_id
        .as_ref()
        .filter(|id| {
            clip.photo_move.is_some()
                && plan.input_ids.contains(id)
                && plan.production.as_ref().is_some_and(|budget| {
                    budget.input_ids == plan.input_ids
                        && budget.product.as_ref().is_some_and(|p| p.contains(id))
                })
        })
        .map(|id| Reference {
            id: id.clone(),
            kind: "product",
            format: "",
            // The original is the source of the local motion, not a
            // generated first frame with a measured luma difference.
            difference: None,
        })
        .or_else(|| {
            clip.photo_move?;
            let id = clip.source_id.as_deref()?;
            (timeline::reviewed(plan, &clip.shot_id) == Some(id)).then(|| Reference {
                id: id.to_owned(),
                kind: "opening",
                format: "",
                difference: None,
            })
        });
    Cue {
        hold: hold.min(clip.frames as usize),
        photo,
    }
}
impl Sample {
    pub(super) fn work_dir(&self) -> &Path {
        self.dir.path()
    }
    pub(super) async fn decode(
        &self,
        name: &str,
        format: &str,
        frames: usize,
    ) -> Result<Vec<u8>, String> {
        let (ffmpeg, _) = render::binaries()?;
        let filter = if format == "mov" {
            "fps=24,scale=96:96:flags=area,format=gray"
        } else {
            "scale=96:96:flags=area,format=gray"
        };
        let output = format!("{name}.gray");
        let mut args = [
            "-v",
            "error",
            "-xerror",
            "-nostdin",
            "-protocol_whitelist",
            "file",
            "-threads",
            "2",
            "-f",
            format,
        ]
        .map(String::from)
        .to_vec();
        if format == "mov" {
            args.extend(["-enable_drefs", "0", "-use_absolute_path", "0"].map(String::from));
        }
        args.extend(
            [
                "-i",
                name,
                "-an",
                "-sn",
                "-dn",
                "-vf",
                filter,
                "-frames:v",
                &frames.to_string(),
                "-f",
                "rawvideo",
                &output,
            ]
            .map(String::from),
        );
        render::run(&ffmpeg, self.work_dir(), &args).await?;
        let file = self.dir.path().join(output);
        let bytes = blocking(move || fs::read(file).map_err(|_| FAILED.into())).await?;
        if bytes.is_empty() || bytes.len() % PIXELS != 0 || bytes.len() / PIXELS > frames {
            return Err(FAILED.into());
        }
        Ok(bytes)
    }
}
impl Project {
    pub(super) fn sample(&self, shot_id: &str, source_id: &str) -> Result<Sample, String> {
        let sid = &self.scope.session_id;
        self.store.with_attachment_lock(sid, || {
            let record = self.store.load_record(sid)?;
            let plan = self.plan(&record)?;
            let shot = plan
                .shots
                .iter()
                .find(|s| s.id == shot_id && (1..=60).contains(&s.duration))
                .ok_or(FAILED)?;
            let q = plan
                .production
                .as_ref()
                .filter(|q| q.input_ids == plan.input_ids)
                .ok_or(FAILED)?;
            let frame = q
                .review
                .as_ref()
                .filter(|r| r.state == ReviewState::Ready)
                .and_then(|r| r.frames.iter().find(|f| f.shot_id == shot.id))
                .ok_or(FAILED)?;
            let message = record
                .messages
                .iter()
                .find(|m| m.id == self.scope.message_id)
                .ok_or(FAILED)?;
            let call = q
                .filming
                .as_ref()
                .and_then(|f| {
                    f.jobs.iter().find(|j| {
                        j.shot_id == shot.id
                            && j.output_id.as_deref() == Some(source_id)
                            && j.status == "completed"
                    })
                })
                .map(|j| &j.call_id)
                .or_else(|| {
                    q.retakes
                        .iter()
                        .rev()
                        .find(|r| {
                            r.offer.shot_id == shot.id && (r.output_id.as_deref() == Some(source_id)
                                // A new candidate may already have a settled journal
                                // entry while the comparison is still in progress.
                                || (r.offer.repair.is_some() && r.output_id.is_none()
                                    && message.media_for(Some(&r.call_id)).is_some_and(|m| m.outputs.as_slice()==[source_id])
                                    && matches!(r.status.as_str(),"queued"|"queryPaused"|"downloadFailed")))
                        })
                        .map(|r| &r.call_id)
                })
                .ok_or(FAILED)?;
            let media = message.media_for(Some(call)).ok_or(FAILED)?;
            if media.kind != "video"
                || media.status != "completed"
                || media.apex.as_ref() != Some(&self.apex)
                || media.outputs.as_slice() != [source_id]
                || media.tool_call_id.as_ref() != Some(call)
            {
                return Err(FAILED.into());
            }
            let dir = workspace()?;
            let mut item = Sample {
                dir,
                frames: shot.duration as usize * 24,
                camera: shot.camera.clone(),
                reference: vec![],
            };
            self.copy_video(&record, source_id, &item.dir)?;
            let root = self.store.attachment_root(sid)?;
            let mut add = |id: &str, kind: &'static str| -> Result<(), String> {
                validate_id(id)?;
                let f = record
                    .attachments
                    .iter()
                    .find(|f| f.id == id && f.status == "ready")
                    .ok_or(FAILED)?;
                let allowed = if kind == "product" {
                    plan.input_ids.iter().any(|i| i == id)
                        && q.product.as_ref().is_some_and(|p| p.contains(id))
                        && f.selectable()
                        && f.origin.as_deref() != Some("video-input")
                } else {
                    match f.origin.as_deref() {
                        None => plan.input_ids.iter().any(|i| i == id) && f.selectable(),
                        Some("generated" | "video-input") => {
                            f.source_message_id.as_ref() == Some(&self.scope.message_id)
                                && f.details
                                    .as_ref()
                                    .is_none_or(|d| d.get("videoLayer").is_none())
                                && message.attachments.iter().any(|a| a.id == id)
                        }
                        _ => false,
                    }
                };
                if !allowed {
                    return Err(FAILED.into());
                }
                let image = media_host::read_frame(root.clone(), f)?;
                if image.mime != f.mime_type || image.bytes.len() as u64 != f.size_bytes {
                    return Err(FAILED.into());
                }
                fs::write(item.dir.path().join(kind), image.bytes).map_err(|_| FAILED)?;
                item.reference.push(Reference {
                    id: id.into(),
                    kind,
                    format: demuxer(f).ok_or(FAILED)?,
                    difference: None,
                });
                Ok(())
            };
            add(&frame.attachment_id, "opening")?;
            if let Some(id) = &frame.end_id {
                add(id, "ending")?;
            }
            if let Some(photo) = q.product.as_ref().and_then(|p| p.source(&shot.id)) {
                add(photo, "product")?;
            }
            Ok(item)
        })
    }
    fn copy_video(
        &self,
        record: &SessionRecord,
        source_id: &str,
        dir: &tempfile::TempDir,
    ) -> Result<(), String> {
        validate_id(source_id)?;
        let file = record
            .attachments
            .iter()
            .find(|f| {
                f.id == source_id
                    && f.status == "ready"
                    && f.mime_type == "video/mp4"
                    && f.origin.as_deref() == Some("generated")
                    && f.source_message_id.as_ref() == Some(&self.scope.message_id)
            })
            .ok_or(FAILED)?;
        let path = self
            .store
            .attachment_root(&self.scope.session_id)?
            .join(source_id);
        let (source, len) = attachments::open_written(&path, MAX_VIDEO_BYTES)?;
        let mut output = fs::File::create_new(dir.path().join("video")).map_err(|_| FAILED)?;
        if len != file.size_bytes
            || len == 0
            || std::io::copy(&mut source.take(len + 1), &mut output).map_err(|_| FAILED)? != len
        {
            return Err(FAILED.into());
        }
        Ok(())
    }
    pub(super) fn output_sample(&self, version: &str) -> Result<Output, String> {
        let sid = &self.scope.session_id;
        self.store.with_attachment_lock(sid, || {
            let record = self.store.load_record(sid)?;
            let plan = self.plan(&record)?;
            let budget_version = plan.production.as_ref().map(|q| q.version.clone());
            let t = plan
                .timeline
                .as_ref()
                .filter(|t| t.version == version)
                .ok_or(timeline::STALE)?;
            let lib = self.collect(&record)?;
            timeline::validate(plan, &lib, &t.clips)?;
            let frames = t
                .clips
                .iter()
                .try_fold(0u64, |total, c| total.checked_add(c.frames))
                .filter(|n| *n <= 24 * 300)
                .ok_or(FAILED)?;
            let sample = if let Some(id) = &t.output_id {
                if !lib.outputs.iter().any(|f| f.id == *id)
                    || !record
                        .attachments
                        .iter()
                        .any(|f| f.id == *id && matches_output(f, t))
                {
                    return Err(FAILED.into());
                }
                let dir = workspace()?;
                self.copy_video(&record, id, &dir)?;
                Some(Sample {
                    dir,
                    frames: frames as usize,
                    camera: String::new(),
                    reference: vec![],
                })
            } else {
                None
            };
            Ok(Output {
                timeline: t.clone(),
                sample,
                budget_version,
                cues: t.clips.iter().map(|clip| cue(plan, clip)).collect(),
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_quality_prefers_the_rendered_hold_and_only_exposes_bound_photos() {
        let mut plan: VideoProject = serde_json::from_value(json!({
            "title":"Bottle",
            "shots":[{"id":"end","duration":5,"camera":"最后两秒定格","composition":"Front"}],
            "inputIds":["blue"],
            "production":{
                "version":"q","quotedAt":1,"inputIds":["blue"],"rows":[],
                "videoUsd":"0","firstUsd":"0","reserveUsd":"0","limitUsd":"0",
                "customLimit":false,"belowEstimate":false,"complete":false,
                "product":{"facts":{},"views":[],"photos":["blue"],"allowAngle":[],"required":true,"verified":true}
            }
        })).unwrap();
        let mut clip: TimelineClip = serde_json::from_value(json!({
            "shotId":"end","sourceId":"blue","startFrame":0,"frames":120,"holdFrames":24,
            "photoMove":{"startZoom":135,"endZoom":100,"x":50,"y":50}
        }))
        .unwrap();
        plan.production.as_mut().unwrap().review = Some(
            serde_json::from_value(json!({
                "state":"ready","spentUsd":"0","frames":[{"shotId":"end","attachmentId":"approved"}]
            }))
            .unwrap(),
        );
        clip.source_id = Some("approved".into());
        let reviewed = cue(&plan, &clip).photo.unwrap();
        assert_eq!(reviewed.id, "approved");
        assert_eq!(reviewed.kind, "opening");
        clip.source_id = Some("unbound".into());
        assert!(cue(&plan, &clip).photo.is_none());
        clip.source_id = Some("blue".into());
        let cue1 = cue(&plan, &clip);
        assert_eq!(cue1.hold, 24);
        let reference = cue1.photo.unwrap();
        assert_eq!(reference.id, "blue");
        assert_eq!(reference.difference, None);
        plan.production.as_mut().unwrap().input_ids.clear();
        assert!(cue(&plan, &clip).photo.is_none());
        plan.production = None;
        assert!(cue(&plan, &clip).photo.is_none());
        clip.hold_frames = 0;
        clip.photo_move = None;
        assert_eq!(cue(&plan, &clip).hold, 48);
        clip.frames = 72;
        assert_eq!(cue(&plan, &clip).hold, 0);
    }
}
