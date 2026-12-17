//! Only references used by the selected cut. No paths or attachment names
//! from IPC, no serialized project record, and no transient reference media.
use super::*;
use crate::services::assistant::video_budget::ReviewState;
use std::collections::HashMap;

pub(super) struct Source {
    pub name: String,
    pub file: Attachment,
    pub demuxer: &'static str,
    pub stem: Option<(String, u32, bool)>,
}
pub(super) struct Package {
    pub revision: Option<String>,
    pub folder: String,
    pub sources: Vec<Source>,
    pub manifest: serde_json::Value,
    pub frames: u64,
    pub captions: String,
}

fn source(file: &Attachment, base: &str) -> Result<Source, String> {
    validate_id(&file.id)?;
    let (demuxer, extension) = match file.mime_type.as_str() {
        "video/mp4" => ("mov", "mp4"),
        "image/png" => ("png_pipe", "png"),
        "image/jpeg" => ("jpeg_pipe", "jpg"),
        "image/webp" => ("webp_pipe", "webp"),
        "audio/wav" => ("wav", "wav"),
        "audio/mpeg" => ("mp3", "mp3"),
        "text/plain" => ("srt", "srt"),
        _ => return Err(FAILED.into()),
    };
    Ok(Source {
        name: format!("{base}.{extension}"),
        file: file.clone(),
        demuxer,
        stem: None,
    })
}
impl Project {
    pub(super) fn package(&self, version: &str) -> Result<Package, String> {
        let r = self.store.load_record(&self.scope.session_id)?;
        let plan = self.plan(&r)?;
        let lib = self.collect(&r)?;
        let t = plan
            .timeline
            .as_ref()
            .filter(|t| t.version == version)
            .ok_or(timeline::STALE)?;
        let output = t.output_id.as_ref().ok_or(FAILED)?;
        timeline::validate(plan, &lib, &t.clips)?;
        t.mix.validate(&lib, &t.clips)?;
        let frames = t.clips.iter().map(|c| c.frames).sum::<u64>();
        if let Some(layer) = &t.layer {
            layer.brand.check_copy(plan)?;
            layer.brand.validate(&lib, frames)?;
        }
        let file = |key: &str| {
            r.attachments
                .iter()
                .find(|a| a.id == key && a.status == "ready")
                .ok_or(FAILED)
        };
        let mut sources = Vec::new();
        let mut clips = Vec::new();
        let mut tracks = Vec::new();
        let mut seen = HashMap::new();
        let mut images: Vec<&str> = plan.input_ids.iter().map(String::as_str).collect();
        if !lib.outputs.iter().any(|o| o.id == *output)
            || !quality::matches_output(file(output)?, t)
        {
            return Err(FAILED.into());
        }
        for (i, c) in t.clips.iter().enumerate() {
            let key = c.source_id.as_deref().ok_or(FAILED)?;
            let original = file(key)?;
            let item = source(original, &format!("clip-{:02}", i + 1))?;
            let name = seen.entry(key).or_insert_with(|| {
                let name = item.name.clone();
                sources.push(item);
                name
            });
            clips.push(json!({"file":name,"startFrame":c.start_frame,"frames":c.frames}));
            if let Some(q) = &plan.production {
                if let Some(photo) = q.product.as_ref().and_then(|p| p.source(&c.shot_id)) {
                    images.push(photo);
                }
                if let Some(frame) = q
                    .review
                    .as_ref()
                    .filter(|review| review.state == ReviewState::Ready)
                    .and_then(|review| review.frames.iter().find(|f| f.shot_id == c.shot_id))
                {
                    images.push(&frame.attachment_id);
                    if let Some(k) = &frame.end_id {
                        images.push(k);
                    }
                }
            }
        }
        if let Some(logo) = t.layer.as_ref().and_then(|l| l.brand.logo.as_ref()) {
            let item = source(file(&logo.source_id)?, "logo")?;
            seen.insert(&logo.source_id, item.name.clone());
            sources.push(item);
        }
        let mut count = 0;
        for key in images {
            if seen.contains_key(key) {
                continue;
            }
            let f = file(key)?;
            if !f.mime_type.starts_with("image/") {
                continue;
            }
            let in_scope = lib.sources.iter().chain(&lib.images).any(|e| e.id == key);
            if !in_scope
                || f.origin.as_deref() == Some("generated")
                    && f.source_message_id.as_ref() != Some(&self.scope.message_id)
            {
                return Err(FAILED.into());
            }
            count += 1;
            let image = source(f, &format!("image-{count:02}"))?;
            seen.insert(key, image.name.clone());
            sources.push(image);
        }
        for (i, track) in t.mix.tracks.iter().enumerate() {
            let role = match track.bus {
                mix::Bus::Music => "music",
                mix::Bus::Effects => "effects",
                mix::Bus::Narration => "narration",
                _ => return Err(FAILED.into()),
            };
            let base = format!("{role}-{:02}", i + 1);
            let mut item = source(file(&track.source_id)?, &base)?;
            let aligned = format!("{base}-aligned.wav");
            tracks.push(json!({"role":role,"file":item.name,"offsetMs":track.offset_ms,"level":track.level,"aligned":aligned}));
            item.stem = Some((aligned, track.offset_ms, track.bus == mix::Bus::Music));
            sources.push(item);
        }
        let captions = review::expected(t);
        if !captions.is_empty() {
            sources.push(source(self.subtitle(&r, &lib, t)?, "captions")?);
        }
        let key = Sha256::digest(
            format!(
                "{}:{}:{}",
                self.scope.session_id, self.scope.message_id, output
            )
            .as_bytes(),
        );
        let digest = format!("{key:x}");
        let folder = format!("Ofox-{:.16}", digest);
        Ok(Package {
            revision: timeline::revision(plan).map(str::to_owned),
            folder,
            sources,
            manifest: json!({"version":1,"fps":24,"frames":frames,"clips":clips,"tracks":tracks,
            "embeddedAudio":"mixed","alignedTracks":"48 kHz stereo, before gain and fades"}),
            frames,
            captions,
        })
    }
}
