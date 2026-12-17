//! Generation tools a chat model calls: images, videos and speech, made by
//! the host with the conversation's media defaults. What the user said in the
//! conversation (the tool's arguments) wins over a default; a default the
//! chosen model does not offer is left out rather than refused.
pub(super) mod host;
mod speech_intent;
pub use host::RegenerateRequest;

use super::{
    catalog::{Kind, Model},
    materials,
    media::ImageRequest,
    video::VideoRequest,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeSet;

pub const IMAGE: &str = "generate_image";
pub const VIDEO: &str = "generate_video";
pub const SPEECH: &str = "generate_speech";

/// The most images one run may make, across all of its calls.
/// As many as one deck may generate (`presentation::MAX_IMAGES`).
pub const MAX_IMAGES_PER_RUN: usize = 8;
/// The most speech files one run may make.
pub const MAX_SPEECH_PER_RUN: usize = 3;
pub const SPEECH_LIMIT: &str = "assistant_media_speech_turn_limit";
/// The longest prompt a generation sends, in characters.
pub const MAX_PROMPT_CHARS: usize = 4_000;

pub const INVALID: &str = "assistant_media_invalid_params";
pub const NO_MODEL: &str = "assistant_media_model_unavailable";
pub const TURN_LIMIT: &str = "assistant_media_image_turn_limit";
pub const DECLINED: &str = "assistant_media_declined";

pub fn is_media_tool(name: &str) -> bool {
    matches!(name, IMAGE | VIDEO | SPEECH)
}

/// The generation defaults of one conversation, set under the composer. A
/// new conversation starts from the account's last choice.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MediaDefaults {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<ImageDefaults>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video: Option<VideoDefaults>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speech: Option<SpeechDefaults>,
    /// The generation chips shown beside "+": `image`, `video`, `speech`.
    /// Speech requires a current-turn request or an explicitly selected chip;
    /// saved voice/model preferences alone never authorize a paid call.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hints: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImageDefaults {
    pub model: Option<String>,
    pub size: Option<String>,
    pub quality: Option<String>,
    pub resolution: Option<String>,
    pub aspect_ratio: Option<String>,
    pub output_format: Option<String>,
    pub complexity: Option<String>,
    pub frame_count: Option<u8>,
    pub frame_duration_ms: Option<u32>,
    pub n: Option<u8>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VideoDefaults {
    pub model: Option<String>,
    pub duration: Option<u64>,
    pub resolution: Option<String>,
    pub aspect_ratio: Option<String>,
    pub generate_audio: Option<bool>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SpeechDefaults {
    pub model: Option<String>,
    pub voice: Option<String>,
    pub format: Option<String>,
    pub language: Option<String>,
}

impl MediaDefaults {
    /// Bounded strings and known chips only; models are checked when used.
    pub fn validate(&self) -> Result<(), String> {
        let short = |value: &Option<String>| value.as_ref().is_none_or(|s| s.len() <= 256);
        let image = self.image.as_ref().is_none_or(|d| {
            short(&d.model)
                && short(&d.size)
                && short(&d.quality)
                && short(&d.resolution)
                && short(&d.aspect_ratio)
                && short(&d.output_format)
                && short(&d.complexity)
                && d.n.is_none_or(|n| n >= 1)
                && d.frame_count.is_none_or(|n| (2..=16).contains(&n))
                && d.frame_duration_ms.is_none_or(|n| n >= 20 && n % 10 == 0)
        });
        let video = self
            .video
            .as_ref()
            .is_none_or(|d| short(&d.model) && short(&d.resolution) && short(&d.aspect_ratio));
        let speech = self.speech.as_ref().is_none_or(|d| {
            short(&d.model) && short(&d.voice) && short(&d.format) && short(&d.language)
        });
        let hints = self.hints.len() <= 3
            && self
                .hints
                .iter()
                .all(|h| matches!(h.as_str(), "image" | "video" | "speech"));
        if image && video && speech && hints {
            Ok(())
        } else {
            Err(INVALID.into())
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ImageArgs {
    #[serde(default, rename = "presentationAssetId")]
    pub presentation_asset_id: Option<String>,
    #[serde(default, rename = "planId")]
    pub plan_id: Option<String>,
    #[serde(default)]
    pub revision: Option<u64>,
    pub prompt: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub size: Option<String>,
    #[serde(default)]
    pub quality: Option<String>,
    pub resolution: Option<String>,
    pub aspect_ratio: Option<String>,
    pub output_format: Option<String>,
    pub complexity: Option<String>,
    pub frame_count: Option<u8>,
    pub frame_duration_ms: Option<u32>,
    #[serde(default)]
    pub n: Option<u8>,
    /// An attachment to change instead of drawing from nothing.
    #[serde(default)]
    pub image_ids: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct VideoArgs {
    pub prompt: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub duration: Option<u64>,
    #[serde(default)]
    pub resolution: Option<String>,
    #[serde(default)]
    pub aspect_ratio: Option<String>,
    #[serde(default)]
    pub generate_audio: Option<bool>,
    /// Images, audio and video to start from, in the user's order.
    #[serde(default)]
    pub material_ids: Vec<String>,
    #[serde(default)]
    pub material_use: materials::Use,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SpeechArgs {
    pub text: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub voice: Option<String>,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub language: Option<String>,
    /// How to speak, for a model that takes instructions.
    #[serde(default)]
    pub style: Option<String>,
}

/// A refusal the model can act on: `<code>: <what to change>`.
fn refuse(code: &str, why: impl AsRef<str>) -> String {
    format!("{code}: {}", why.as_ref())
}

fn allowed(name: &str, values: &[String]) -> String {
    if values.is_empty() {
        format!("this model takes no {name}; leave it out")
    } else {
        format!("{name} must be one of {}", values.join(", "))
    }
}

/// The model each kind starts with while the user has chosen none, when the
/// catalog offers it (the renderer's `PREFERRED_GENERATION_MODELS`).
pub const PREFERRED_MEDIA_MODEL_IDS: &[(Kind, &str)] = &[
    (Kind::Image, "openai/gpt-image-2"),
    (Kind::Video, "alibaba/wan-3.0"),
];

/// The model of `kind` to use: the one the user named, else the
/// conversation's default, else the preferred one, else the catalog's first.
pub fn pick_model<'a>(
    models: &'a [Model],
    kind: Kind,
    named: Option<&str>,
    default: Option<&str>,
) -> Result<&'a Model, String> {
    let of_kind = |id: &str| models.iter().find(|m| m.id == id && m.kind == kind);
    let ids = || {
        models
            .iter()
            .filter(|m| m.kind == kind)
            .map(|m| m.id.as_str())
            .collect::<Vec<_>>()
    };
    if let Some(named) = named.filter(|s| !s.is_empty()) {
        return of_kind(named).ok_or_else(|| {
            refuse(
                NO_MODEL,
                format!("{named} is not available; use one of {}", ids().join(", ")),
            )
        });
    }
    let preferred = || {
        PREFERRED_MEDIA_MODEL_IDS
            .iter()
            .filter(|(of, _)| *of == kind)
            .find_map(|(_, id)| of_kind(id).filter(|m| usable(m)))
    };
    default
        .and_then(of_kind)
        .or_else(preferred)
        .or_else(|| models.iter().find(|m| m.kind == kind && usable(m)))
        .ok_or_else(|| refuse(NO_MODEL, "no model of this kind is available"))
}

fn usable(model: &Model) -> bool {
    match model.kind {
        Kind::Image => model.image.as_ref().is_some_and(|c| c.generations),
        Kind::Video => model.video.is_some(),
        Kind::Speech => model.audio.is_some(),
        _ => false,
    }
}

fn prompt(text: &str) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > MAX_PROMPT_CHARS {
        return Err(refuse(
            INVALID,
            format!("the prompt must have 1 to {MAX_PROMPT_CHARS} characters"),
        ));
    }
    Ok(text.to_owned())
}

/// A value the user named must be one the model offers; a default that is
/// not is dropped.
fn choose(
    name: &str,
    asked: Option<&String>,
    default: Option<&String>,
    offered: &[String],
) -> Result<Option<String>, String> {
    match asked {
        Some(value) if offered.contains(value) => Ok(Some(value.clone())),
        Some(_) => Err(refuse(INVALID, allowed(name, offered))),
        None => Ok(default.filter(|v| offered.contains(v)).cloned()),
    }
}

/// Resolve an explicit format against the live catalog. A different model
/// is a proposal only, and must be confirmed before dispatch.
pub(super) fn image_for_format<'a>(
    models: &'a [Model],
    default: Option<&str>,
    args: &ImageArgs,
    direct: bool,
) -> Result<(&'a Model, Option<&'a str>), String> {
    let named = pick_model(models, Kind::Image, args.model.as_deref(), default)?;
    let Some(format) = args.output_format.as_deref() else {
        return Ok((named, None));
    };
    let edit = !args.image_ids.is_empty();
    let supports = |model: &Model| {
        model.image.as_ref().is_some_and(|caps| {
            (if edit {
                caps.edits && format != "svg"
            } else {
                caps.generations
            }) && (caps.native_formats.as_slice() == [format]
                || caps.output_formats.iter().any(|f| f == format))
        })
    };
    if direct || args.presentation_asset_id.is_some() {
        return Ok((named, None));
    }
    let current = pick_model(models, Kind::Image, None, default)?;
    let candidate = if supports(named) {
        named
    } else {
        models.iter().filter(|m| supports(m) && image_request(m,None,args,0).is_ok())
            .min_by_key(|m| (m.id != current.id, m.id != "openai/gpt-image-2.6-flare"))
            .ok_or_else(|| refuse(INVALID, "no compatible image model for that format and input; ask the user to change them"))?
    };
    let previous = if !supports(named) {
        Some(named.id.as_str())
    } else if !supports(current) {
        Some(current.id.as_str())
    } else {
        None
    };
    Ok((candidate, previous))
}

/// The image request for `args` on `model`: `made` images were already made
/// in this run. The input image, when any, is checked by the caller.
pub fn image_request(
    model: &Model,
    defaults: Option<&ImageDefaults>,
    args: &ImageArgs,
    made: usize,
) -> Result<(String, ImageRequest), String> {
    let caps = model
        .image
        .as_ref()
        .ok_or_else(|| refuse(NO_MODEL, "not an image model"))?;
    let prompt = prompt(&args.prompt)?;
    if args.image_ids.len() > 1 {
        return Err(refuse(INVALID, "change one image at a time"));
    }
    let edit = !args.image_ids.is_empty();
    if edit && !caps.edits {
        return Err(refuse(INVALID, "this model cannot change an image"));
    }
    if !edit && !caps.generations {
        return Err(refuse(INVALID, "this model only changes images"));
    }
    let same = defaults.filter(|d| d.model.as_deref().is_none_or(|m| m == model.id));
    let planned = args.presentation_asset_id.is_some();
    let mut output_format = choose(
        "output_format",
        args.output_format
            .as_ref()
            .filter(|f| caps.native_formats.as_slice() != [f.as_str()]),
        same.and_then(|d| d.output_format.as_ref()),
        &caps.output_formats,
    )?;
    if (edit && output_format.as_deref() == Some("svg"))
        || (planned
            && output_format
                .as_deref()
                .is_some_and(|v| !matches!(v, "jpeg" | "png")))
    {
        if args.output_format.is_some() {
            return Err(refuse(
                INVALID,
                "SVG requires text to image. Slide images require PNG or JPEG.",
            ));
        }
        output_format = None;
    }
    let gif = output_format.as_deref() == Some("gif");
    let svg = output_format.as_deref() == Some("svg");
    let resolution = choose(
        "resolution",
        args.resolution.as_ref(),
        same.and_then(|d| d.resolution.as_ref()),
        &caps.resolutions,
    )?;
    let aspect_ratio = choose(
        "aspect_ratio",
        args.aspect_ratio.as_ref(),
        same.and_then(|d| d.aspect_ratio.as_ref()),
        &caps.aspect_ratios,
    )?;
    let complexity = choose(
        "complexity",
        args.complexity.as_ref(),
        same.and_then(|d| d.complexity.as_ref()),
        &caps.complexities,
    )?;
    let frame_defaults = same.filter(|d| gif && d.output_format.as_deref() == Some("gif"));
    let frame_count = args
        .frame_count
        .or(frame_defaults.and_then(|d| d.frame_count));
    let frame_duration_ms = args
        .frame_duration_ms
        .or(frame_defaults.and_then(|d| d.frame_duration_ms));
    let valid_size =
        |s: &String| ImageRequest::accepts_size(caps, s, gif) && !(gif && frame_count == Some(2));
    let size = match &args.size {
        Some(s) if valid_size(s) => Some(s.clone()),
        Some(_) => {
            return Err(refuse(
                INVALID,
                if gif {
                    "Use automatic frame size or 512x512 for at least 3 frames".to_string()
                } else {
                    allowed("size", &caps.sizes)
                },
            ))
        }
        None => same
            .and_then(|d| d.size.as_ref())
            .filter(|s| valid_size(s))
            .cloned(),
    };
    let quality = choose(
        "quality",
        args.quality.as_ref(),
        same.and_then(|d| d.quality.as_ref()),
        &caps.qualities,
    )?;
    let requested_n = if svg {
        Some(args.n.unwrap_or(1))
    } else {
        args.n.or(same.and_then(|d| d.n))
    };
    let n = if model.id == "volcengine/doubao-seedream-5.0-pro" {
        // Planned assets keep their Host count/reservation of one. This exact
        // provider contract rejects the n wire field even when V1 advertises it.
        match requested_n {
            None | Some(1) => None,
            _ => {
                return Err(refuse(
                    INVALID,
                    "Seedream 5.0 Pro makes one image per call; leave n out",
                ))
            }
        }
    } else {
        match requested_n {
            Some(n) if !caps.n && n > 1 => {
                if args.n.is_some() {
                    return Err(refuse(INVALID, "this model makes one image per call"));
                }
                None
            }
            Some(n) if caps.n => Some(n),
            _ => None,
        }
    };
    let count = n.unwrap_or(1) as usize;
    let limit = ImageRequest::batch_limit(&model.id);
    if count > limit {
        return Err(refuse(
            INVALID,
            format!(
                "this model supports up to {limit} images per request. Request smaller batches."
            ),
        ));
    }
    if count == 0 || made + count > MAX_IMAGES_PER_RUN {
        return Err(refuse(
            TURN_LIMIT,
            format!(
                "at most {MAX_IMAGES_PER_RUN} images per reply; {} left",
                MAX_IMAGES_PER_RUN.saturating_sub(made)
            ),
        ));
    }
    let request = ImageRequest {
        size,
        quality,
        n,
        resolution,
        aspect_ratio,
        output_format,
        complexity,
        frame_count,
        frame_duration_ms,
        svg_model: None,
        input_attachment_id: args.image_ids.first().cloned(),
    };
    request
        .validate(caps)
        .map_err(|code| refuse(&code, "these parameters do not fit the model"))?;
    Ok((prompt, request))
}

/// The video request for `args` on `model`, frames from `plan`.
pub fn video_request(
    model: &Model,
    defaults: Option<&VideoDefaults>,
    args: &VideoArgs,
    plan: &materials::Plan,
) -> Result<(String, VideoRequest), String> {
    let caps = model
        .video
        .as_ref()
        .ok_or_else(|| refuse(NO_MODEL, "not a video model"))?;
    let prompt = prompt(&args.prompt)?;
    let mode = plan.mode();
    if !caps.modes.iter().any(|m| m == mode) {
        return Err(refuse(
            materials::UNSUPPORTED_MATERIAL,
            format!(
                "this model does not take these files (it supports {})",
                caps.modes.join(", ")
            ),
        ));
    }
    let same = defaults.filter(|d| d.model.as_deref().is_none_or(|m| m == model.id));
    let (min, max) = (
        caps.min_duration.unwrap_or(1),
        caps.max_duration.unwrap_or(0),
    );
    let in_range = |d: u64| d >= min && d <= max;
    let duration = match args.duration {
        Some(d) if in_range(d) => d,
        Some(_) => {
            return Err(refuse(
                INVALID,
                format!("duration must be {min} to {max} seconds"),
            ))
        }
        None => same
            .and_then(|d| d.duration)
            .filter(|d| in_range(*d))
            .unwrap_or_else(|| 5.clamp(min, max.max(min))),
    };
    let resolution = choose(
        "resolution",
        args.resolution.as_ref(),
        same.and_then(|d| d.resolution.as_ref()),
        &caps.resolutions,
    )?
    .or_else(|| caps.default_resolution.clone())
    .or_else(|| caps.resolutions.first().cloned())
    .ok_or_else(|| refuse(INVALID, "the model lists no resolution"))?;
    let aspect_ratio = choose(
        "aspect_ratio",
        args.aspect_ratio.as_ref(),
        same.and_then(|d| d.aspect_ratio.as_ref()),
        &caps.aspect_ratios,
    )?;
    let generate_audio = match args.generate_audio {
        Some(true) if !caps.supports_audio => {
            return Err(refuse(INVALID, "this model makes silent videos"))
        }
        Some(audio) => audio,
        None => same.and_then(|d| d.generate_audio).unwrap_or(true) && caps.supports_audio,
    };
    let request = VideoRequest {
        duration,
        resolution,
        aspect_ratio,
        generate_audio,
        first_frame_id: plan.first_frame.clone(),
        last_frame_id: plan.last_frame.clone(),
    };
    if plan.references.is_empty() {
        request
            .validate(caps)
            .map_err(|code| refuse(&code, "these parameters do not fit the model"))?;
    }
    Ok((prompt, request))
}

/// The speech request for `args` on `model`; ids are filled in by the host.
pub fn speech_choice(
    model: &Model,
    defaults: Option<&SpeechDefaults>,
    args: &SpeechArgs,
) -> Result<SpeechChoice, String> {
    let caps = model
        .audio
        .as_ref()
        .ok_or_else(|| refuse(NO_MODEL, "not a speech model"))?;
    let text = args.text.trim();
    if text.is_empty() || text.chars().count() > super::speech::MAX_INPUT_CHARS {
        return Err(refuse(
            INVALID,
            format!(
                "the text must have 1 to {} characters",
                super::speech::MAX_INPUT_CHARS
            ),
        ));
    }
    let same = defaults.filter(|d| d.model.as_deref().is_none_or(|m| m == model.id));
    let formats: Vec<String> = caps
        .response_formats
        .iter()
        .filter(|f| *f != "pcm")
        .cloned()
        .collect();
    let format = choose(
        "format",
        args.format.as_ref(),
        same.and_then(|d| d.format.as_ref()),
        &formats,
    )?
    .or_else(|| {
        formats
            .contains(&caps.default_format)
            .then(|| caps.default_format.clone())
    })
    .or_else(|| formats.first().cloned())
    .ok_or_else(|| refuse(INVALID, "the model lists no output format"))?;
    let voice = args
        .voice
        .clone()
        .filter(|v| !v.is_empty())
        .or_else(|| same.and_then(|d| d.voice.clone()))
        .or_else(|| caps.suggested_voices.first().cloned())
        .ok_or_else(|| refuse(INVALID, "name a voice"))?;
    let language = match args
        .language
        .as_ref()
        .or(same.and_then(|d| d.language.as_ref()))
    {
        Some(l) if ["zh", "en", "ja"].contains(&l.as_str()) && caps.language => Some(l.clone()),
        Some(_) if args.language.is_some() => {
            return Err(refuse(
                INVALID,
                "language must be zh, en or ja, or left out",
            ))
        }
        _ => None,
    };
    let style = args.style.clone().filter(|s| !s.trim().is_empty());
    if style.is_some() && !caps.instructions {
        return Err(refuse(INVALID, "this model takes no speaking style"));
    }
    Ok(SpeechChoice {
        text: text.to_owned(),
        voice,
        format,
        language,
        style,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpeechChoice {
    pub text: String,
    pub voice: String,
    pub format: String,
    pub language: Option<String>,
    pub style: Option<String>,
}

/// The planner needs the default model's sizes. A tool call may explicitly
/// name a different model, so offer the union in its schema and validate
/// against the chosen model before dispatch.
pub fn run_params(models: &[Model], defaults: &MediaDefaults, speech_allowed: bool) -> Value {
    let ids = |kind| {
        models
            .iter()
            .filter(|m| m.kind == kind && usable(m))
            .map(|m| m.id.clone())
            .collect::<Vec<_>>()
    };
    let mut params = serde_json::Map::new();
    let image = defaults.image.as_ref();
    if let Ok(model) = pick_model(
        models,
        Kind::Image,
        None,
        image.and_then(|d| d.model.as_deref()),
    ) {
        let caps = model.image.as_ref().expect("usable image model");
        let images: Vec<_> = models
            .iter()
            .filter(|m| m.kind == Kind::Image && usable(m))
            .filter_map(|m| m.image.as_ref())
            .collect();
        let choices = json!({
            "customSize":images.iter().any(|c|c.custom_size.is_some()),
            "sizes":images.iter().flat_map(|c|&c.sizes).collect::<BTreeSet<_>>(),
            "qualities":images.iter().flat_map(|c|&c.qualities).collect::<BTreeSet<_>>(),
            "resolutions":images.iter().flat_map(|c|&c.resolutions).collect::<BTreeSet<_>>(),
            "aspectRatios":images.iter().flat_map(|c|&c.aspect_ratios).collect::<BTreeSet<_>>(),
            "complexities":images.iter().flat_map(|c|&c.complexities).collect::<BTreeSet<_>>(),
            "outputFormats":images.iter().flat_map(|c|c.output_formats.iter().chain(&c.native_formats)).collect::<BTreeSet<_>>(),
            "several":images.iter().any(|c|c.n)
        });
        params.insert(
            "image".into(),
            json!({"model":model.id,"models":ids(Kind::Image),"sizes":caps.sizes,
                "qualities":caps.qualities,"choices":choices,"edits":caps.edits,
                "several":caps.n,"maxImages":MAX_IMAGES_PER_RUN}),
        );
    }
    let video = defaults.video.as_ref();
    if let Ok(model) = pick_model(
        models,
        Kind::Video,
        None,
        video.and_then(|d| d.model.as_deref()),
    ) {
        let videos: Vec<_> = models
            .iter()
            .filter(|m| m.kind == Kind::Video)
            .filter_map(|m| m.video.as_ref())
            .collect();
        params.insert(
            "video".into(),
            json!({"model":model.id,"models":ids(Kind::Video),
                "modes":videos.iter().flat_map(|c|&c.modes).collect::<BTreeSet<_>>(),
                "resolutions":videos.iter().flat_map(|c|&c.resolutions).collect::<BTreeSet<_>>(),
                "aspectRatios":videos.iter().flat_map(|c|&c.aspect_ratios).collect::<BTreeSet<_>>(),
                "minDuration":videos.iter().filter_map(|c|c.min_duration).min(),
                "maxDuration":videos.iter().filter_map(|c|c.max_duration).max(),
                "audio":videos.iter().any(|c|c.supports_audio)}),
        );
    }
    let speech = defaults.speech.as_ref();
    if let Ok(model) = pick_model(
        models,
        Kind::Speech,
        None,
        speech.and_then(|d| d.model.as_deref()),
    ) {
        if speech_allowed {
            let caps = model.audio.as_ref().expect("usable speech model");
            params.insert(
                "speech".into(),
                json!({"model":model.id,"models":ids(Kind::Speech),
                    "voices":caps.suggested_voices,"style":caps.instructions}),
            );
        }
    }
    let hints: Vec<_> = defaults
        .hints
        .iter()
        .filter(|hint| speech_allowed || hint.as_str() != "speech")
        .collect();
    params.insert("hints".into(), json!(hints));
    Value::Object(params)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::assistant::catalog::{ImageCapabilities, VideoCapabilities};

    fn model(id: &str, kind: Kind) -> Model {
        let mut model: Model = serde_json::from_value(json!({
            "id": id, "name": id, "contextWindow": 1, "maxOutputTokens": 1,
            "supportsImages": false, "inputModalities": [], "supportedEndpoints": [],
            "inputPricePerMillion": null, "outputPricePerMillion": null,
            "pricing": {}, "cost": {}, "pricingKnown": false, "kind": "chat",
        }))
        .unwrap();
        model.kind = kind;
        model
    }
    fn image_model(id: &str) -> Model {
        let mut m = model(id, Kind::Image);
        m.image = Some(ImageCapabilities {
            generations: true,
            edits: true,
            n: true,
            sizes: vec!["1024x1024".into(), "1536x1024".into()],
            qualities: vec!["low".into(), "high".into()],
            custom_size: None,
            output_formats: vec![],
            aspect_ratios: vec![],
            resolutions: vec![],
            native_formats: vec![],
            complexities: vec![],
            per_image_price: Some("0.02".into()),
            token_pricing: None,
        });
        m
    }
    fn video_model(id: &str) -> Model {
        let mut m = model(id, Kind::Video);
        m.video = Some(VideoCapabilities {
            modes: vec!["t2v".into(), "i2v".into()],
            resolutions: vec!["480p".into(), "720p".into()],
            default_resolution: Some("720p".into()),
            min_duration: Some(4),
            max_duration: Some(15),
            supports_audio: true,
            aspect_ratios: vec!["16:9".into(), "9:16".into()],
            from_price_per_second: None,
        });
        m
    }
    fn image_args(prompt: &str) -> ImageArgs {
        serde_json::from_value(json!({ "prompt": prompt })).unwrap()
    }
    fn video_args(value: Value) -> VideoArgs {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn the_named_model_wins_then_the_default_then_the_first() {
        let models = vec![image_model("a"), image_model("b"), video_model("v")];
        assert_eq!(
            pick_model(&models, Kind::Image, Some("b"), Some("a"))
                .unwrap()
                .id,
            "b"
        );
        assert_eq!(
            pick_model(&models, Kind::Image, None, Some("b"))
                .unwrap()
                .id,
            "b"
        );
        assert_eq!(
            pick_model(&models, Kind::Image, None, Some("gone"))
                .unwrap()
                .id,
            "a"
        );
        assert_eq!(
            pick_model(&models, Kind::Image, None, None).unwrap().id,
            "a"
        );
        let named = pick_model(&models, Kind::Image, Some("v"), None).unwrap_err();
        assert!(
            named.starts_with(NO_MODEL) && named.contains("a, b"),
            "{named}"
        );
        assert!(pick_model(&models, Kind::Speech, None, None).is_err());
    }

    #[test]
    fn without_a_choice_images_go_to_gpt_image_2_and_videos_to_wan_3() {
        let models = vec![
            image_model("google/gemini-2.5-flash-image"),
            image_model("openai/gpt-image-2"),
            video_model("alibaba/happyhorse-1.0"),
            video_model("alibaba/wan-3.0"),
        ];
        let first = |kind, default| pick_model(&models, kind, None, default).unwrap().id.clone();
        assert_eq!(first(Kind::Image, None), "openai/gpt-image-2");
        assert_eq!(first(Kind::Video, None), "alibaba/wan-3.0");
        assert_eq!(first(Kind::Image, Some("gone")), "openai/gpt-image-2");
        // The user's own choice still wins, and a catalog without them falls
        // back to its first model.
        assert_eq!(
            first(Kind::Video, Some("alibaba/happyhorse-1.0")),
            "alibaba/happyhorse-1.0"
        );
        let others = vec![image_model("x/one"), image_model("x/two")];
        assert_eq!(
            pick_model(&others, Kind::Image, None, None).unwrap().id,
            "x/one"
        );
    }

    #[test]
    fn svg_uses_current_openai_chat_or_fixed_fallback_and_never_implicitly_switches() {
        let banana = image_model("google/gemini-nano-banana-3");
        let mut gpt = image_model("openai/gpt-image-2.6-flare");
        gpt.image.as_mut().unwrap().output_formats = vec!["png".into(), "svg".into(), "gif".into()];
        let models = [
            banana,
            gpt,
            model("openai/gpt-6.1-sol", Kind::Chat),
            model("openai/gpt-6-luna", Kind::Chat),
        ];
        let mut args = image_args("logo");
        args.output_format = Some("svg".into());
        let (chosen, confirmation) =
            image_for_format(&models, Some(&models[0].id), &args, false).unwrap();
        assert_eq!(confirmation, Some(models[0].id.as_str()));
        assert_eq!(chosen.id, models[1].id);
        let (_, mut request) = image_request(chosen, None, &args, 0).unwrap();
        assert_eq!(request.n, Some(1));
        for (chat, writer) in [
            ("anthropic/claude", "gpt-6.1-sol"),
            ("openai/gpt-6-luna", "gpt-6-luna"),
        ] {
            request.set_svg_writer(chat, &models).unwrap();
            assert_eq!(request.svg_model.as_deref(), Some(writer));
        }
        assert!(request.set_svg_writer("openai/missing", &models).is_err());
        args.n = Some(2);
        assert!(image_request(chosen, None, &args, 0).is_err());
        args.image_ids = vec!["image".into()];
        assert!(image_for_format(&models, None, &args, false).is_err());
        assert!(image_request(chosen, None, &args, 0).is_err());
        args.output_format = Some("gif".into());
        args.frame_count = Some(5);
        args.frame_duration_ms = Some(120);
        args.size = Some("512x512".into());
        assert!(image_request(chosen, None, &args, 0).is_ok());
        args.output_format = Some("png".into());
        assert!(image_request(chosen, None, &args, 0).is_err());
    }

    #[test]
    fn image_parameters_take_the_users_words_over_the_defaults() {
        let model = image_model("img");
        let defaults = ImageDefaults {
            model: Some("img".into()),
            size: Some("1536x1024".into()),
            quality: Some("high".into()),
            n: Some(2),
            ..Default::default()
        };
        let (prompt, request) =
            image_request(&model, Some(&defaults), &image_args("  a cat  "), 0).unwrap();
        assert_eq!(prompt, "a cat");
        assert_eq!(request.size.as_deref(), Some("1536x1024"));
        assert_eq!(request.quality.as_deref(), Some("high"));
        assert_eq!(request.n, Some(2));
        let mut said = image_args("a cat");
        said.size = Some("1024x1024".into());
        said.n = Some(1);
        let (_, request) = image_request(&model, Some(&defaults), &said, 0).unwrap();
        assert_eq!(request.size.as_deref(), Some("1024x1024"));
        assert_eq!(request.n, Some(1));
    }

    #[tokio::test]
    async fn seedream_pro_compat_planned_single_image_omits_n_on_the_actual_wire() {
        use wiremock::{
            matchers::{header, method, path},
            Mock, MockServer, ResponseTemplate,
        };
        let model = image_model("volcengine/doubao-seedream-5.0-pro");
        // tool_image fills n=Some(1) for a planned asset before image_request.
        // The broad V1 row advertises n, so use caps.n=true in this regression.
        let args: ImageArgs = serde_json::from_value(json!({
            "prompt":"One authored concept illustration", "model":model.id,
            "presentationAssetId":"cover", "planId":"plan", "revision":1, "n":1
        }))
        .unwrap();
        let defaults = ImageDefaults {
            model: Some("openai/gpt-image-2.6-flare".into()),
            size: Some("1536x1024".into()),
            quality: Some("high".into()),
            n: Some(4),
            ..Default::default()
        };
        let (prompt, request) = image_request(&model, Some(&defaults), &args, 0).unwrap();
        assert_eq!(args.n, Some(1), "do not mutate the Host planned count");
        assert_eq!(
            request.count(),
            1,
            "reservation/decode still expect one image"
        );
        let server = MockServer::start().await;
        let response = json!({"data":[{"b64_json":"synthetic-wire-only-fixture"}]});
        Mock::given(method("POST"))
            .and(path("/v1/images/generations"))
            .and(header("Authorization", "Bearer synthetic-pro-wire-key"))
            .respond_with(ResponseTemplate::new(200).set_body_json(&response))
            .expect(1)
            .mount(&server)
            .await;
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let result = super::super::media_http::request(
            &client,
            &server.uri(),
            "synthetic-pro-wire-key",
            &model.id,
            &prompt,
            &request,
            None,
        )
        .await
        .unwrap();
        assert_eq!(result.value, response);
        let sent = server.received_requests().await.unwrap();
        let body: Value = serde_json::from_slice(&sent[0].body).unwrap();
        assert_eq!(
            body,
            json!({"model":model.id,"prompt":prompt}),
            "exact Pro rejects n; no default GPT parameter may leak to its wire body"
        );
    }

    #[test]
    fn seedream_pro_compat_multiple_images_are_rejected_before_submission() {
        let model = image_model("volcengine/doubao-seedream-5.0-pro");
        for n in [2, 4, 0] {
            let mut args = image_args("One illustration");
            args.n = Some(n);
            let error = image_request(&model, None, &args, 0).unwrap_err();
            assert!(error.starts_with(INVALID), "{error}");
            assert!(error.contains("one image"), "{error}");
        }
        let defaults = ImageDefaults {
            model: Some(model.id.clone()),
            n: Some(2),
            ..Default::default()
        };
        assert!(image_request(&model, Some(&defaults), &image_args("x"), 0).is_err());
    }

    #[test]
    fn seedream_pro_compat_other_models_keep_explicit_single_image_n() {
        for id in [
            "qwen/qwen-image-3.0",
            "volcengine/doubao-seedream-5.0-flash",
            "volcengine/doubao-seedream-5.0-pro-preview",
        ] {
            let model = image_model(id);
            let mut args = image_args("One image");
            args.n = Some(1);
            let (_, request) = image_request(&model, None, &args, 0).unwrap();
            assert_eq!(request.n, Some(1), "{id}");
            assert_eq!(request.count(), 1);
        }
    }

    #[test]
    fn seedream_pro_compat_drops_all_defaults_from_the_gpt_model() {
        let model = image_model("volcengine/doubao-seedream-5.0-pro");
        let defaults = ImageDefaults {
            model: Some("openai/gpt-image-2.6-flare".into()),
            size: Some("1536x1024".into()),
            quality: Some("high".into()),
            n: Some(4),
            ..Default::default()
        };
        let (_, request) = image_request(&model, Some(&defaults), &image_args("x"), 0).unwrap();
        assert_eq!(request.size, None);
        assert_eq!(request.quality, None);
        assert_eq!(request.n, None);
        assert_eq!(request.count(), 1);
    }

    #[test]
    fn defaults_of_another_model_are_not_applied() {
        let model = image_model("other");
        let defaults = ImageDefaults {
            model: Some("img".into()),
            size: Some("1536x1024".into()),
            ..Default::default()
        };
        let (_, request) = image_request(&model, Some(&defaults), &image_args("x"), 0).unwrap();
        assert_eq!(request.size, None);
    }

    #[test]
    fn a_named_value_the_model_does_not_offer_is_refused_with_the_choices() {
        let mut args = image_args("x");
        args.size = Some("640x480".into());
        let error = image_request(&image_model("img"), None, &args, 0).unwrap_err();
        assert!(
            error.starts_with(INVALID) && error.contains("1024x1024"),
            "{error}"
        );
        let defaults = ImageDefaults {
            size: Some("640x480".into()),
            ..Default::default()
        };
        let (_, request) =
            image_request(&image_model("img"), Some(&defaults), &image_args("x"), 0).unwrap();
        assert_eq!(request.size, None, "a stale default is dropped");
    }

    #[test]
    fn images_per_run_are_capped() {
        let model = image_model("img");
        assert!(image_request(&model, None, &image_args("x"), MAX_IMAGES_PER_RUN - 1).is_ok());
        let error = image_request(&model, None, &image_args("x"), MAX_IMAGES_PER_RUN).unwrap_err();
        assert!(error.starts_with(TURN_LIMIT), "{error}");
        let mut many = image_args("x");
        many.n = Some(3);
        assert!(image_request(&model, None, &many, MAX_IMAGES_PER_RUN - 2)
            .unwrap_err()
            .starts_with(TURN_LIMIT));
    }

    #[test]
    fn an_edit_takes_one_image_on_a_model_that_edits() {
        let mut args = image_args("make it blue");
        args.image_ids = vec!["a".into()];
        let (_, request) = image_request(&image_model("img"), None, &args, 0).unwrap();
        assert_eq!(request.input_attachment_id.as_deref(), Some("a"));
        args.image_ids.push("b".into());
        assert!(image_request(&image_model("img"), None, &args, 0).is_err());
        let mut no_edits = image_model("img");
        no_edits.image.as_mut().unwrap().edits = false;
        args.image_ids.pop();
        assert!(image_request(&no_edits, None, &args, 0).is_err());
    }

    #[test]
    fn an_empty_or_huge_prompt_is_refused() {
        assert!(image_request(&image_model("i"), None, &image_args("  "), 0).is_err());
        let long = "x".repeat(MAX_PROMPT_CHARS + 1);
        assert!(image_request(&image_model("i"), None, &image_args(&long), 0).is_err());
    }

    #[test]
    fn video_defaults_fill_what_the_user_did_not_say_and_sound_is_on() {
        let model = video_model("vid");
        let defaults = VideoDefaults {
            model: Some("vid".into()),
            duration: Some(8),
            resolution: Some("480p".into()),
            aspect_ratio: Some("9:16".into()),
            generate_audio: None,
        };
        let plan = materials::Plan::default();
        let (_, request) = video_request(
            &model,
            Some(&defaults),
            &video_args(json!({"prompt":"waves"})),
            &plan,
        )
        .unwrap();
        assert_eq!((request.duration, request.resolution.as_str()), (8, "480p"));
        assert_eq!(request.aspect_ratio.as_deref(), Some("9:16"));
        assert!(request.generate_audio);
        let (_, said) = video_request(
            &model,
            Some(&defaults),
            &video_args(json!({"prompt":"waves","duration":4,"generate_audio":false})),
            &plan,
        )
        .unwrap();
        assert_eq!(said.duration, 4);
        assert!(!said.generate_audio);
        let (_, bare) =
            video_request(&model, None, &video_args(json!({"prompt":"x"})), &plan).unwrap();
        assert_eq!((bare.duration, bare.resolution.as_str()), (5, "720p"));
    }

    #[test]
    fn a_video_out_of_range_or_with_files_the_model_cannot_take_is_refused() {
        let model = video_model("vid");
        let plan = materials::Plan::default();
        let error = video_request(
            &model,
            None,
            &video_args(json!({"prompt":"x","duration":60})),
            &plan,
        )
        .unwrap_err();
        assert!(error.contains("4 to 15"), "{error}");
        let with_video = materials::plan(
            &[materials::Material {
                id: "m".into(),
                kind: materials::Kind::Video,
                duration_ms: None,
            }],
            materials::Use::Auto,
        )
        .unwrap();
        let error = video_request(
            &model,
            None,
            &video_args(json!({"prompt":"x"})),
            &with_video,
        )
        .unwrap_err();
        assert!(
            error.starts_with(materials::UNSUPPORTED_MATERIAL),
            "{error}"
        );
    }

    #[test]
    fn a_first_frame_plan_becomes_the_request_frames() {
        let (start, end) = (
            crate::services::assistant::types::id(),
            crate::services::assistant::types::id(),
        );
        let plan = materials::Plan {
            first_frame: Some(start.clone()),
            last_frame: Some(end.clone()),
            references: vec![],
        };
        let (_, request) = video_request(
            &video_model("vid"),
            None,
            &video_args(json!({"prompt":"x"})),
            &plan,
        )
        .unwrap();
        assert_eq!(request.first_frame_id, Some(start));
        assert_eq!(request.last_frame_id, Some(end));
    }

    #[test]
    fn tool_arguments_are_strict() {
        assert!(serde_json::from_value::<ImageArgs>(json!({"prompt":"x","secret":1})).is_err());
        let args = video_args(json!({"prompt":"x","material_ids":["a"],"material_use":"frames"}));
        assert_eq!(args.material_use, materials::Use::Frames);
    }

    #[test]
    fn defaults_are_bounded() {
        let mut defaults = MediaDefaults {
            hints: vec!["image".into()],
            ..Default::default()
        };
        assert!(defaults.validate().is_ok());
        defaults.hints.push("music".into());
        assert!(defaults.validate().is_err());
        let parsed: Result<MediaDefaults, _> =
            serde_json::from_value(json!({"image":{"model":"x","unknown":1}}));
        assert!(parsed.is_err());
    }

    #[test]
    fn costs_include_the_svg_writer_and_native_image_usage() {
        let mut image = image_model("openai/gpt-image-2.6-flare");
        let caps = image.image.as_mut().unwrap();
        caps.per_image_price = None;
        caps.token_pricing = Some(crate::services::assistant::catalog::ImageTokenPricing {
            input: Some("5".into()),
            input_image: Some("8".into()),
            output_image: "30".into(),
        });
        image.input_price_per_million = Some("1.5".into());
        image.output_price_per_million = Some("7.5".into());
        let mut writer = model("openai/gpt-6.1-sol", Kind::Chat);
        writer.input_price_per_million = Some("2".into());
        writer.output_price_per_million = Some("10".into());
        let svg = ImageRequest {
            output_format: Some("svg".into()),
            ..Default::default()
        };
        let usage = json!({"input_tokens":10,"output_tokens":1000,"svg_usage":{"input_tokens":100,"output_tokens":200}});
        let cost = super::super::media::request_cost;
        assert_eq!(
            cost(&image, &svg, &usage, Some(&writer))
                .unwrap()
                .normalize()
                .to_string(),
            "0.03225"
        );
        assert!(cost(&image, &svg, &usage, None).is_none());
        let native = json!({"promptTokenCount":100,"candidatesTokenCount":1100,"thoughtsTokenCount":100,
            "candidatesTokensDetails":[{"modality":"IMAGE","tokenCount":1000}]});
        assert_eq!(
            cost(&image, &ImageRequest::default(), &native, None)
                .unwrap()
                .normalize()
                .to_string(),
            "0.03165"
        );
    }

    #[test]
    fn qwen_limits_batches_to_six() {
        for id in ["qwen/qwen-image-3.0", "qwen/qwen-image-3.0-pro"] {
            let model = image_model(id);
            let mut args = image_args("a cat");
            args.n = Some(6);
            assert!(image_request(&model, None, &args, 0).is_ok());
            args.n = Some(7);
            assert!(image_request(&model, None, &args, 0).is_err());
        }
    }

    #[test]
    fn tools_allow_choices_on_an_explicitly_named_model() {
        let mut image = image_model("a");
        let caps = image.image.as_mut().unwrap();
        caps.resolutions = vec!["1K".into()];
        caps.n = false;
        let mut other = image_model("b");
        let caps = other.image.as_mut().unwrap();
        caps.resolutions = vec!["4K".into()];
        caps.qualities.push("max".into());
        caps.sizes.push("2048x2048".into());
        let mut video = video_model("v2");
        let caps = video.video.as_mut().unwrap();
        caps.resolutions.push("4k".into());
        caps.max_duration = Some(45);
        let params = run_params(
            &[image, other, video_model("v"), video],
            &MediaDefaults::default(),
            false,
        );
        let img = &params["image"];
        assert_eq!(img["choices"]["resolutions"], json!(["1K", "4K"]));
        assert_eq!(img["choices"]["several"], true);
        assert!(img["choices"]["qualities"]
            .as_array()
            .unwrap()
            .contains(&json!("max")));
        assert_eq!(img["sizes"], json!(["1024x1024", "1536x1024"]));
        assert_eq!(params["video"]["maxDuration"], 45);
        assert!(params["video"]["resolutions"]
            .as_array()
            .unwrap()
            .contains(&json!("4k")));
    }

    #[test]
    fn run_params_name_the_default_model_and_its_choices() {
        let models = vec![image_model("a"), image_model("b"), video_model("v")];
        let defaults = MediaDefaults {
            image: Some(ImageDefaults {
                model: Some("b".into()),
                ..Default::default()
            }),
            hints: vec!["video".into()],
            ..Default::default()
        };
        let params = run_params(&models, &defaults, false);
        assert_eq!(params["image"]["model"], "b");
        assert_eq!(params["image"]["models"], json!(["a", "b"]));
        assert_eq!(params["video"]["model"], "v");
        assert!(params.get("speech").is_none());
        assert_eq!(params["hints"], json!(["video"]));
    }
}
