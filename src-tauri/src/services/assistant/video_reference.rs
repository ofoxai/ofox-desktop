//! One-turn, explicitly consented analysis. The original MP4 never enters
//! runtime parameters, generation inputs or the project. Only host timings
//! and scrubbed observations survive the request.
mod sampling;
use super::{
    catalog::{Kind, Model},
    host::blocking,
    media_tools::host::read_materials,
    store::SessionRecord,
    types::{Attachment, SendRequest},
    video_cut::render::{binaries, run},
    video_project::INVALID,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use sampling::{boundaries, levels, BYTES, FPS};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{fs, path::Path, time::Duration};
use tokio::sync::Semaphore;

pub(super) const REFUSED: &str = "assistant_video_reference_invalid";
pub(super) const ORIGIN: &str = "video-reference";
const FAILED: &str = "assistant_video_reference_failed";
const LIMIT: &str = "assistant_video_reference_limit";
const MAX_SECONDS: u32 = 60;
const MAX_ROWS: usize = 24;
const PANEL_ROWS: usize = 8;
static SLOT: Semaphore = Semaphore::const_new(1);

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Request {
    pub attachment_id: String,
    pub model_id: String,
}

pub(super) fn validate(request: &SendRequest, model: &Model) -> Result<(), String> {
    let Some(reference) = &request.video_reference else {
        return Ok(());
    };
    let intent = super::video_project::classify(&request.text);
    if intent.text_only()
        || intent == super::video_project::Intent::Direct
        || request.expected_owner.is_none()
        || request.expected_generation.is_none()
        || request.text.trim().is_empty()
        || request.skill.is_some()
        || request.edit_message_id.is_some()
        || request.retry_message_id.is_some()
        || request.regenerate_message_id.is_some()
        || request.presentation_style_id.is_some()
        || !request.file_references.is_empty()
        || reference.model_id != model.id
        || model.kind != Kind::Chat
        || !model.tools
        || !model.supports_images
    {
        return Err(REFUSED.into());
    }
    Ok(())
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Timing {
    start_ms: u32,
    end_ms: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rms_db: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    peak_ms: Option<u32>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Observation {
    composition: String,
    light: String,
    movement: String,
    edit: String,
    sound: String,
    rule: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Segment {
    timing: Timing,
    observation: Observation,
}

pub(super) struct Evidence {
    pub attachment_id: String,
    intervals: Vec<Timing>,
}

pub(super) fn study(
    args: &mut Value,
    reference: Option<&Evidence>,
) -> Result<Vec<Segment>, String> {
    let Some(reference) = reference else {
        return Ok(vec![]);
    };
    let raw = args
        .as_object_mut()
        .and_then(|a| a.remove("referenceStudy"))
        .ok_or(INVALID)?;
    let notes: Vec<Observation> = serde_json::from_value(raw).map_err(|_| INVALID)?;
    if notes.len() != reference.intervals.len()
        || notes.iter().any(|n| {
            [
                &n.composition,
                &n.light,
                &n.movement,
                &n.edit,
                &n.sound,
                &n.rule,
            ]
            .iter()
            .any(|v| v.trim().is_empty() || v.chars().count() > 240)
        })
    {
        return Err(INVALID.into());
    }
    Ok(reference
        .intervals
        .iter()
        .cloned()
        .zip(notes)
        .map(|(timing, observation)| Segment {
            timing,
            observation,
        })
        .collect())
}

pub(super) async fn analyze(
    consent: &Request,
    selected: &[Attachment],
    record: &SessionRecord,
    root: &Path,
) -> Result<(Evidence, Value), String> {
    if selected.len() > 8
        || !selected.iter().any(|file| {
            file.id == consent.attachment_id
                && file.mime_type == "video/mp4"
                && file.origin.is_none()
        })
        || record.messages.iter().any(|m| {
            m.attachments
                .iter()
                .any(|file| file.id == consent.attachment_id)
        })
        || selected.iter().any(|file| {
            file.id != consent.attachment_id
                && !matches!(
                    file.mime_type.as_str(),
                    "image/jpeg" | "image/png" | "image/webp"
                )
        })
    {
        return Err(REFUSED.into());
    }
    let _permit = SLOT.try_acquire().map_err(|_| "assistant_session_busy")?;
    let (ffmpeg, ffprobe) = binaries().map_err(|_| FAILED)?;
    let temp = blocking({
        let record = record.clone();
        let id = consent.attachment_id.clone();
        let root = root.to_path_buf();
        move || {
            let (files, _) =
                read_materials(&record, root, std::slice::from_ref(&id)).map_err(|_| FAILED)?;
            let (_, bytes) = files.get(&id).ok_or(FAILED)?;
            let dir = tempfile::tempdir().map_err(|_| FAILED)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700))
                    .map_err(|_| FAILED)?;
            }
            crate::config::atomic_write(&dir.path().join("input"), bytes).map_err(|_| FAILED)?;
            Ok(dir)
        }
    })
    .await?;
    let (intervals, panels) = tokio::time::timeout(
        Duration::from_secs(30),
        extract(temp.path(), &ffmpeg, &ffprobe),
    )
    .await
    .map_err(|_| FAILED)?
    .map_err(|error| if error == LIMIT { LIMIT } else { FAILED })?;
    let outbound = json!({"segments":intervals,"panels":panels});
    Ok((
        Evidence {
            attachment_id: consent.attachment_id.clone(),
            intervals,
        },
        outbound,
    ))
}

const INPUT: [&str; 8] = [
    "-v",
    "error",
    "-protocol_whitelist",
    "file",
    "-f",
    "mov",
    "-enable_drefs",
    "0",
];

fn command() -> Vec<String> {
    let mut args = INPUT.map(String::from).to_vec();
    args.extend(
        [
            "-nostdin", "-xerror", "-threads", "2", "-i", "input", "-map", "0:v:0", "-vf",
        ]
        .map(String::from),
    );
    args
}

async fn extract(
    dir: &Path,
    ffmpeg: &Path,
    probe: &Path,
) -> Result<(Vec<Timing>, Vec<String>), String> {
    let mut args = INPUT.map(String::from).to_vec();
    args.extend(
        [
            "-show_entries",
            "format=duration:stream=codec_type,width,height",
            "-of",
            "json",
            "input",
        ]
        .map(String::from),
    );
    let metadata: Value =
        serde_json::from_str(&run(probe, dir, &args).await?).map_err(|_| FAILED)?;
    let duration: f64 = metadata["format"]["duration"]
        .as_str()
        .and_then(|s| s.parse().ok())
        .ok_or(FAILED)?;
    let streams = metadata["streams"].as_array().ok_or(FAILED)?;
    let video = streams
        .iter()
        .find(|s| s["codec_type"] == "video")
        .ok_or(FAILED)?;
    let width = video["width"].as_u64().ok_or(FAILED)?;
    let height = video["height"].as_u64().ok_or(FAILED)?;
    if !(0.2..=MAX_SECONDS as f64).contains(&duration)
        || !(1..=4096).contains(&width)
        || !(1..=4096).contains(&height)
        || width * height > 4096 * 2160
    {
        return Err(LIMIT.into());
    }
    let audio = streams.iter().any(|s| s["codec_type"] == "audio");
    let mut args = command();
    args.extend([
        format!("fps={FPS}:start_time=0,scale=48:27:flags=area,format=rgb24"),
        "-frames:v".into(),
        (MAX_SECONDS * FPS + 1).to_string(),
        "-f".into(),
        "rawvideo".into(),
        "frames.rgb".into(),
    ]);
    if audio {
        args.extend(
            [
                "-map",
                "0:a:0",
                "-ac",
                "1",
                "-ar",
                "8000",
                "-af",
                "aresample=async=1:first_pts=0,apad",
                "-t",
            ]
            .map(String::from),
        );
        args.push(duration.to_string());
        args.extend(["-f", "s16le", "sound.pcm"].map(String::from));
    }
    run(ffmpeg, dir, &args).await?;
    let frames = fs::read(dir.join("frames.rgb")).map_err(|_| FAILED)?;
    let frame_count = (frames.len() / BYTES) as u32;
    if frames.len() % BYTES != 0
        || !(2..=MAX_SECONDS * FPS).contains(&frame_count)
        || (frame_count as f64 / FPS as f64 - duration).abs() > 0.15
    {
        return Err(FAILED.into());
    }
    let cuts = boundaries(&frames);
    if cuts.len() > MAX_ROWS + 1 {
        return Err(LIMIT.into());
    }
    let pcm = if audio {
        fs::read(dir.join("sound.pcm")).map_err(|_| FAILED)?
    } else {
        vec![]
    };
    let mut intervals = vec![];
    let mut samples = vec![];
    for span in cuts.windows(2) {
        let (start, end) = (span[0], span[1]);
        let margin = (end - start) / 6;
        samples.extend([start + margin, end - 1 - margin]);
        let start_ms = (start * 1000 + FPS / 2) / FPS;
        let end_ms = if end == frame_count {
            (duration * 1000.).round() as u32
        } else {
            (end * 1000 + FPS / 2) / FPS
        };
        if end_ms <= start_ms {
            return Err(FAILED.into());
        }
        let (rms_db, peak_ms) = if audio {
            let (db, peak) = levels(&pcm, start_ms, end_ms).ok_or(FAILED)?;
            (Some(db), peak)
        } else {
            (None, None)
        };
        intervals.push(Timing {
            start_ms,
            end_ms,
            rms_db,
            peak_ms,
        });
    }
    // Decoding once per panel lets the final tile fit its exact row count.
    // Filter syntax uses only bounded frame indices and fixed dimensions.
    let mut panels = vec![];
    for (index, frames) in samples.chunks(2 * PANEL_ROWS).enumerate() {
        let mut args = command();
        let select = frames
            .iter()
            .map(|n| format!("eq(n,{n})"))
            .collect::<Vec<_>>()
            .join("+");
        args.push(format!("fps={FPS}:start_time=0,select='{select}',scale=320:180:force_original_aspect_ratio=decrease,pad=320:180:(ow-iw)/2:(oh-ih)/2,setsar=1,tile=2x{}",frames.len()/2));
        args.extend(["-q:v", "4", "-frames:v", "1", "-update", "1"].map(String::from));
        let name = format!("panel{index}.jpg");
        args.push(name.clone());
        run(ffmpeg, dir, &args).await?;
        let jpg = fs::read(dir.join(name)).map_err(|_| FAILED)?;
        if !jpg.starts_with(&[255, 216, 255]) || jpg.len() > 1_000_000 {
            return Err(FAILED.into());
        }
        panels.push(STANDARD.encode(jpg));
    }
    Ok((intervals, panels))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_reference_model_can_neither_forge_times_nor_drop_rows() {
        let evidence = Evidence {
            attachment_id: "sample".into(),
            intervals: vec![Timing {
                start_ms: 0,
                end_ms: 1416,
                rms_db: None,
                peak_ms: None,
            }],
        };
        let row = json!({"composition":"Close","light":"Low","movement":"Static","edit":"Cut","sound":"No audio","rule":"Tight framing"});
        let mut forged = row.clone();
        forged["startMs"] = json!(0);
        let mut empty = row.clone();
        empty["sound"] = json!(" ");
        for value in [
            json!([]),
            json!([row, row]),
            json!([forged]),
            json!([empty]),
        ] {
            assert!(study(&mut json!({"referenceStudy":value}), Some(&evidence)).is_err());
        }
        let mut args = json!({"referenceStudy":[row]});
        let valid = study(&mut args, Some(&evidence)).unwrap();
        assert_eq!(valid[0].timing.end_ms, 1416);
        assert!(args.get("referenceStudy").is_none());
    }

    #[tokio::test]
    #[ignore = "requires local FFmpeg with lavfi, libx264 and AAC and FFprobe"]
    async fn video_reference_short_shot_and_accent_survive_local_decode() {
        let (ffmpeg, probe) = binaries().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let args = [
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "color=red:s=480x270:d=1.333:r=24",
            "-f",
            "lavfi",
            "-i",
            "color=green:s=480x270:d=0.5:r=24",
            "-f",
            "lavfi",
            "-i",
            "color=blue:s=480x270:d=1.25:r=24",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=500:duration=0.15",
            "-filter_complex",
            "[0:v][1:v][2:v]concat=n=3:v=1:a=0[v];[3:a]adelay=1500:all=1,apad[a]",
            "-map",
            "[v]",
            "-map",
            "[a]",
            "-c:v",
            "libx264",
            "-crf",
            "23",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-shortest",
            "-f",
            "mp4",
            "input",
        ]
        .map(String::from);
        run(&ffmpeg, dir.path(), &args).await.unwrap();
        let (timings, panels) = extract(dir.path(), &ffmpeg, &probe).await.unwrap();
        assert_eq!(timings.len(), 3);
        assert_eq!((timings[1].start_ms, timings[1].end_ms), (1333, 1833));
        assert!(matches!(timings[1].peak_ms, Some(1450..=1650)));
        assert_eq!(timings[0].peak_ms, None);
        assert_eq!(timings[2].peak_ms, None);
        assert_eq!(panels.len(), 1);
        // Every whole-second sample fell outside the green shot.
        let rgb = fs::read(dir.path().join("frames.rgb")).unwrap();
        assert!(rgb
            .chunks_exact(BYTES)
            .step_by(FPS as usize)
            .all(|p| p[1] < 64));
    }
}
