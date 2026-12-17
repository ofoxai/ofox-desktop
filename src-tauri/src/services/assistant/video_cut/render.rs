//! A bounded FFmpeg invocation. No caller-provided paths, filter strings or
//! shell arguments enter the subprocess. Only fixed local demuxers are used.
use super::{
    engine::{arguments, Clip},
    FAILED, MAX_VIDEO_BYTES, UNAVAILABLE,
};
use crate::services::assistant::process::{self, Child};
use std::path::{Path, PathBuf};

pub(crate) fn binaries() -> Result<(PathBuf, PathBuf), String> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut dirs: Vec<_> = std::env::split_paths(&path)
        .filter(|p| p.is_absolute())
        .collect();
    #[cfg(target_os = "macos")]
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    #[cfg(not(target_os = "macos"))]
    dirs.dedup();
    for dir in dirs {
        let tool = |name: &str| dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        let pair = (tool("ffmpeg"), tool("ffprobe"));
        if pair.0.is_file() && pair.1.is_file() {
            return Ok(pair);
        }
    }
    Err(UNAVAILABLE.into())
}

pub(crate) async fn run(program: &Path, dir: &Path, args: &[String]) -> Result<String, String> {
    let mut command = tokio::process::Command::new(program);
    process::clean_environment(&mut command);
    command.current_dir(dir).args(args);
    let mut child = Child::spawn(command).map_err(|_| UNAVAILABLE)?;
    drop(child.take_stdin());
    let out = child.take_stdout().ok_or(FAILED)?;
    let err = child.take_stderr().ok_or(FAILED)?;
    let (out, _, status) = tokio::join!(
        process::bounded_output(out, 8192),
        process::bounded_output(err, 0),
        child.child.wait(),
    );
    if !status.is_ok_and(|s| s.success()) {
        return Err(FAILED.into());
    }
    String::from_utf8(out.map_err(|_| FAILED)?).map_err(|_| FAILED.into())
}

/// Probe and decode the exact copies selected for local motion. A valid MIME
/// prefix or file length alone cannot establish that a frame can be rendered.
pub(in crate::services::assistant) async fn preflight_stills(
    stage: &Path,
    formats: &[&'static str],
    ambient: bool,
    mixed: bool,
) -> Result<(), String> {
    let (ffmpeg, probe) = binaries()?;
    let check = async {
        for (index, format) in formats.iter().enumerate() {
            let input = format!("input{index}");
            let dimensions = run(
                &probe,
                stage,
                &[
                    "-v",
                    "error",
                    "-protocol_whitelist",
                    "file",
                    "-f",
                    format,
                    "-i",
                    &input,
                    "-select_streams",
                    "v:0",
                    "-show_entries",
                    "stream=width,height",
                    "-of",
                    "csv=p=0:s=x",
                ]
                .map(String::from),
            )
            .await?;
            source_dimensions(&dimensions)?;
            // Exercise the actual transition filters before submitting a cloud job.
            // The other stills only need a decode and zoompan smoke test.
            let mut test =
                "[0:v:0]scale=64:64,zoompan=z=1:d=6:s=64x64:fps=24,format=yuv420p".to_owned();
            if ambient && index == 0 {
                test.push_str(&super::continuity::edge_light(64, 64, 6, 6, 0));
            }
            if mixed && index == 0 {
                test.push_str(",scale=62:64,pad=64:64:0:0,fillborders=right=2:mode=smear");
                let join = super::continuity::Join {
                    photo_index: 0,
                    enter: true,
                    exit: true,
                };
                test.push_str(&join.blend(0, 6, (64, 64)));
            }
            run(
                &ffmpeg,
                stage,
                &[
                    "-nostdin",
                    "-v",
                    "error",
                    "-xerror",
                    "-abort_on",
                    "empty_output",
                    "-protocol_whitelist",
                    "file",
                    "-threads",
                    "1",
                    "-f",
                    format,
                    "-i",
                    &input,
                    "-filter_complex",
                    &test,
                    "-frames:v",
                    "1",
                    "-c:v",
                    "libx264",
                    "-threads",
                    "1",
                    "-f",
                    "null",
                    "-",
                ]
                .map(String::from),
            )
            .await?;
        }
        Ok(())
    };
    tokio::time::timeout(std::time::Duration::from_secs(25), check)
        .await
        .map_err(|_| FAILED.to_owned())?
}

fn source_dimensions(payload: &str) -> Result<(u32, u32), String> {
    let (w, h) = payload.trim().split_once('x').ok_or(FAILED)?;
    let parse = |s: &str| {
        s.parse::<u32>()
            .ok()
            .filter(|&n| (1..=65535).contains(&n))
            .ok_or(FAILED)
    };
    let (w, h) = (parse(w)?, parse(h)?);
    Ok((w, h))
}

fn photo_size((w, h): (u32, u32)) -> (u32, u32) {
    let even = |value: u32| ((value * 1280 / w.max(h)) & !1).max(2);
    (even(w), even(h))
}

pub(super) async fn render(
    dir: &Path,
    mut clips: Vec<Clip>,
    mix: &super::mix::Mix,
    audio: &[super::mix::Source],
    design: &super::brand::Design,
) -> Result<(), String> {
    let (ffmpeg, probe) = binaries()?;
    let mut duration = 0_u64;
    let mut sizes = std::collections::HashMap::new();
    for clip in &mut clips {
        duration += clip.frames;
        if clip.photo_move.is_some() || (clip.join.is_some() && design.framing.match_edges()) {
            // The same source can recur after a different view or a video.
            // Probe each distinct input so portraits never stretch a landscape.
            if let std::collections::hash_map::Entry::Vacant(entry) = sizes.entry(clip.input) {
                let input = format!("input{}", clip.input);
                let mut args = vec![
                    "-v",
                    "error",
                    "-protocol_whitelist",
                    "file",
                    "-f",
                    clip.demuxer,
                ];
                if clip.demuxer == "mov" {
                    args.extend(["-enable_drefs", "0"]);
                }
                args.extend([
                    "-select_streams",
                    "v:0",
                    "-show_entries",
                    "stream=width,height",
                    "-of",
                    "csv=p=0:s=x",
                    &input,
                ]);
                let args = args.into_iter().map(String::from).collect::<Vec<_>>();
                let payload = run(&probe, dir, &args).await?;
                entry.insert(source_dimensions(&payload)?);
            }
            clip.source_size = sizes.get(&clip.input).copied().map(|size| {
                if clip.photo_move.is_some() {
                    photo_size(size)
                } else {
                    size
                }
            });
        }
        if clip.audio && clip.demuxer == "mov" {
            let mut args = [
                "-v",
                "error",
                "-protocol_whitelist",
                "file",
                "-f",
                "mov",
                "-enable_drefs",
                "0",
                "-select_streams",
                "a:0",
                "-show_entries",
                "stream=index",
                "-of",
                "csv=p=0",
            ]
            .map(String::from)
            .to_vec();
            args.push(format!("input{}", clip.input));
            clip.audio = !run(&probe, dir, &args).await?.trim().is_empty();
        }
    }
    run(
        &ffmpeg,
        dir,
        &arguments(&clips, MAX_VIDEO_BYTES, mix, audio, design),
    )
    .await?;
    let bounds = design.framing.bounds();
    let size = format!("{}x{}", bounds.width, bounds.height);
    for name in std::iter::once("cut.mp4").chain(design.exports.as_ref().map(|_| "clean.mp4")) {
        let dimensions = [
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
            "stream=width,height",
            "-of",
            "csv=p=0:s=x",
            name,
        ]
        .map(String::from);
        if run(&probe, dir, &dimensions).await?.trim() != size {
            return Err(FAILED.into());
        }
        verify(&ffmpeg, dir, name, duration).await?;
    }
    Ok(())
}
pub(super) async fn verify(
    ffmpeg: &Path,
    dir: &Path,
    filename: &str,
    duration: u64,
) -> Result<(), String> {
    // A file-size stop can still return success. Decode the entire result and
    // require both streams plus every planned frame before publication.
    let check = [
        "-v",
        "error",
        "-xerror",
        // Longer than the job timeout. Keep the terminal record within
        // the bounded stdout buffer even on slow machines.
        "-stats_period",
        "3600",
        "-progress",
        "pipe:1",
        "-nostdin",
        "-protocol_whitelist",
        "file",
        "-f",
        "mov",
        "-enable_drefs",
        "0",
        "-i",
        filename,
        "-map",
        "0:v:0",
        "-map",
        "0:a:0",
        "-f",
        "null",
        "-",
    ]
    .map(String::from);
    let stats = run(ffmpeg, dir, &check).await?;
    let frames = stats.lines().rev().find_map(|s| s.strip_prefix("frame="));
    if !stats.lines().any(|s| s == "progress=end")
        || frames.and_then(|v| v.trim().parse::<u64>().ok()) != Some(duration)
    {
        return Err(FAILED.into());
    }
    if mismatch(ffmpeg, dir, filename, duration).await?.is_some() {
        return Err("assistant_video_sync_mismatch".into());
    }
    Ok(())
}
pub(super) async fn mismatch(
    ffmpeg: &Path,
    dir: &Path,
    filename: &str,
    duration: u64,
) -> Result<Option<(u64, u64)>, String> {
    // Frame count alone misses a shortened or delayed AAC track. Compare
    // absolute timestamps, allowing one frame for AAC packet rounding.
    let probe = ffmpeg.with_file_name(format!("ffprobe{}", std::env::consts::EXE_SUFFIX));
    let args = [
        "-v",
        "error",
        "-protocol_whitelist",
        "file",
        "-f",
        "mov",
        "-enable_drefs",
        "0",
        "-show_entries",
        "stream=codec_type,start_time,duration",
        "-of",
        "json",
        filename,
    ]
    .map(String::from);
    let timing = run(&probe, dir, &args).await?;
    let doc: serde_json::Value = serde_json::from_str(&timing).map_err(|_| FAILED)?;
    let streams = doc["streams"].as_array().ok_or(FAILED)?;
    let interval = |kind: &str| -> Result<(f64, f64), String> {
        let selected = streams
            .iter()
            .find(|s| s["codec_type"] == kind)
            .ok_or(FAILED)?;
        let seconds = |field: &str| {
            selected[field]
                .as_str()
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|v| v.is_finite())
                .ok_or(FAILED)
        };
        let start = seconds("start_time")?;
        Ok((start, start + seconds("duration")?))
    };
    let (v0, v1) = interval("video")?;
    let (a0, a1) = interval("audio")?;
    let tolerance = 1.0 / 24.0 + 0.000_002;
    let start = (v0 - a0).abs().max(v0.abs());
    let end = (v1 - a1).abs().max((v1 - duration as f64 / 24.0).abs());
    let (at, error) = if start > tolerance {
        (0, start)
    } else {
        (duration.saturating_sub(1), end)
    };
    Ok((error > tolerance).then_some((at, (error * 1000.0).round() as u64)))
}

#[cfg(test)]
mod sync_tests {
    use super::*;

    #[tokio::test]
    async fn video_narration_sync_rejects_a_short_or_delayed_soundtrack() {
        let Ok((ffmpeg, _)) = binaries() else { return };
        for (offset, len) in [("0", "0.56"), ("0.32", "0.68")] {
            let dir = tempfile::tempdir().unwrap();
            let make = [
                "-v",
                "error",
                "-nostdin",
                "-f",
                "lavfi",
                "-i",
                "color=blue:size=160x90:rate=24:duration=1",
                "-itsoffset",
                offset,
                "-f",
                "lavfi",
                "-i",
                &format!("sine=frequency=440:sample_rate=48000:duration={len}"),
                "-c:v",
                "libx264",
                "-threads",
                "1",
                "-c:a",
                "aac",
                "bad.mp4",
            ]
            .map(String::from);
            run(&ffmpeg, dir.path(), &make).await.unwrap();
            assert!(
                verify(&ffmpeg, dir.path(), "bad.mp4", 24).await.is_err(),
                "{offset} {len}"
            );
        }
    }
}
