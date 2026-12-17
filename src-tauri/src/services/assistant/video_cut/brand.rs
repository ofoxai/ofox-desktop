//! Text is rasterized by the local WebView so the same shaping, fallback
//! fonts and glyphs survive re-export. FFmpeg never parses user copy.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
const LIMIT: u64 = 2 * 1024 * 1024;
const INVALID: &str = "assistant_video_brand_invalid";

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Cue {
    pub(super) start_frame: u64,
    pub(super) end_frame: u64,
    pub(super) text: String,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Corner {
    TopLeft,
    TopRight,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Logo {
    pub(super) source_id: String,
    start_frame: u64,
    end_frame: u64,
    corner: Corner,
}
#[derive(Clone, Default, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Brand {
    pub(super) logo: Option<Logo>,
    title: Option<Cue>,
    pub(super) captions: Vec<Cue>,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Layer {
    pub brand: Brand,
    atlas_id: Option<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Exports {
    pub clean_id: String,
    pub srt_id: String,
}

fn atlas(bytes: &[u8], rows: usize) -> Result<(), String> {
    let expected = rows as u32 * 80;
    if bytes.len() < 33
        || bytes.len() > LIMIT as usize
        || &bytes[..16] != b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"
        || bytes[16..20] != 576_u32.to_be_bytes()
        || bytes[20..24] != expected.to_be_bytes()
        || bytes[24..29] != [8, 6, 0, 0, 0]
    {
        return Err(INVALID.into());
    }
    Ok(())
}
fn original(file: &Attachment) -> Result<&'static str, String> {
    if !matches!(file.origin.as_deref(), None | Some("video-input")) {
        return Err(INVALID.into());
    }
    demuxer(file).filter(|d| *d != "mov").ok_or(INVALID.into())
}
pub(super) fn import(path: &Path) -> Result<(Box<dyn Read>, u64, String), String> {
    let (mut reader, len) = attachments::open_written(path, attachments::MAX_FILE_BYTES)?;
    let mut head = [0; 12];
    reader.read_exact(&mut head).map_err(|_| INVALID)?;
    let mime = match super::super::media::image_type(&head) {
        Some("png") => "image/png",
        Some("jpg") => "image/jpeg",
        Some("webp") => "image/webp",
        _ => return Err(INVALID.into()),
    };
    reader.rewind().map_err(|_| FAILED)?;
    Ok((Box::new(reader), len, mime.into()))
}
pub(super) fn is_logo(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| {
            ["png", "jpg", "jpeg", "webp"]
                .iter()
                .any(|x| ext.eq_ignore_ascii_case(x))
        })
}

impl Brand {
    pub(super) fn check_copy(&self, plan: &VideoProject) -> Result<(), String> {
        use crate::services::assistant::video_revision::withdrawal::contains;
        if self
            .title
            .iter()
            .chain(&self.captions)
            .any(|cue| contains(&cue.text, &plan.withdrawn))
        {
            return Err(INVALID.into());
        }
        Ok(())
    }

    fn rows(&self) -> usize {
        self.captions.len() + usize::from(self.title.is_some())
    }
    pub(super) fn validate(&self, library: &Library, frames: u64) -> Result<(), String> {
        let valid = |start: u64, end: u64| start < end && end <= frames;
        if self.logo.as_ref().is_some_and(|logo| {
            !valid(logo.start_frame, logo.end_frame)
                || !library.logos.iter().any(|f| f.id == logo.source_id)
        }) || self.captions.len() > 24
            || self
                .captions
                .windows(2)
                .any(|c| c[1].start_frame < c[0].end_frame)
            || self.title.iter().chain(&self.captions).any(|cue| {
                !valid(cue.start_frame, cue.end_frame)
                    || cue.text.trim().is_empty()
                    || cue.text.chars().count() > 64
                    || cue
                        .text
                        .contains(['<', '>', '{', '}', '\u{2028}', '\u{2029}'])
                    || cue.text.chars().any(char::is_control)
            })
        {
            return Err(INVALID.into());
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Design {
    pub framing: Framing,
    pub layer: Option<Layer>,
    pub exports: Option<Exports>,
    logo: Option<&'static str>,
    new_atlas: bool,
}

impl Design {
    pub(super) fn prepare(
        stage: &Path,
        folder: &Path,
        record: &SessionRecord,
        lib: &Library,
        action: &Action,
        clips: &[TimelineClip],
        message: &str,
    ) -> Result<Self, String> {
        let frames = clips.iter().map(|c| c.frames).sum();
        let (brand, previous, data) = match action {
            Action::Package { brand, atlas, .. } => (brand.clone(), None, atlas.as_ref()),
            _ => match lib.timeline.as_ref().and_then(|t| t.layer.as_ref()) {
                Some(layer) => (layer.brand.clone(), layer.atlas_id.as_ref(), None),
                None => return Ok(Self::default()),
            },
        };
        brand.validate(lib, frames)?;
        let logo = if let Some(logo) = &brand.logo {
            let file = record
                .attachments
                .iter()
                .find(|f| f.id == logo.source_id)
                .ok_or(INVALID)?;
            let demuxer = original(file)?;
            let (reader, len) =
                attachments::open_written(&folder.join(&file.id), attachments::MAX_FILE_BYTES)?;
            let mut dest = fs::File::create_new(stage.join("logo")).map_err(|_| FAILED)?;
            if len == 0
                || len != file.size_bytes
                || std::io::copy(&mut reader.take(len + 1), &mut dest).map_err(|_| FAILED)? != len
            {
                return Err(FAILED.into());
            }
            Some(demuxer)
        } else {
            None
        };
        let rows = brand.rows();
        if rows == 0 && (data.is_some() || previous.is_some()) {
            return Err(INVALID.into());
        }
        if rows == 0 && logo.is_none() {
            return Ok(Self::default());
        }
        let atlas_id = if rows > 0 {
            let (key, bytes) = if let Some(value) = data {
                if value.len() > LIMIT as usize * 2 {
                    return Err(INVALID.into());
                }
                (id(), STANDARD.decode(value).map_err(|_| INVALID)?)
            } else {
                let key = previous.ok_or(INVALID)?;
                validate_id(key)?;
                let file = record
                    .attachments
                    .iter()
                    .find(|f| {
                        &f.id == key
                            && f.origin.as_deref() == Some("video-input")
                            && f.source_message_id.as_deref() == Some(message)
                            && f.mime_type == "image/png"
                            && f.details
                                .as_ref()
                                .is_some_and(|d| d["videoLayer"] == "labels")
                    })
                    .ok_or(INVALID)?;
                let (reader, len) = attachments::open_written(&folder.join(key), LIMIT)?;
                let mut bytes = vec![];
                reader
                    .take(len + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|_| FAILED)?;
                if len != file.size_bytes || bytes.len() as u64 != len {
                    return Err(FAILED.into());
                }
                (key.clone(), bytes)
            };
            atlas(&bytes, rows)?;
            fs::write(stage.join("labels"), bytes).map_err(|_| FAILED)?;
            Some(key)
        } else {
            None
        };
        let exports = if !brand.captions.is_empty() {
            let srt = super::subtitles::srt(
                brand
                    .captions
                    .iter()
                    .map(|c| (c.start_frame, c.end_frame, c.text.as_str())),
            );
            fs::write(stage.join("subtitles.srt"), srt).map_err(|_| FAILED)?;
            Some(Exports {
                clean_id: id(),
                srt_id: id(),
            })
        } else {
            None
        };
        Ok(Self {
            framing: Framing::default(),
            layer: Some(Layer { brand, atlas_id }),
            exports,
            logo,
            new_atlas: data.is_some(),
        })
    }

    pub(super) fn composition(&self, index: usize) -> String {
        let brand = self.layer.as_ref().map(|l| &l.brand);
        self.framing.filter(
            index,
            self.logo.is_some(),
            brand.is_some_and(|b| b.title.is_some()),
            brand.is_some_and(|b| !b.captions.is_empty()),
        )
    }
    pub(super) fn append(&self, mut input: usize, args: &mut Vec<String>, graph: &mut Vec<String>) {
        let Some(layer) = &self.layer else {
            graph.push("[base]null[outv]".into());
            return;
        };
        let brand = &layer.brand;
        let bounds = self.framing.bounds();
        let add = |args: &mut Vec<String>, demuxer: &str, file: &str| {
            args.extend(
                [
                    "-protocol_whitelist",
                    "file",
                    "-threads",
                    "1",
                    "-f",
                    demuxer,
                    "-i",
                    file,
                ]
                .map(String::from),
            )
        };
        let mut base = "base".to_owned();
        if let (Some(demuxer), Some(logo)) = (self.logo, &brand.logo) {
            add(args, demuxer, "logo");
            let x = match logo.corner {
                Corner::TopLeft => bounds.inset_x().to_string(),
                Corner::TopRight => format!("W-w-{}", bounds.inset_x()),
            };
            graph.push(format!("[{input}:v:0]trim=end_frame=1,format=rgba,scale=144:96:force_original_aspect_ratio=decrease,setsar=1[logo]"));
            graph.push(overlay(
                &base,
                "logo",
                &x,
                bounds.inset_y(),
                logo.start_frame,
                logo.end_frame,
                "marked",
            ));
            base = "marked".into();
            input += 1;
        }
        let rows = brand.rows();
        if rows != 0 {
            add(args, "png_pipe", "labels");
            let labels = (0..rows).map(|i| format!("[row{i}]")).collect::<String>();
            graph.push(format!(
                "[{input}:v:0]trim=end_frame=1,format=rgba,split={rows}{labels}"
            ));
            for (i, cue) in brand.title.iter().chain(&brand.captions).enumerate() {
                let copy = i == 0 && brand.title.is_some();
                if !copy && i == usize::from(brand.title.is_some()) {
                    graph.push(format!("[{base}]split=2[cleanv][subtitles]"));
                    graph.push("[outa]asplit=2[cleana][captiona]".into());
                    base = "subtitles".into();
                }
                let text = format!("text{i}");
                let next = format!("show{i}");
                graph.push(format!("[row{i}]crop=576:80:0:{}[{text}]", i * 80));
                graph.push(overlay(
                    &base,
                    &text,
                    &bounds.text_x().to_string(),
                    if copy {
                        bounds.title_y
                    } else {
                        bounds.caption_y
                    },
                    cue.start_frame,
                    cue.end_frame,
                    &next,
                ));
                base = next;
            }
        }
        graph.push(format!("[{base}]format=yuv420p[outv]"));
    }

    pub(super) fn extra_files(
        &self,
        dir: &Path,
        message: &str,
        index: usize,
    ) -> Result<Vec<(Attachment, PathBuf)>, String> {
        let mut items = vec![];
        let mut add =
            |key: &str, name: &str, path: &str, mime: &str, kind: &str| -> Result<(), String> {
                let path = dir.join(path);
                let (_, len) = attachments::open_written(&path, MAX_VIDEO_BYTES)?;
                if len == 0 {
                    return Err(FAILED.into());
                }
                items.push((
                    Attachment {
                        id: key.to_owned(),
                        name: format!("cut-{index}-{name}"),
                        size_bytes: len,
                        mime_type: mime.into(),
                        origin: Some(
                            if kind == "labels" {
                                "video-input"
                            } else {
                                "generated"
                            }
                            .into(),
                        ),
                        source_message_id: Some(message.into()),
                        status: "ready".into(),
                        reason: None,
                        preview_url: None,
                        details: Some(json!({"videoLayer":kind})),
                    },
                    path,
                ));
                Ok(())
            };
        if self.new_atlas {
            add(
                self.layer
                    .as_ref()
                    .and_then(|l| l.atlas_id.as_deref())
                    .ok_or(FAILED)?,
                "labels.png",
                "labels",
                "image/png",
                "labels",
            )?;
        }
        if let Some(extra) = &self.exports {
            add(
                &extra.clean_id,
                "clean.mp4",
                "clean.mp4",
                "video/mp4",
                "clean",
            )?;
            add(
                &extra.srt_id,
                "subtitles.srt",
                "subtitles.srt",
                "text/plain",
                "srt",
            )?;
        }
        Ok(items)
    }
}

fn overlay(base: &str, input: &str, x: &str, y: u32, start: u64, end: u64, out: &str) -> String {
    format!(
        "[{base}][{input}]overlay=x={x}:y={y}:enable='between(n,{start},{})'[{out}]",
        end - 1
    )
}
