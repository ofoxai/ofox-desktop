//! 模型列表获取服务
//!
//! 通过 OpenAI 兼容的 GET /v1/models 端点获取供应商可用模型列表。
//! 主要面向第三方聚合站（硅基流动、OpenRouter 等）。

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use once_cell::sync::Lazy;

use crate::app_config::BindableTool;

/// 获取到的模型信息
///
/// `pricing_prompt` 是上游 `pricing.prompt`（per-token 输入价，字符串如
/// "0.000001"；免费模型为 "0"）。保留目录的原始精度。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchedModel {
    pub id: String,
    pub name: Option<String>,
    pub owned_by: Option<String>,
    pub pricing_prompt: Option<String>,
    pub created_at: Option<u64>,
    pub is_deprecated: Option<bool>,
    /// 上游 `supported_endpoints`——形如 `["/v1/chat/completions", "/v1/responses"]`。
    /// 前端按需过滤（例如 Codex 只能选带 `/v1/responses` 的模型）。上游未返
    /// 该字段（老 catalog / gemini 端点）时为 `None`；调用方按"未知则不过滤"
    /// 处理，避免安全降级把合法模型也砍掉。
    pub supported_endpoints: Option<Vec<String>>,
    pub supported_parameters: Option<Vec<String>>,
    pub input_modalities: Option<Vec<String>>,
    pub output_modalities: Option<Vec<String>>,
}

/// OpenAI 兼容的 /v1/models 响应格式
#[derive(Debug, Deserialize)]
struct ModelsResponse {
    data: Option<Vec<ModelEntry>>,
}

#[derive(Debug, Deserialize)]
struct ModelEntry {
    id: String,
    #[serde(default)]
    name: Option<String>,
    owned_by: Option<String>,
    pricing: Option<ModelPricing>,
    #[serde(default)]
    created: Option<serde_json::Value>,
    #[serde(default)]
    created_at: Option<serde_json::Value>,
    #[serde(default)]
    is_deprecated: Option<bool>,
    #[serde(default)]
    supported_endpoints: Option<Vec<String>>,
    #[serde(default)]
    supported_parameters: Option<Vec<String>>,
    #[serde(default)]
    architecture: Option<ModelArchitecture>,
}

impl From<ModelEntry> for FetchedModel {
    fn from(model: ModelEntry) -> Self {
        Self {
            id: model.id,
            name: model.name,
            owned_by: model.owned_by,
            pricing_prompt: model.pricing.and_then(|price| price.prompt),
            created_at: catalog_timestamp(model.created.as_ref())
                .or_else(|| catalog_timestamp(model.created_at.as_ref())),
            is_deprecated: model.is_deprecated,
            supported_endpoints: model.supported_endpoints,
            supported_parameters: model.supported_parameters,
            input_modalities: model
                .architecture
                .as_ref()
                .and_then(|a| a.input_modalities.clone()),
            output_modalities: model.architecture.and_then(|a| a.output_modalities),
        }
    }
}

#[derive(Debug, Deserialize)]
struct ModelArchitecture {
    #[serde(default)]
    input_modalities: Option<Vec<String>>,
    #[serde(default)]
    output_modalities: Option<Vec<String>>,
}

/// 上游 model 条目里的 pricing 子对象。只挑 `prompt` 字段——其余如
/// completion / cache / web_search 现阶段用不到，让 serde 忽略以避免
/// schema 漂移破坏反序列化。
#[derive(Debug, Deserialize)]
struct ModelPricing {
    prompt: Option<String>,
}

fn catalog_timestamp(value: Option<&serde_json::Value>) -> Option<u64> {
    let value = value?;
    value.as_u64().or_else(|| {
        let text = value.as_str()?;
        text.parse().ok().or_else(|| {
            chrono::DateTime::parse_from_rfc3339(text)
                .ok()
                .and_then(|date| u64::try_from(date.timestamp()).ok())
        })
    })
}

/// Gemini 原生的 models 响应格式
#[derive(Debug, Deserialize)]
struct GeminiModelsResponse {
    models: Option<Vec<GeminiModelEntry>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GeminiModelEntry {
    /// 格式: "models/provider/model-name"，例如 `models/google/gemini-2.5-pro`
    name: String,
    owned_by: Option<String>,
    #[serde(default)]
    pricing: Option<ModelPricing>,
    #[serde(default)]
    created: Option<serde_json::Value>,
    #[serde(default, alias = "created_at")]
    created_at: Option<serde_json::Value>,
    #[serde(default)]
    is_deprecated: Option<bool>,
    #[serde(default)]
    supported_parameters: Option<Vec<String>>,
    #[serde(default)]
    architecture: Option<ModelArchitecture>,
    /// Gemini catalog 端点当前不返 supported_endpoints，保留字段以便未来
    /// 上游对齐；serde(default) 让缺字段时安静降级为 None。
    #[serde(default, rename = "supportedEndpoints")]
    supported_endpoints: Option<Vec<String>>,
}

const FETCH_TIMEOUT_SECS: u64 = 15;
const CATALOG_FRESH_FOR: Duration = Duration::from_secs(10 * 60);
const CATALOG_STALE_FOR: Duration = Duration::from_secs(24 * 60 * 60);

struct CatalogCacheEntry {
    fetched_at: Instant,
    models: Vec<FetchedModel>,
}

static CATALOG_CACHE: Lazy<Mutex<HashMap<String, CatalogCacheEntry>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));

/// A stale catalog can still guide a stream probe, but a model absent from it
/// must not be reported as incompatible.
pub struct OfoxCatalog {
    pub models: Vec<FetchedModel>,
    pub stale: bool,
}

fn cached_catalog(url: &str, max_age: Duration) -> Option<OfoxCatalog> {
    cached_catalog_at(url, max_age, Instant::now())
}

/// 最近拉到的 Anthropic 模型目录里的 id（一天以内的）；没拉过返回空。给写工具配置
/// 这种只能同步读、又不该为此发请求的地方用——先 `fetch_ofox_models("anthropic")`
/// 把它拉进来。
pub fn cached_ofox_anthropic_model_ids() -> Vec<String> {
    cached_catalog(&ofox_anthropic_models_url(), CATALOG_STALE_FOR)
        .map(|catalog| catalog.models.into_iter().map(|model| model.id).collect())
        .unwrap_or_default()
}

/// 测试用：把 Anthropic 模型目录换成这些 id；空的就清掉缓存。
#[cfg(test)]
pub fn seed_ofox_anthropic_model_ids(ids: &[&str]) {
    if ids.is_empty() {
        if let Ok(mut cache) = CATALOG_CACHE.lock() {
            cache.remove(&ofox_anthropic_models_url());
        }
        return;
    }
    let models: Vec<FetchedModel> = ids
        .iter()
        .map(|id| FetchedModel {
            id: id.to_string(),
            name: None,
            owned_by: None,
            pricing_prompt: None,
            created_at: None,
            is_deprecated: None,
            supported_endpoints: None,
            supported_parameters: None,
            input_modalities: None,
            output_modalities: None,
        })
        .collect();
    save_catalog(ofox_anthropic_models_url(), &models);
}

fn cached_catalog_at(url: &str, max_age: Duration, now: Instant) -> Option<OfoxCatalog> {
    let cache = CATALOG_CACHE.lock().ok()?;
    let entry = cache.get(url)?;
    let age = now.saturating_duration_since(entry.fetched_at);
    (age <= max_age).then(|| OfoxCatalog {
        models: entry.models.clone(),
        stale: age > CATALOG_FRESH_FOR,
    })
}

fn save_catalog(url: String, models: &[FetchedModel]) {
    if let Ok(mut cache) = CATALOG_CACHE.lock() {
        cache.insert(
            url,
            CatalogCacheEntry {
                fetched_at: Instant::now(),
                models: models.to_vec(),
            },
        );
    }
}

/// 过滤非聊天模型（embedding、图片生成、TTS 等）
fn is_chat_model(id: &str) -> bool {
    let lower = id.to_lowercase();
    // 排除 embedding 模型（如 text-embedding-v4、text-embedding-3-large）
    if lower.contains("embedding") {
        return false;
    }
    // 排除图片生成模型（如 gpt-image-1.5、gemini-2.5-flash-image）
    if lower.contains("gpt-image") || lower.ends_with("-image") || lower.contains("-image-") {
        return false;
    }
    // 排除语音/审核模型
    if lower.contains("tts")
        || lower.contains("dall-e")
        || lower.contains("whisper")
        || lower.contains("moderation")
        || [
            "seedance",
            "seedream",
            "nano-banana",
            "imagen-",
            "veo-",
            "hailuo",
            "happyhorse",
            "mai-image",
        ]
        .iter()
        .any(|family| lower.contains(family))
    {
        return false;
    }
    true
}

fn is_conversation_model(model: &FetchedModel) -> bool {
    !model.id.is_empty()
        && is_chat_model(&model.id)
        && model
            .output_modalities
            .as_ref()
            .is_none_or(|outputs| outputs.iter().any(|output| output == "text"))
        && model.supported_endpoints.as_ref().is_none_or(|endpoints| {
            endpoints.iter().any(|endpoint| {
                matches!(
                    endpoint.as_str(),
                    "/v1/chat/completions"
                        | "/v1/responses"
                        | "/anthropic/v1/messages"
                        | "/gemini/v1beta/models"
                )
            })
        })
}

/// Use the native protocol catalog as the authority for available models.
/// Its entries can lack release dates and capabilities present in the public catalog.
pub(crate) async fn fetch_binding_catalog(
    tool: BindableTool,
    access_token: Option<&str>,
) -> Result<OfoxCatalog, String> {
    let apex = crate::ofox_apex::current_apex();
    let protocol = crate::model_compat::tool_protocol(tool);
    let base = crate::ofox_apex::models_catalog_base_for(apex).ok_or("Unknown OFox region")?;
    if protocol == "openai" {
        return fetch_catalog_from(protocol, format!("{base}/v1/models"), access_token, false)
            .await;
    }
    let path = if protocol == "gemini" {
        "/gemini/v1beta/models"
    } else {
        "/anthropic/v1/models"
    };
    let (native, public) = tokio::join!(
        fetch_catalog_from(protocol, format!("{base}{path}"), access_token, false),
        public_openai_catalog_at(apex),
    );
    let mut native = native?;
    if let Ok(public) = public {
        enrich_native_catalog(&mut native.models, &public.models);
    }
    Ok(native)
}

fn enrich_native_catalog(native: &mut [FetchedModel], public: &[FetchedModel]) {
    for model in native {
        let Some(metadata) = public.iter().find(|row| {
            row.id == model.id || row.id.split_once('/').is_some_and(|(_, id)| id == model.id)
        }) else {
            continue;
        };
        model.created_at = model.created_at.or(metadata.created_at);
        model.is_deprecated = model.is_deprecated.or(metadata.is_deprecated);
        if model.output_modalities.is_none() {
            model.output_modalities = metadata.output_modalities.clone();
        }
        if model.supported_parameters.is_none() {
            model.supported_parameters = metadata.supported_parameters.clone();
        }
    }
}

pub(crate) fn preferred_binding_model(
    tool: BindableTool,
    models: &[FetchedModel],
) -> Option<&FetchedModel> {
    use BindableTool::*;
    let preferred_vendor = match tool {
        Claude | ClaudeDesktop => Some("anthropic/"),
        Codex | Copilot => Some("openai/"),
        Gemini | Agy | AntigravityApp => Some("google/"),
        Dsh => Some("deepseek/"),
        Grok => Some("x-ai/"),
        Mcode => Some("minimax/"),
        Kimi => Some("moonshotai/"),
        _ => None,
    };
    let openai = crate::model_compat::tool_protocol(tool) == "openai";
    let native_family = match tool {
        Claude | ClaudeDesktop => Some("claude-"),
        Gemini | Agy | AntigravityApp => Some("gemini-"),
        _ => None,
    };
    let preferred = |m: &FetchedModel| {
        preferred_vendor.is_some_and(|vendor| m.id.starts_with(vendor))
            || native_family.is_some_and(|prefix| m.id.starts_with(prefix))
    };
    let price = |m: &FetchedModel| {
        m.pricing_prompt
            .as_deref()
            .and_then(|price| price.parse::<f64>().ok())
            .filter(|price| price.is_finite() && *price >= 0.0)
            .unwrap_or(f64::INFINITY)
    };
    models
        .iter()
        .filter(|model| {
            if !is_conversation_model(model)
                || model.is_deprecated == Some(true)
                || crate::model_compat::protocols_for(tool, model).is_err()
            {
                return false;
            }
            // The generic catalog lists non-agent routes and requires complete
            // text and tool-call metadata. Native Anthropic/Gemini can be sparse.
            let supports_tools = model.supported_parameters.as_ref().map(|parameters| {
                parameters
                    .iter()
                    .any(|p| matches!(p.as_str(), "tools" | "tool_choice"))
            });
            if openai {
                model.output_modalities.is_some()
                    && model.supported_endpoints.is_some()
                    && supports_tools == Some(true)
            } else {
                supports_tools != Some(false)
                    && preferred(model)
                    && (tool != ClaudeDesktop
                        || crate::native_tools::model_api(tool, model).is_ok())
            }
        })
        .min_by(|a, b| {
            preferred(b)
                .cmp(&preferred(a))
                .then_with(|| b.created_at.cmp(&a.created_at))
                .then_with(|| price(a).total_cmp(&price(b)))
                .then_with(|| a.id.cmp(&b.id))
        })
}

/// Ofox 各协议的模型列表端点。base 锁定到
/// [`crate::ofox_apex::models_catalog_base`]——**始终走线上**，
/// 不跟随 `OFOX_USE_LOCAL`，但仍遵守 apex 切换（ofox.ai / ofox.io）。
///
/// 为什么不沿用 [`crate::ofox_apex::gateway_base`]：本地 ofox-gateway 的
/// traefik 配置里 `ofox-api-router` 只抢 `/v1/models`，`/anthropic/v1/models`
/// 和 `/gemini/v1beta/models` 会落到 LLM 父路由 → gemini/anthropic 插件
/// default 分支 → 404。生产环境由 MSE 网关单独路由直转 ofox-core，避开了
/// traefik。dev 环境要么得自己改 4 份 configmap、要么让插件实现 list 端点，
/// 都比"列模型锁线上"重。模型 catalog 是只读跨地区共享的，没有 dev/prod
/// 数据差异，锁线上副作用最小。
fn ofox_openai_models_url() -> String {
    format!("{}/v1/models", crate::ofox_apex::models_catalog_base())
}

fn ofox_anthropic_models_url() -> String {
    format!(
        "{}/anthropic/v1/models",
        crate::ofox_apex::models_catalog_base()
    )
}

fn ofox_gemini_models_url() -> String {
    format!(
        "{}/gemini/v1beta/models",
        crate::ofox_apex::models_catalog_base()
    )
}

/// 从 Ofox 获取可用模型列表
///
/// 端点选择（对应 `https://ofox.ai/zh/docs/api/<protocol>/models`）：
/// - "openai":    GET /v1/models             —— OpenAI 兼容 data[] 格式
/// - "anthropic": GET /anthropic/v1/models   —— 同 data[] 格式
/// - "gemini":    GET /gemini/v1beta/models  —— models[] 原生格式，需把
///   `name = "models/provider/id"` 还原成 `provider/id`
///
/// Catalog requests are anonymous first. Some gateways require OAuth for
/// particular paths, so a 401/403 is retried once with the session token.
/// Cached entries are keyed by the resolved URL, keeping .ai and .io apart.
pub async fn fetch_ofox_models(
    protocol: &str,
    access_token: Option<&str>,
) -> Result<Vec<FetchedModel>, String> {
    fetch_ofox_catalog(protocol, access_token, false)
        .await
        .map(|catalog| catalog.models)
}

pub async fn refresh_ofox_models(
    protocol: &str,
    access_token: Option<&str>,
) -> Result<Vec<FetchedModel>, String> {
    fetch_ofox_catalog(protocol, access_token, true)
        .await
        .map(|catalog| catalog.models)
}

pub async fn fetch_ofox_catalog(
    protocol: &str,
    access_token: Option<&str>,
    force_refresh: bool,
) -> Result<OfoxCatalog, String> {
    let url = match protocol {
        "openai" => ofox_openai_models_url(),
        "anthropic" => ofox_anthropic_models_url(),
        "gemini" => ofox_gemini_models_url(),
        _ => return Err(format!("Unsupported protocol: {protocol}")),
    };
    fetch_catalog_from(protocol, url, access_token, force_refresh).await
}

pub(crate) async fn public_openai_catalog_at(apex: &str) -> Result<OfoxCatalog, String> {
    let base = crate::ofox_apex::models_catalog_base_for(apex).ok_or("Unknown OFox region")?;
    fetch_catalog_from("openai", format!("{base}/v1/models"), None, false).await
}

async fn fetch_catalog_from(
    protocol: &str,
    url: String,
    access_token: Option<&str>,
    force_refresh: bool,
) -> Result<OfoxCatalog, String> {
    if !force_refresh {
        if let Some(catalog) = cached_catalog(&url, CATALOG_FRESH_FOR) {
            return Ok(catalog);
        }
    }

    let client = crate::proxy::http_client::get();
    match fetch_ofox_models_uncached(&client, protocol, &url, access_token).await {
        Ok(models) => {
            save_catalog(url, &models);
            Ok(OfoxCatalog {
                models,
                stale: false,
            })
        }
        Err(error) if !force_refresh => {
            if let Some(catalog) = cached_catalog(&url, CATALOG_STALE_FOR) {
                log::warn!("Ofox model catalog request failed; using recent cache: {error}");
                Ok(catalog)
            } else {
                Err(error)
            }
        }
        Err(error) => Err(error),
    }
}

fn request_error(error: reqwest::Error) -> String {
    if error.is_timeout() {
        "模型目录请求超时".into()
    } else if error.is_connect() {
        "无法连接模型目录服务器".into()
    } else {
        "模型目录请求失败".into()
    }
}

async fn request_ofox_catalog(
    client: &reqwest::Client,
    url: &str,
    access_token: Option<&str>,
) -> Result<reqwest::Response, String> {
    let mut response = client
        .get(url)
        .timeout(Duration::from_secs(FETCH_TIMEOUT_SECS))
        .send()
        .await
        .map_err(request_error)?;
    if matches!(response.status().as_u16(), 401 | 403) {
        if let Some(token) = access_token.filter(|token| !token.is_empty()) {
            response = client
                .get(url)
                .bearer_auth(token)
                .timeout(Duration::from_secs(FETCH_TIMEOUT_SECS))
                .send()
                .await
                .map_err(request_error)?;
        }
    }
    if !response.status().is_success() {
        return Err(format!("模型目录返回 HTTP {}", response.status().as_u16()));
    }
    Ok(response)
}

async fn fetch_ofox_models_uncached(
    client: &reqwest::Client,
    protocol: &str,
    url: &str,
    access_token: Option<&str>,
) -> Result<Vec<FetchedModel>, String> {
    let response = request_ofox_catalog(client, url, access_token).await?;
    match protocol {
        "openai" | "anthropic" => {
            let resp: ModelsResponse = response
                .json()
                .await
                .map_err(|_| "模型目录响应格式错误".to_string())?;

            let mut models: Vec<FetchedModel> = resp
                .data
                .ok_or_else(|| "模型目录响应缺少模型列表".to_string())?
                .into_iter()
                .map(FetchedModel::from)
                .filter(is_conversation_model)
                .collect();

            models.sort_by(|a, b| a.id.cmp(&b.id));
            Ok(models)
        }
        "gemini" => {
            let resp: GeminiModelsResponse = response
                .json()
                .await
                .map_err(|_| "模型目录响应格式错误".to_string())?;

            let mut models: Vec<FetchedModel> = resp
                .models
                .ok_or_else(|| "模型目录响应缺少模型列表".to_string())?
                .into_iter()
                .map(|m| {
                    // `name` 形如 `models/google/gemini-2.5-pro`，去掉 "models/" 前缀
                    // 后得到 `google/gemini-2.5-pro`，跟 openai 协议下的 vendor/id
                    // 格式一致——前端选择器统一按这个形态展示。
                    let id = m
                        .name
                        .strip_prefix("models/")
                        .unwrap_or(&m.name)
                        .to_string();
                    FetchedModel {
                        id,
                        name: None,
                        owned_by: m.owned_by,
                        pricing_prompt: m.pricing.and_then(|p| p.prompt),
                        created_at: catalog_timestamp(m.created.as_ref())
                            .or_else(|| catalog_timestamp(m.created_at.as_ref())),
                        is_deprecated: m.is_deprecated,
                        supported_endpoints: m.supported_endpoints,
                        supported_parameters: m.supported_parameters,
                        input_modalities: m
                            .architecture
                            .as_ref()
                            .and_then(|a| a.input_modalities.clone()),
                        output_modalities: m.architecture.and_then(|a| a.output_modalities),
                    }
                })
                .filter(is_conversation_model)
                .collect();

            models.sort_by(|a, b| a.id.cmp(&b.id));
            Ok(models)
        }
        _ => Err(format!("Unsupported protocol: {protocol}")),
    }
}

/// 获取供应商的可用模型列表
///
/// 使用 OpenAI 兼容的 GET /v1/models 端点。
pub async fn fetch_models(
    base_url: &str,
    api_key: &str,
    is_full_url: bool,
) -> Result<Vec<FetchedModel>, String> {
    if api_key.is_empty() {
        return Err("API Key is required to fetch models".to_string());
    }

    let models_url = build_models_url(base_url, is_full_url)?;
    let client = crate::proxy::http_client::get();

    let response = client
        .get(&models_url)
        .header("Authorization", format!("Bearer {api_key}"))
        .timeout(Duration::from_secs(FETCH_TIMEOUT_SECS))
        .send()
        .await
        .map_err(|e| format!("Request failed: {e}"))?;

    let status = response.status();
    if !status.is_success() {
        let body = response.text().await.unwrap_or_default();
        return Err(format!("HTTP {status}: {body}"));
    }

    let resp: ModelsResponse = response
        .json()
        .await
        .map_err(|e| format!("Failed to parse response: {e}"))?;

    let mut models: Vec<FetchedModel> = resp
        .data
        .unwrap_or_default()
        .into_iter()
        .map(FetchedModel::from)
        .collect();

    models.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(models)
}

/// 构造 /v1/models 的完整 URL
fn build_models_url(base_url: &str, is_full_url: bool) -> Result<String, String> {
    let trimmed = base_url.trim().trim_end_matches('/');

    if trimmed.is_empty() {
        return Err("Base URL is empty".to_string());
    }

    if is_full_url {
        // 尝试从完整端点 URL 推导 API 根路径
        // 例如: https://proxy.example.com/v1/chat/completions → https://proxy.example.com/v1/models
        if let Some(idx) = trimmed.find("/v1/") {
            return Ok(format!("{}/v1/models", &trimmed[..idx]));
        }
        // 如果没有 /v1/ 路径，直接去掉最后一段路径
        if let Some(idx) = trimmed.rfind('/') {
            let root = &trimmed[..idx];
            if root.contains("://") && root.len() > root.find("://").unwrap() + 3 {
                return Ok(format!("{root}/v1/models"));
            }
        }
        return Err("Cannot derive models endpoint from full URL".to_string());
    }

    // 常规情况: base_url 是 API 根路径
    // 如果已经包含 /v1 路径，直接追加 /models
    if trimmed.ends_with("/v1") {
        return Ok(format!("{trimmed}/models"));
    }

    Ok(format!("{trimmed}/v1/models"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_model(id: &str) -> FetchedModel {
        FetchedModel {
            id: id.into(),
            name: None,
            owned_by: None,
            pricing_prompt: None,
            created_at: None,
            is_deprecated: None,
            supported_endpoints: None,
            supported_parameters: None,
            input_modalities: None,
            output_modalities: None,
        }
    }

    fn conversation(id: &str, released: u64, endpoints: &[&str]) -> FetchedModel {
        let mut model = sample_model(id);
        model.created_at = Some(released);
        model.supported_endpoints = Some(
            endpoints
                .iter()
                .map(|endpoint| (*endpoint).into())
                .collect(),
        );
        model.supported_parameters = Some(vec!["tools".into()]);
        model.input_modalities = Some(vec!["text".into(), "image".into()]);
        model.output_modalities = Some(vec!["text".into()]);
        model
    }

    #[test]
    fn defaults_follow_each_agents_protocol_and_model_family() {
        use BindableTool::*;
        let chat = "/v1/chat/completions";
        let responses = "/v1/responses";
        let messages = "/anthropic/v1/messages";
        let gemini = "/gemini/v1beta/models";
        let catalog = [
            conversation("qwen/qwen-flash", 100, &[chat]),
            conversation("openai/gpt-6.2-sol", 400, &[chat, responses]),
            conversation("openai/next-responses", 450, &[responses]),
            conversation("x-ai/grok-4.7", 300, &[chat, responses]),
            conversation("deepseek/deepseek-v4.1-flash-1017", 350, &[chat]),
            conversation("moonshotai/kimi-k3.1-pro", 360, &[chat]),
            conversation("minimax/minimax-m4", 500, &[chat, responses]),
            conversation("anthropic/claude-haiku-5.5", 350, &[messages]),
            conversation("anthropic/claude-fable-5.2", 410, &[messages]),
            conversation("google/gemini-4-hydrogen", 420, &[gemini]),
        ];
        for (tool, expected) in [
            (Claude, "anthropic/claude-fable-5.2"),
            (ClaudeDesktop, "anthropic/claude-haiku-5.5"),
            (Codex, "openai/next-responses"),
            (Copilot, "openai/gpt-6.2-sol"),
            (Gemini, "google/gemini-4-hydrogen"),
            (Agy, "google/gemini-4-hydrogen"),
            (AntigravityApp, "google/gemini-4-hydrogen"),
            (Grok, "x-ai/grok-4.7"),
            (Dsh, "deepseek/deepseek-v4.1-flash-1017"),
            (Kimi, "moonshotai/kimi-k3.1-pro"),
            (Mcode, "minimax/minimax-m4"),
            (OpenCode, "minimax/minimax-m4"),
            (OpenClaw, "minimax/minimax-m4"),
            (Hermes, "minimax/minimax-m4"),
            (WorkBuddy, "minimax/minimax-m4"),
            (Pi, "minimax/minimax-m4"),
            (Omp, "minimax/minimax-m4"),
        ] {
            assert_eq!(
                preferred_binding_model(tool, &catalog).unwrap().id,
                expected,
                "{tool:?}"
            );
        }
    }

    #[test]
    fn latest_does_not_rank_media_transcription_or_deprecated_models() {
        let chat = "/v1/chat/completions";
        let valid = conversation("z-ai/glm-5.4", 1, &[chat]);
        let mut image = conversation("vendor/illustrator", 3, &[chat]);
        image.output_modalities = Some(vec!["image".into()]);
        let mut video = conversation("vendor/movie", 4, &["/v1/videos"]);
        video.output_modalities = Some(vec!["video".into()]);
        let transcription = conversation("vendor/scribe", 5, &["/v1/audio/transcriptions"]);
        let mut retired = conversation("vendor/retired", 6, &[chat]);
        retired.is_deprecated = Some(true);
        let mut no_tools = conversation("vendor/plain-text", 7, &[chat]);
        no_tools.supported_parameters = Some(vec![]);
        assert!(!is_conversation_model(&image));
        assert!(!is_conversation_model(&video));
        assert!(!is_conversation_model(&transcription));
        assert_eq!(
            preferred_binding_model(
                BindableTool::OpenClaw,
                &[image, video, transcription, retired, no_tools, valid]
            )
            .unwrap()
            .id,
            "z-ai/glm-5.4"
        );
    }

    #[test]
    fn native_anthropic_dates_rank_new_models_without_the_public_catalog() {
        let catalog: ModelsResponse = serde_json::from_str(r#"{"data":[
            {"id":"anthropic/claude-haiku-old","created_at":"2026-09-01T00:00:00Z","pricing":{"prompt":"0.000001"}},
            {"id":"anthropic/claude-sonnet-new","created_at":"2026-12-01T00:00:00Z","pricing":{"prompt":"0.000008"}}
        ]}"#).unwrap();
        let models: Vec<FetchedModel> = catalog
            .data
            .unwrap()
            .into_iter()
            .map(FetchedModel::from)
            .collect();
        assert_eq!(
            preferred_binding_model(BindableTool::Claude, &models)
                .unwrap()
                .id,
            "anthropic/claude-sonnet-new"
        );
    }

    #[test]
    fn sparse_gemini_catalog_inherits_release_order_without_changing_native_endpoints() {
        let gemini = "/gemini/v1beta/models";
        let mut native = [
            conversation("google/gemini-4-argon", 1, &[gemini]),
            conversation("gemini-4-hydrogen", 1, &[gemini]),
        ];
        for model in &mut native {
            model.created_at = None;
            model.output_modalities = None;
            model.supported_parameters = None;
        }
        let public = [
            conversation("google/gemini-4-argon", 10, &["/v1/chat/completions"]),
            conversation("google/gemini-4-hydrogen", 20, &["/v1/chat/completions"]),
        ];
        enrich_native_catalog(&mut native, &public);
        let selected = preferred_binding_model(BindableTool::Agy, &native).unwrap();
        assert_eq!(selected.id, "gemini-4-hydrogen");
        assert_eq!(selected.supported_endpoints.as_deref().unwrap(), [gemini]);
    }

    #[test]
    fn catalog_cache_is_partitioned_by_resolved_region_url() {
        let io_url = "test://api.ofox.io/v1/models";
        let ai_url = "test://api.ofox.ai/v1/models";
        save_catalog(io_url.into(), &[sample_model("io-model")]);
        assert_eq!(
            cached_catalog(io_url, CATALOG_FRESH_FOR).unwrap().models[0].id,
            "io-model"
        );
        assert!(cached_catalog(ai_url, CATALOG_FRESH_FOR).is_none());
    }

    #[test]
    fn stale_catalog_is_available_only_for_bounded_fallback() {
        let url = "test://stale-model-catalog";
        // Advance the observation time: a fresh Windows runner may not have
        // enough monotonic uptime to subtract a full stale-cache interval.
        let fetched_at = Instant::now();
        CATALOG_CACHE.lock().unwrap().insert(
            url.into(),
            CatalogCacheEntry {
                fetched_at,
                models: vec![sample_model("cached-model")],
            },
        );
        let stale_at = fetched_at + CATALOG_FRESH_FOR + Duration::from_secs(1);
        assert!(cached_catalog_at(url, CATALOG_FRESH_FOR, stale_at).is_none());
        assert!(
            cached_catalog_at(url, CATALOG_STALE_FOR, stale_at)
                .unwrap()
                .stale
        );
        let expired_at = fetched_at + CATALOG_STALE_FOR + Duration::from_secs(1);
        assert!(cached_catalog_at(url, CATALOG_STALE_FOR, expired_at).is_none());
    }

    #[tokio::test]
    async fn public_catalog_does_not_send_oauth_token() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/models"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": [{"id": "openai/gpt-6-luna"}]
            })))
            .expect(1)
            .mount(&server)
            .await;
        let url = format!("{}/v1/models", server.uri());
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let models = fetch_ofox_models_uncached(&client, "openai", &url, Some("secret-token"))
            .await
            .unwrap();
        assert_eq!(models[0].id, "openai/gpt-6-luna");
        let requests = server.received_requests().await.unwrap();
        assert!(!requests[0].headers.contains_key("authorization"));
    }

    #[tokio::test]
    async fn private_catalog_retries_once_with_oauth_token() {
        use wiremock::matchers::{header, method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/models"))
            .and(header("authorization", "Bearer session-token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": [{"id": "openai/gpt-6-luna"}]
            })))
            .with_priority(1)
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/models"))
            .respond_with(ResponseTemplate::new(401))
            .with_priority(2)
            .expect(1)
            .mount(&server)
            .await;
        let url = format!("{}/v1/models", server.uri());
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let models = fetch_ofox_models_uncached(&client, "openai", &url, Some("session-token"))
            .await
            .unwrap();
        assert_eq!(models[0].id, "openai/gpt-6-luna");
    }

    #[tokio::test]
    async fn malformed_catalog_is_not_treated_as_empty_compatible_catalog() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/models"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "unexpected": []
            })))
            .mount(&server)
            .await;
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let url = format!("{}/v1/models", server.uri());
        let error = fetch_ofox_models_uncached(&client, "openai", &url, None)
            .await
            .err()
            .unwrap();
        assert_eq!(error, "模型目录响应缺少模型列表");
    }

    #[test]
    fn test_build_models_url_basic() {
        assert_eq!(
            build_models_url("https://api.siliconflow.cn", false).unwrap(),
            "https://api.siliconflow.cn/v1/models"
        );
    }

    #[test]
    fn test_build_models_url_trailing_slash() {
        assert_eq!(
            build_models_url("https://api.example.com/", false).unwrap(),
            "https://api.example.com/v1/models"
        );
    }

    #[test]
    fn test_build_models_url_with_v1() {
        assert_eq!(
            build_models_url("https://api.example.com/v1", false).unwrap(),
            "https://api.example.com/v1/models"
        );
    }

    #[test]
    fn test_build_models_url_full_url() {
        assert_eq!(
            build_models_url("https://proxy.example.com/v1/chat/completions", true).unwrap(),
            "https://proxy.example.com/v1/models"
        );
    }

    #[test]
    fn test_build_models_url_empty() {
        assert!(build_models_url("", false).is_err());
    }

    #[test]
    fn test_parse_response() {
        let json = r#"{"object":"list","data":[{"id":"gpt-4","object":"model","owned_by":"openai"},{"id":"claude-3-sonnet","object":"model","owned_by":"anthropic"}]}"#;
        let resp: ModelsResponse = serde_json::from_str(json).unwrap();
        let data = resp.data.unwrap();
        assert_eq!(data.len(), 2);
        assert_eq!(data[0].id, "gpt-4");
        assert_eq!(data[0].owned_by.as_deref(), Some("openai"));
        assert_eq!(data[1].id, "claude-3-sonnet");
    }

    #[test]
    fn test_parse_response_no_owned_by() {
        let json = r#"{"object":"list","data":[{"id":"my-model","object":"model"}]}"#;
        let resp: ModelsResponse = serde_json::from_str(json).unwrap();
        let data = resp.data.unwrap();
        assert_eq!(data[0].id, "my-model");
        assert!(data[0].owned_by.is_none());
    }

    #[test]
    fn test_parse_response_empty_data() {
        let json = r#"{"object":"list","data":[]}"#;
        let resp: ModelsResponse = serde_json::from_str(json).unwrap();
        assert!(resp.data.unwrap().is_empty());
    }

    #[test]
    fn test_parse_gemini_response() {
        let json = r#"{"models":[{"name":"models/google/gemini-3.1-pro","displayName":"Gemini 3.1 Pro","ownedBy":"google"}]}"#;
        let resp: GeminiModelsResponse = serde_json::from_str(json).unwrap();
        let data = resp.models.unwrap();
        assert_eq!(data.len(), 1);
        assert_eq!(data[0].name, "models/google/gemini-3.1-pro");
        assert_eq!(data[0].owned_by.as_deref(), Some("google"));
    }

    #[test]
    fn test_gemini_model_name_strip_prefix() {
        let name = "models/google/gemini-3.1-pro";
        let id = name.strip_prefix("models/").unwrap_or(name);
        assert_eq!(id, "google/gemini-3.1-pro");
    }

    #[test]
    fn test_parse_response_with_pricing() {
        // 真实 OfoxAI /v1/models 响应的精简形态——保留 pricing.prompt 是因为
        // 前端用它来挑「最便宜但不免费」的默认 model；其余字段被 serde 默认忽略。
        let json = r#"{"object":"list","data":[
            {"id":"anthropic/claude-haiku-4.5","object":"model","owned_by":"bedrock","pricing":{"prompt":"0.000001","completion":"0.000005"}},
            {"id":"anthropic/claude-opus-4.5","object":"model","owned_by":"bedrock","pricing":{"prompt":"0.000005","completion":"0.000025"}}
        ]}"#;
        let resp: ModelsResponse = serde_json::from_str(json).unwrap();
        let data = resp.data.unwrap();
        assert_eq!(
            data[0].pricing.as_ref().and_then(|p| p.prompt.as_deref()),
            Some("0.000001")
        );
        assert_eq!(
            data[1].pricing.as_ref().and_then(|p| p.prompt.as_deref()),
            Some("0.000005")
        );
    }

    #[test]
    fn test_parse_response_pricing_absent() {
        // 没有 pricing 字段时不应该报错——只是 pricing_prompt = None。
        let json = r#"{"object":"list","data":[{"id":"my-model","object":"model"}]}"#;
        let resp: ModelsResponse = serde_json::from_str(json).unwrap();
        assert!(resp.data.unwrap()[0].pricing.is_none());
    }
}
