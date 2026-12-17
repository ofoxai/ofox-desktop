use super::*;

fn input(demuxer: &str) -> Vec<String> {
    let mut args = [
        "-v",
        "error",
        "-xerror",
        "-nostdin",
        "-threads",
        "1",
        "-protocol_whitelist",
        "file",
        "-f",
        demuxer,
    ]
    .map(String::from)
    .to_vec();
    if demuxer == "mov" {
        args.extend(["-enable_drefs", "0"].map(String::from));
    }
    args
}

/// Require a decoded frame or nonempty audio. Explicit demuxers and fixed
/// filenames prevent a damaged file from changing the input protocol.
pub(super) async fn validate(dir: &Path, demuxer: &str, caption: &str) -> Result<(), String> {
    if demuxer == "srt" {
        if fs::read(dir.join("input")).map_err(|_| FAILED)? != caption.as_bytes() {
            return Err(FAILED.into());
        }
        return Ok(());
    }
    let audio = matches!(demuxer, "wav" | "mp3");
    let mut args = input(demuxer);
    args.extend(["-i", "input", "-map", if audio { "0:a:0" } else { "0:v:0" }].map(String::from));
    if demuxer == "mov" {
        args.extend(["-map", "0:a:0?"].map(String::from));
    }
    args.extend(
        [
            "-stats_period",
            "3600",
            "-progress",
            "pipe:1",
            "-f",
            "null",
            "-",
        ]
        .map(String::from),
    );
    let log = render::run(&render::binaries()?.0, dir, &args).await?;
    let metric = if audio { "out_time_us=" } else { "frame=" };
    if log.lines().any(|line| line == "progress=end")
        && log.lines().any(|line| {
            line.strip_prefix(metric)
                .and_then(|v| v.trim().parse::<u64>().ok())
                .is_some_and(|n| n > 0)
        })
    {
        Ok(())
    } else {
        Err(FAILED.into())
    }
}

/// Preserve the original audio as well as one independent, time-aligned
/// track. Apply gain, mute and fades later in the editor using the manifest.
pub(super) async fn align(
    dir: &Path,
    kind: &str,
    offset: u32,
    music: bool,
    frames: u64,
) -> Result<(), String> {
    let samples = frames
        .checked_mul(2000)
        .filter(|s| *s > 0 && *s < MAX_VIDEO_BYTES / 4)
        .ok_or(FAILED)?;
    let start = u64::from(offset) * 48;
    let length = samples
        .checked_sub(start)
        .filter(|s| *s != 0)
        .ok_or(FAILED)?;
    let mut args = input(kind);
    if music {
        args.extend(["-stream_loop", "-1"].map(String::from));
    }
    let filter=format!("aresample=48000,aformat=sample_fmts=s16:channel_layouts=stereo,atrim=end_sample={length},asetpts=N/SR/TB,adelay={start}S:all=1,apad,atrim=end_sample={samples}");
    args.extend(
        [
            "-i",
            "input",
            "-map",
            "0:a:0",
            "-map_metadata",
            "-1",
            "-af",
            &filter,
            "-c:a",
            "pcm_s16le",
            "-f",
            "wav",
            "aligned",
        ]
        .map(String::from),
    );
    let (ffmpeg, probe) = render::binaries()?;
    render::run(&ffmpeg, dir, &args).await?;
    let args = [
        "-v",
        "error",
        "-protocol_whitelist",
        "file",
        "-f",
        "wav",
        "-show_entries",
        "stream=sample_rate,duration_ts,channels",
        "-of",
        "json",
        "aligned",
    ]
    .map(String::from);
    let info = render::run(&probe, dir, &args).await?;
    let doc: serde_json::Value = serde_json::from_str(&info).map_err(|_| FAILED)?;
    let track = &doc["streams"][0];
    if track["sample_rate"] != "48000" || track["channels"] != 2 || track["duration_ts"] != samples
    {
        return Err(FAILED.into());
    }
    Ok(())
}
