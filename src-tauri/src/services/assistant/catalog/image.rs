//! /v1/models often lists a parameter without its values. Prefer enumerations
//! from the current region. Only fill gaps for documented model IDs.
//! https://ofox.ai/docs/develop/models/{nano-banana,gpt-image,seedream,qwen-image,mai-image}
use super::{
    endpoint_path, million, strings, unit_price, ImageCapabilities, ImageSizeLimits,
    ImageTokenPricing,
};
use serde_json::Value;

const STANDARD: &[&str] = &["1024x1024", "1536x1024", "1024x1536"];
const RASTER: &[&str] = &["png", "jpeg", "webp"];
const RATIOS: &[&str] = &[
    "1:1", "16:9", "9:16", "4:3", "3:4", "3:2", "2:3", "4:5", "5:4", "21:9", "1:4", "4:1", "1:8",
    "8:1",
];

pub(super) fn image_capabilities(item: &Value, endpoints: &[String]) -> ImageCapabilities {
    let serves = |path: &str| endpoints.iter().any(|e| endpoint_path(e) == path);
    let attributes = &item["image_attributes"];
    let params = strings(&attributes["supported_params"])
        .or_else(|| strings(&item["supported_parameters"]))
        .unwrap_or_default();
    let has = |key: &str| params.iter().any(|p| p == key);
    let pricing = &item["pricing"];
    let list = |field: &str, fallback: &[&str]| {
        strings(&attributes[field])
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| fallback.iter().map(|v| v.to_string()).collect())
    };
    let mut sizes: &[&str] = &[];
    let mut qualities: &[&str] = &[];
    let mut formats: &[&str] = &[];
    let mut native_formats: &[&str] = &[];
    let mut complexities: &[&str] = &[];
    let mut resolutions: &[&str] = &[];
    let mut ratios: &[&str] = &[];
    let mut n = has("n");
    match item["id"].as_str().unwrap_or_default() {
        "openai/gpt-image-1.5" | "openai/gpt-image-2" => {
            if has("size") {
                sizes = STANDARD;
            }
            if has("quality") {
                qualities = &["auto", "low", "medium", "high"];
            }
            if has("output_format") {
                formats = RASTER;
            }
        }
        // Both series omit size, quality and output_format in supported_params.
        "openai/gpt-image-2.5-flare"
        | "openai/gpt-image-2.5-sunburst"
        | "openai/gpt-image-2.6-flare"
        | "openai/gpt-image-2.6-sunburst" => {
            sizes = &[
                "1024x1024",
                "1536x1024",
                "1024x1536",
                "1536x864",
                "864x1536",
                "2048x2048",
            ];
            qualities = &["auto", "low", "medium", "high", "xhigh", "max"];
            formats = RASTER;
            if item["id"]
                .as_str()
                .is_some_and(|id| id.starts_with("openai/gpt-image-2.6-"))
            {
                formats = &["png", "jpeg", "webp", "gif", "svg"];
                complexities = &["low", "medium", "high"];
            }
        }
        id @ ("google/gemini-2.5-flash-image"
        | "google/gemini-3-pro-image"
        | "google/gemini-3.1-flash-image"
        | "google/gemini-3.1-flash-lite-image"
        | "google/gemini-nano-banana-2.1"
        | "google/gemini-nano-banana-3") => {
            n = false;
            ratios = match id {
                "google/gemini-2.5-flash-image" | "google/gemini-3-pro-image" => &RATIOS[..10],
                _ => RATIOS,
            };
            resolutions = match id {
                "google/gemini-2.5-flash-image" => &[],
                "google/gemini-3.1-flash-lite-image" => &["1K"],
                "google/gemini-3.1-flash-image" => &["512", "1K", "2K", "4K"],
                _ => &["1K", "2K", "4K"],
            };
            native_formats = match id {
                "google/gemini-nano-banana-3" => &["jpeg", "png"],
                "google/gemini-3.1-flash-lite-image" => &["jpeg"],
                _ => &["png"],
            };
        }
        "microsoft/mai-image-2.6" | "microsoft/mai-image-2.6-flash" => {
            sizes = &["1024x1024", "1536x1024", "1024x1536", "1536x1536"];
            native_formats = &["png"];
        }
        "qwen/qwen-image-3.0" | "qwen/qwen-image-3.0-pro" => {
            sizes = &[
                "1024x1024",
                "1536x1024",
                "1024x1536",
                "2048x2048",
                "2560x1440",
                "1440x2560",
                "2560x2560",
            ];
            native_formats = &["png"];
        }
        "volcengine/doubao-seedream-5.0-pro" => {
            sizes = &["1k", "2k", "1280x720", "720x1280", "2560x1440", "1440x2560"];
            native_formats = &["jpeg"];
            n = false;
        }
        "volcengine/doubao-seedream-5.0-flash" | "volcengine/doubao-seedream-5.5" => {
            sizes = &["1K", "1.5K", "2K"];
            formats = &["png", "jpeg"];
            n = false;
        }
        _ => {}
    }
    // Never expose a format whose bytes we cannot safely handle.
    let output_formats: Vec<_> = list("output_formats", formats)
        .into_iter()
        .filter(|f| {
            RASTER.contains(&f.as_str())
                || matches!(f.as_str(), "gif" | "svg") && formats.contains(&f.as_str())
        })
        .collect();
    let custom_size = if strings(&attributes["sizes"]).is_some_and(|v| !v.is_empty()) {
        None
    } else {
        match item["id"].as_str().unwrap_or_default() {
            "openai/gpt-image-2" if !has("size") => None,
            "openai/gpt-image-2"
            | "openai/gpt-image-2.5-flare"
            | "openai/gpt-image-2.5-sunburst"
            | "openai/gpt-image-2.6-flare"
            | "openai/gpt-image-2.6-sunburst" => Some(ImageSizeLimits {
                min_pixels: 655_360,
                max_pixels: Some(3840 * 2160),
                max_side: Some(3840),
                step: 16,
                max_ratio: Some(3),
            }),
            "qwen/qwen-image-3.0" | "qwen/qwen-image-3.0-pro" => Some(ImageSizeLimits {
                min_pixels: 512 * 512,
                max_pixels: Some(2560 * 2560),
                max_side: None,
                step: 1,
                max_ratio: None,
            }),
            "volcengine/doubao-seedream-5.0-pro" => Some(ImageSizeLimits {
                min_pixels: 921_600,
                max_pixels: None,
                max_side: None,
                step: 1,
                max_ratio: None,
            }),
            _ => None,
        }
    };
    ImageCapabilities {
        custom_size,
        generations: serves("images/generations"),
        edits: serves("images/edits"),
        n,
        sizes: list("sizes", sizes),
        qualities: list("qualities", qualities),
        native_formats: if output_formats.is_empty() {
            native_formats.iter().map(|s| s.to_string()).collect()
        } else {
            vec![]
        },
        output_formats,
        resolutions: list("resolutions", resolutions),
        aspect_ratios: list("aspect_ratios", ratios),
        complexities: list("complexities", complexities),
        per_image_price: unit_price(&pricing["output_image_per_num"]),
        token_pricing: million(&pricing["output_image"]).map(|output_image| ImageTokenPricing {
            input: million(&pricing["prompt"]),
            input_image: million(&pricing["image"]),
            output_image,
        }),
    }
}
