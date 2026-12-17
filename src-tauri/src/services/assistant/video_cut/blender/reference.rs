//! Seedance checks reference pixels independently of the output resolution.
//! The original Blender render and its approval digest remain immutable.
use super::{render, workspace, ERROR};
use crate::{config::atomic_write, services::assistant::attachments};
use std::{io::Read, path::Path, time::Duration};

const MIN_PIXELS: u64 = 409_600;

// Only the Blender motion presets are eligible for this adjustment.
// Keep the original ratio exactly and never crop the approved framing.
fn reference_size(w: u32, h: u32) -> Result<(u32, u32), String> {
    if u64::from(w) * u64::from(h) >= MIN_PIXELS {
        return Ok((w, h));
    }
    match (u64::from(w), u64::from(h)) {
        (0, _) | (_, 0) => Err(ERROR.into()),
        (w, h) if w * 4 == h * 3 => Ok((576, 768)),
        (w, h) if w * 16 == h * 9 => Ok((486, 864)),
        _ => Err(ERROR.into()),
    }
}

pub(in crate::services::assistant) async fn motion_reference(
    model: &str,
    bytes: Vec<u8>,
    seconds: u64,
    limit: u64,
) -> Result<Vec<u8>, String> {
    if !model.starts_with("bytedance/seedance-2.") {
        return Ok(bytes);
    }
    tokio::time::timeout(Duration::from_secs(60), prepare(bytes, seconds, limit))
        .await
        .map_err(|_| ERROR)?
}

async fn dimensions(
    probe: &Path,
    dir: &Path,
    file: &str,
    seconds: u64,
) -> Result<(u32, u32), String> {
    let args = [
        "-v",
        "error",
        "-protocol_whitelist",
        "file",
        "-f",
        "mov",
        "-enable_drefs",
        "0",
        "-select_streams",
        "v:0",
        "-show_entries",
        "stream=width,height,nb_frames,avg_frame_rate,duration",
        "-of",
        "json",
        file,
    ]
    .map(String::from);
    let output = render::run(probe, dir, &args).await?;
    #[derive(serde::Deserialize)]
    struct Stream {
        width: u32,
        height: u32,
        nb_frames: String,
        avg_frame_rate: String,
        duration: String,
    }
    #[derive(serde::Deserialize)]
    struct Probe {
        streams: Vec<Stream>,
    }
    let result: Probe = serde_json::from_str(&output).map_err(|_| ERROR)?;
    let stream = result.streams.first().ok_or(ERROR)?;
    if stream.nb_frames.parse::<u64>().ok() != Some(seconds * 24)
        || stream.avg_frame_rate != "24/1"
        || stream.duration.parse::<f64>().ok() != Some(seconds as f64)
        || stream.width == 0
        || stream.height == 0
    {
        return Err(ERROR.into());
    }
    Ok((stream.width, stream.height))
}

async fn prepare(bytes: Vec<u8>, seconds: u64, limit: u64) -> Result<Vec<u8>, String> {
    if !(1..=60).contains(&seconds) || bytes.len() as u64 > limit {
        return Err(ERROR.into());
    }
    let stage = workspace()?;
    let dir = stage.path();
    let (ffmpeg, probe) = render::binaries()?;
    atomic_write(&dir.join("preview.mp4"), &bytes).map_err(|_| ERROR)?;
    let (w, h) = dimensions(&probe, dir, "preview.mp4", seconds).await?;
    let target = reference_size(w, h)?;
    if target == (w, h) {
        return Ok(bytes);
    }
    let filter = format!("scale={}:{}:flags=lanczos,setsar=1", target.0, target.1);
    let args = [
        "-v",
        "error",
        "-xerror",
        "-nostdin",
        "-n",
        "-protocol_whitelist",
        "file",
        "-f",
        "mov",
        "-enable_drefs",
        "0",
        "-i",
        "preview.mp4",
        "-map",
        "0:v:0",
        "-map_metadata",
        "-1",
        "-map_chapters",
        "-1",
        "-an",
        "-vf",
        &filter,
        "-c:v",
        "libx264",
        "-threads",
        "2",
        "-crf",
        "16",
        "-pix_fmt",
        "yuv420p",
        "-fs",
        &limit.to_string(),
        "-movflags",
        "+faststart",
        "motion.mp4",
    ]
    .map(String::from);
    render::run(&ffmpeg, dir, &args).await?;
    if dimensions(&probe, dir, "motion.mp4", seconds).await? != target {
        return Err(ERROR.into());
    }
    let (reader, len) = attachments::open_written(&dir.join("motion.mp4"), limit)?;
    let mut out = Vec::new();
    reader
        .take(len + 1)
        .read_to_end(&mut out)
        .map_err(|_| ERROR)?;
    if out.len() as u64 != len {
        return Err(ERROR.into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_guide_keeps_aspect_and_meets_seedance_reference_floor() {
        for (w, h) in [(324, 576), (324, 432), (540, 720), (576, 768), (640, 640)] {
            let (width, height) = reference_size(w, h).unwrap();
            assert_eq!(width * h, height * w);
            assert_eq!((width % 2, height % 2), (0, 0));
            assert!(u64::from(width) * u64::from(height) >= MIN_PIXELS);
            assert_eq!(reference_size(width, height).unwrap(), (width, height));
        }
        assert!(reference_size(0, 0).is_err());
        assert!(reference_size(300, 300).is_err());
    }
}
