//! Gain and timing are stored independently of the immutable audio inputs.
use super::{attachments, engine, Library, TimelineClip, FAILED};
use crate::services::assistant::audio_input::{self, Input};
use serde::{Deserialize, Serialize};
use std::{fs, io::Read, path::Path};

const MISSING: &str = "assistant_video_music_missing";
const UNCHANGED: &str = "assistant_video_mix_unchanged";

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Level {
    volume: u8,
    muted: bool,
    fade_in_ms: u32,
    fade_out_ms: u32,
}
impl Default for Level {
    fn default() -> Self {
        Self {
            volume: 100,
            muted: false,
            fade_in_ms: 0,
            fade_out_ms: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Bus {
    Original,
    Music,
    Effects,
    Narration,
    Master,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Track {
    pub(super) source_id: String,
    pub(super) bus: Bus,
    pub(super) offset_ms: u32,
    pub(super) level: Level,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Mix {
    original: Level,
    master: Level,
    pub(super) tracks: Vec<Track>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Adjustment {
    Softer,
    Louder,
    Mute,
    Unmute,
    Set,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MixChange {
    bus: Bus,
    action: Adjustment,
    value: Option<u8>,
}

pub(super) struct Source {
    demuxer: &'static str,
    duration_ms: u64,
}

const MAX_TRACKS: usize = 8;

impl Mix {
    pub(super) fn can_include_narration(&self) -> bool {
        self.tracks
            .iter()
            .filter(|track| track.bus != Bus::Narration)
            .count()
            < MAX_TRACKS
    }
    pub(super) fn include_narration(&mut self, id: &str, offset_ms: u32) {
        self.tracks.retain(|track| track.bus != Bus::Narration);
        self.tracks.push(Track {
            source_id: id.to_owned(),
            bus: Bus::Narration,
            offset_ms,
            level: Level::default(),
        });
    }
    pub fn apply(&mut self, change: MixChange) -> Result<(), String> {
        if matches!(change.action, Adjustment::Set) != change.value.is_some()
            || change.value.is_some_and(|v| v > 100)
        {
            return Err(FAILED.into());
        }
        let mut levels: Vec<_> = match change.bus {
            Bus::Original => vec![&mut self.original],
            Bus::Master => vec![&mut self.master],
            bus => self
                .tracks
                .iter_mut()
                .filter(|t| t.bus == bus)
                .map(|t| &mut t.level)
                .collect(),
        };
        if levels.is_empty() {
            return Err(MISSING.into());
        }
        let mut changed = false;
        for level in &mut levels {
            let before = (level.volume, level.muted);
            match change.action {
                Adjustment::Softer if !level.muted => {
                    level.volume = (u16::from(level.volume) * 3 / 4) as u8
                }
                Adjustment::Louder if !level.muted => level.volume = (level.volume + 10).min(100),
                Adjustment::Mute => level.muted = true,
                Adjustment::Unmute => level.muted = false,
                Adjustment::Set => {
                    level.volume = change.value.ok_or(FAILED)?;
                    level.muted = false;
                }
                _ => {}
            }
            changed |= before != (level.volume, level.muted);
        }
        if !changed {
            return Err(UNCHANGED.into());
        }
        Ok(())
    }

    pub(super) fn validate(&self, library: &Library, clips: &[TimelineClip]) -> Result<(), String> {
        let valid = |level: &Level| {
            level.volume <= 100 && level.fade_in_ms <= 60_000 && level.fade_out_ms <= 60_000
        };
        let samples = clips.iter().map(|clip| clip.frames).sum::<u64>() * 2000;
        if !valid(&self.original)
            || !valid(&self.master)
            || self.tracks.len() > MAX_TRACKS
            || self
                .tracks
                .iter()
                .filter(|t| t.bus == Bus::Narration)
                .count()
                > 1
            || self.tracks.iter().any(|track| {
                !valid(&track.level)
                    || u64::from(track.offset_ms) * 48 >= samples
                    || !match track.bus {
                        Bus::Music | Bus::Effects => {
                            library.audio.iter().any(|f| f.id == track.source_id)
                        }
                        Bus::Narration => library
                            .narration
                            .as_ref()
                            .is_some_and(|f| f.id == track.source_id),
                        _ => false,
                    }
            })
        {
            return Err(FAILED.into());
        }
        Ok(())
    }

    pub(super) fn prepare(
        &self,
        stage: &Path,
        folder: &Path,
        library: &Library,
        clips: &[TimelineClip],
    ) -> Result<Vec<Source>, String> {
        self.validate(library, clips)?;
        self.tracks
            .iter()
            .enumerate()
            .map(|(index, track)| {
                let voice = track.bus == Bus::Narration;
                let cap = if voice {
                    crate::services::assistant::speech::MAX_OUTPUT_BYTES
                } else {
                    audio_input::MAX_BYTES
                };
                let (file, len) =
                    attachments::open_written(&folder.join(&track.source_id), cap as u64)?;
                let mut bytes = vec![];
                file.take(len + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|_| FAILED)?;
                if bytes.len() as u64 != len {
                    return Err(FAILED.into());
                }
                let (info, bytes) = if voice {
                    (audio_input::inspect_generated("wav", &bytes)?, bytes)
                } else {
                    let input = Input::from_bytes("source", bytes)?;
                    (input.info, input.bytes)
                };
                if voice
                    && !track.level.muted
                    && (u64::from(track.offset_ms) + info.duration_ms) * 48
                        > clips.iter().map(|c| c.frames).sum::<u64>() * 2000
                {
                    return Err("assistant_video_voice_too_long".into());
                }
                let demuxer = match info.mime_type.as_str() {
                    "audio/wav" => "wav",
                    "audio/mpeg" => "mp3",
                    _ => return Err(FAILED.into()),
                };
                fs::write(stage.join(format!("track{index}")), bytes).map_err(|_| FAILED)?;
                Ok(Source {
                    demuxer,
                    duration_ms: info.duration_ms,
                })
            })
            .collect()
    }
}

fn gain(level: &Level, samples: u64) -> String {
    let volume = if level.muted { 0 } else { level.volume };
    let mut filters = format!("volume={volume}/100");
    let enter = (u64::from(level.fade_in_ms) * 48).min(samples);
    let exit = (u64::from(level.fade_out_ms) * 48).min(samples);
    if enter > 0 {
        filters.push_str(&format!(",afade=t=in:ss=0:ns={enter}"));
    }
    if exit > 0 {
        filters.push_str(&format!(",afade=t=out:ss={}:ns={exit}", samples - exit));
    }
    filters
}

// The video timeline is 24 fps and the stereo track is 48 kHz, exactly
// 2,000 samples per video frame. All graph labels and paths are internal.
pub(super) fn append(
    mix: &Mix,
    audio: &[Source],
    clips: &[engine::Clip],
    args: &mut Vec<String>,
    graph: &mut Vec<String>,
) {
    if mix == &Mix::default() {
        graph.push("[original]anull[outa]".into());
        return;
    }
    let samples = clips.iter().map(|c| c.frames).sum::<u64>() * 2000;
    graph.push(format!("[original]{}[bed]", gain(&mix.original, samples)));
    let mut layers = String::from("[bed]");
    let mut voice = None;
    for (i, (track, source)) in mix.tracks.iter().zip(audio).enumerate() {
        let start = u64::from(track.offset_ms) * 48;
        let mut length = samples - start;
        args.extend(
            [
                "-protocol_whitelist",
                "file",
                "-threads",
                "1",
                "-f",
                source.demuxer,
            ]
            .map(String::from),
        );
        if track.bus == Bus::Music {
            args.extend(["-stream_loop", "-1"].map(String::from));
        } else {
            length = length.min(source.duration_ms * 48);
        }
        args.extend(["-i".to_owned(), format!("track{i}")]);
        let input = clips.len() + i;
        let filters = gain(&track.level, length);
        graph.push(format!("[{input}:a:0]aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo,atrim=end_sample={length},asetpts=N/SR/TB,{filters},adelay={start}S:all=1[mix{i}]"));
        if track.bus == Bus::Narration {
            voice = Some(i)
        } else {
            layers.push_str(&format!("[mix{i}]"));
        }
    }
    let mut inputs = audio.len() + 1;
    if let Some(i) = voice {
        // Pad the detector explicitly so a short read never cuts off the music tail.
        graph.push(format!(
            "[mix{i}]apad,atrim=end_sample={samples},asplit=2[read][key]"
        ));
        graph.push(format!(
            "{layers}amix=inputs={}:duration=first:normalize=0[under]",
            audio.len()
        ));
        graph.push(
            "[under][key]sidechaincompress=threshold=0.025:ratio=6:attack=12:release=280[duck]"
                .into(),
        );
        layers = "[duck][read]".into();
        inputs = 2;
    }
    graph.push(format!("{layers}amix=inputs={inputs}:duration=first:normalize=0,{},alimiter=level=0:latency=1:limit=0.95,apad,atrim=end_sample={samples},asetpts=N/SR/TB[outa]",gain(&mix.master,samples)));
}
