//! FFmpeg only sees numbered private copies and integer timings.
use super::continuity;
pub(super) struct Clip {
    pub input: usize,
    pub join: Option<continuity::Join>,
    pub source_size: Option<(u32, u32)>,
    pub photo_move: Option<super::timeline::PhotoMove>,
    pub hold_frames: u64,
    pub start_frame: u64,
    pub frames: u64,
    pub audio: bool,
    pub demuxer: &'static str,
}
fn visual(clips: &[Clip], index: usize, design: &super::brand::Design) -> String {
    let clip = &clips[index];
    let composition = design.composition(index);
    // Keep the first frame of a requested hold and clone that exact picture.
    // Audio, captions and every subsequent cut keep their original timestamps.
    let clones = clip.hold_frames.saturating_sub(1);
    let active = clip.frames - clones;
    let mut graph = format!("[{index}:v:0]setpts=PTS-STARTPTS");
    if let Some(m) = clip.photo_move {
        let (w, h) = clip.source_size.expect("photo size checked by renderer");
        let frames = clip.frames;
        let (a, d) = (
            m.start_zoom,
            i32::from(m.end_zoom) - i32::from(m.start_zoom),
        );
        let last = active.saturating_sub(1).max(1);
        // Supersample for sub-pixel crop steps. Ease to zero velocity at each
        // shared endpoint and pin it exactly, including for a negative delta.
        let z = if active == 1 {
            format!("{a}/100")
        } else if let Some(peak) = m.peak_zoom {
            format!("(100+{}*(1-cos(2*PI*min(on/{last},1)))/2)/100", peak - 100)
        } else {
            format!("({a}+({d})*(1-cos(PI*min(on/{last},1)))/2)/100")
        };
        let focus =
            |axis: &str, p: u8| format!("clip({axis}*{p}/100-{axis}/zoom/2,0,{axis}-{axis}/zoom)");
        let x = focus("iw", m.x);
        let y = focus("ih", m.y);
        graph.push_str(&format!(",trim=end_frame=1,scale={w}*3:{h}*3:flags=bicubic,format=yuv444p,zoompan=z='{z}':x='{x}':y='{y}':d={frames}:s={w}x{h}:fps=24,setsar=1"));
        if m.ambient && active > 2 {
            graph.push_str(",format=yuv420p");
            graph.push_str(&continuity::edge_light(w, h, frames, active, index));
        }
        graph.push_str(&format!(",{composition},setsar=1,format=yuv420p"));
    } else {
        let start = clip.start_frame;
        let end = start + active;
        let seconds = end.div_ceil(24);
        let bounds = design.framing.bounds();
        let target = (bounds.width, bounds.height);
        let bridge = clip
            .join
            .filter(|_| design.framing.match_edges())
            .and_then(|join| {
                let photo = clips.get(join.photo_index)?.source_size?;
                if photo.0 * target.1 != photo.1 * target.0 {
                    return None;
                }
                Some((join, continuity::match_size(clip.source_size?, target)?))
            });
        let composition = bridge
            .as_ref()
            .map_or(composition.as_str(), |(_, fit)| fit.as_str());
        graph.push_str(&format!(",{composition},setsar=1,format=yuv420p,tpad=stop_mode=clone:stop_duration={seconds},fps=24,trim=start_frame={start}:end_frame={end}"));
        if let Some((join, _)) = bridge.filter(|_| active >= 6) {
            graph.push_str(&join.blend(index, active, target));
        }
    }
    if clones > 0 && clip.photo_move.is_none() {
        graph.push_str(&format!(",tpad=stop_mode=clone:stop={clones}"));
    }
    format!("{graph},setpts=N/(24*TB)[v{index}]")
}

pub(super) fn arguments(
    clips: &[Clip],
    max_bytes: u64,
    mix: &super::mix::Mix,
    audio: &[super::mix::Source],
    design: &super::brand::Design,
) -> Vec<String> {
    let mut args: Vec<String> = [
        "-nostdin",
        "-n",
        "-v",
        "error",
        "-xerror",
        "-filter_complex_threads",
        "2",
    ]
    .map(String::from)
    .to_vec();
    let mut graph = Vec::new();
    let mut join = String::new();
    for (index, clip) in clips.iter().enumerate() {
        let start = clip.start_frame;
        let end = start + clip.frames;

        args.extend(
            [
                "-protocol_whitelist",
                "file",
                "-threads",
                "1",
                "-f",
                clip.demuxer,
            ]
            .map(String::from),
        );
        if clip.demuxer == "mov" {
            args.extend(["-enable_drefs", "0"].map(String::from));
        }
        args.extend(["-i".into(), format!("input{}", clip.input)]);
        graph.push(visual(clips, index, design));
        let source = if clip.audio {
            format!(
                "[{index}:a:0]aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo,apad"
            )
        } else {
            "anullsrc=r=48000:cl=stereo".to_owned()
        };
        graph.push(format!(
            "{source},atrim=start_sample={}:end_sample={},asetpts=N/SR/TB[a{index}]",
            start * 2000,
            end * 2000
        ));
        join.push_str(&format!("[v{index}][a{index}]"));
    }
    graph.push(format!(
        "{join}concat=n={}:v=1:a=1[base][original]",
        clips.len()
    ));
    super::mix::append(mix, audio, clips, &mut args, &mut graph);
    design.append(clips.len() + audio.len(), &mut args, &mut graph);
    args.extend(["-filter_complex".into(), graph.join(";")]);
    let mut output = |video: &str, sound: &str, path: &str| {
        args.extend(
            [
                "-map",
                video,
                "-map",
                sound,
                "-map_metadata",
                "-1",
                "-map_chapters",
                "-1",
                "-c:v",
                "libx264",
                "-threads",
                "2",
                "-preset",
                "veryfast",
                "-crf",
                "18",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-b:a",
                "160k",
                "-movflags",
                "+faststart",
                "-fs",
            ]
            .map(String::from),
        );
        args.extend([max_bytes.to_string(), path.into()]);
    };
    if design.exports.is_some() {
        output("[cleanv]", "[cleana]", "clean.mp4");
        output("[outv]", "[captiona]", "cut.mp4");
    } else {
        output("[outv]", "[outa]", "cut.mp4");
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn video_cut_encodes_fixed_demuxers_and_a_timed_pair_per_shot() {
        let args = arguments(
            &[
                Clip {
                    join: None,
                    source_size: None,
                    photo_move: None,
                    hold_frames: 0,
                    input: 0,
                    start_frame: 0,
                    frames: 24,
                    audio: true,
                    demuxer: "mov",
                },
                Clip {
                    join: None,
                    source_size: None,
                    photo_move: None,
                    hold_frames: 0,
                    input: 1,
                    start_frame: 12,
                    frames: 36,
                    audio: false,
                    demuxer: "png_pipe",
                },
                Clip {
                    join: None,
                    source_size: None,
                    photo_move: None,
                    hold_frames: 0,
                    input: 0,
                    start_frame: 0,
                    frames: 72,
                    audio: true,
                    demuxer: "mov",
                },
            ],
            12345,
            &Default::default(),
            &[],
            &Default::default(),
        );
        assert_eq!(
            args.windows(2)
                .filter(|pair| *pair == ["-protocol_whitelist", "file"])
                .count(),
            3
        );
        let filter = &args[args.iter().position(|v| v == "-filter_complex").unwrap() + 1];
        assert!(filter.contains("atrim=start_sample=24000:end_sample=96000"));
        assert!(filter.contains("trim=start_frame=12:end_frame=48"));
        assert!(filter.contains("[v0][a0][v1][a1][v2][a2]concat=n=3:v=1:a=1"));
        assert!(args.windows(2).any(|pair| pair == ["-fs", "12345"]));
        assert!(args.ends_with(&["cut.mp4".into()]));
    }
}
