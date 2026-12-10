//! Native configuration contracts for the additional Desktop bindings.
//! See the upstream CLI docs and CC Switch's direct configuration adapters.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::app_config::BindableTool::{self, *};
use crate::services::model_fetch::FetchedModel;

use super::common::{get, parse, path, plan, plan_from_text, read, FileRecord, Format, Record};

const PROVIDER: &str = "ofox-desktop";
const COPILOT_MODEL: &str = "default";
const CLAUDE_PROFILE: &str = "7f8ab401-1b57-4e39-a81a-20e8bac01979";
const CLAUDE_CONFIG: &str = "claude_desktop_config.json";
const CLAUDE_KEY: &str = "inferenceGatewayApiKey";
const CLAUDE_ROUTE_FIELDS: [&str; 3] = [
    "inferenceProvider",
    "inferenceGatewayBaseUrl",
    "inferenceGatewayAuthScheme",
];
const CLAUDE_UNVERIFIED: &str = "claude_desktop_credential_unverified";
pub(super) const AGY_MODEL_KEY: &str = "ofox-gemini";
const AGY_LABEL_PREFIX: &str = "OFox · ";
const AGY_MODEL_PATH: &[&str] = &["customModelsConfig", "customModels", AGY_MODEL_KEY];

pub(super) fn claude_sealed_key(path: &[String], value: Option<&Value>) -> bool {
    use base64::Engine;
    path == [CLAUDE_KEY]
        && value
            .and_then(Value::as_str)
            .and_then(|value| value.strip_prefix("__sealed__:v1:"))
            .filter(|sealed| (44..=65_536).contains(&sealed.len()))
            .and_then(|sealed| {
                base64::engine::general_purpose::STANDARD
                    .decode(sealed)
                    .ok()
            })
            .is_some_and(|sealed| sealed.len() >= 32)
}

pub(super) fn require_claude_credential(file: &FileRecord, doc: &Value) -> Result<(), String> {
    if file.owned.iter().any(|field| {
        field.path == [CLAUDE_KEY]
            && get(doc, &field.path).is_some_and(|value| Some(value) != field.written.as_ref())
    }) {
        return Err(CLAUDE_UNVERIFIED.into());
    }
    Ok(())
}

pub(super) fn set_claude_model(record: &Record, model_id: &str) -> Result<Record, String> {
    let mut record = record.clone();
    let target = primary_path(ClaudeDesktop, &record.directory)?;
    let file = record
        .files
        .iter_mut()
        .find(|file| file.path == target)
        .ok_or("The OFox Claude Desktop profile is missing")?;
    *file = plan(
        target,
        file.format,
        file.secret,
        vec![leaf(&["inferenceModels"], json!([{"name": model_id}]))],
        Some(file),
    )?;
    Ok(record)
}
type Change = (Vec<String>, Option<Value>, bool);

pub(super) const TOOLS: [BindableTool; 8] = [
    Grok,
    Mcode,
    Kimi,
    Omp,
    Copilot,
    ClaudeDesktop,
    Agy,
    AntigravityApp,
];

pub(super) fn is_extended(tool: &str) -> bool {
    TOOLS.iter().any(|candidate| candidate.as_str() == tool)
}

pub(super) fn directory(tool: BindableTool) -> Result<PathBuf, String> {
    let home = crate::config::get_home_dir();
    let dir = match tool {
        Grok => override_path(&["GROK_HOME"])?.unwrap_or_else(|| home.join(".grok")),
        Mcode => override_path(&["MINIMAX_DATA_DIR", "MAVIS_DATA_DIR"])?
            .unwrap_or_else(|| home.join(".minimax")),
        Kimi => match override_path(&["KIMI_CODE_HOME"])? {
            Some(dir) => dir,
            None => match override_path(&["KIMI_SHARE_DIR"])? {
                Some(dir) => dir,
                None if home
                    .join(".kimi/config.toml")
                    .try_exists()
                    .map_err(|_| "Cannot read Kimi configuration")?
                    && !home
                        .join(".kimi-code/config.toml")
                        .try_exists()
                        .map_err(|_| "Cannot read Kimi Code configuration")? =>
                {
                    home.join(".kimi")
                }
                None => home.join(".kimi-code"),
            },
        },
        Omp => {
            let dir =
                override_path(&["PI_CODING_AGENT_DIR"])?.unwrap_or_else(|| home.join(".omp/agent"));
            if dir == home.join(".pi/agent")
                || crate::native_tools::config_dir(Pi)
                    .is_ok_and(|pi| dir == pi && dir.join("models.json").exists())
                || home
                    .join(".pi/agent")
                    .canonicalize()
                    .ok()
                    .is_some_and(|pi| dir.canonicalize().ok().as_ref() == Some(&pi))
            {
                return Err("Oh My Pi and Pi share this directory. Set a separate Oh My Pi agent directory before binding.".into());
            }
            dir
        }
        Copilot => override_path(&["COPILOT_HOME"])?.unwrap_or_else(|| home.join(".copilot")),
        ClaudeDesktop => claude_dirs()?.1,
        Agy => crate::config::get_app_config_dir()
            .join("agy")
            .join("bound"),
        AntigravityApp => crate::config::get_app_config_dir().join("antigravity-app"),
        _ => return Err("Unsupported agent directory".into()),
    };
    Ok(dir)
}

fn override_path(names: &[&str]) -> Result<Option<PathBuf>, String> {
    let home = crate::config::get_home_dir();
    for name in names {
        let Some(raw) = crate::agent_env::path_env(name) else {
            continue;
        };
        let text = raw
            .to_str()
            .ok_or_else(|| format!("Invalid path in {name}"))?;
        let dir = if text == "~" {
            home.clone()
        } else if let Some(relative) = text.strip_prefix("~/").or_else(|| text.strip_prefix("~\\"))
        {
            home.join(relative)
        } else {
            PathBuf::from(raw)
        };
        if !dir.is_absolute() {
            return Err(format!("{name} must be an absolute path"));
        }
        return Ok(Some(dir));
    }
    Ok(None)
}

fn kimi_provider_type(dir: &Path) -> &'static str {
    let modern = crate::agent_env::path_env("KIMI_CODE_HOME");
    let legacy = crate::agent_env::path_env("KIMI_SHARE_DIR");
    if modern.is_none() && (legacy.is_some() || dir.ends_with(".kimi")) {
        "openai_legacy"
    } else {
        "openai"
    }
}

fn claude_dirs() -> Result<(PathBuf, PathBuf), String> {
    let home = crate::config::get_home_dir();
    let base = if cfg!(target_os = "macos") {
        home.join("Library/Application Support")
    } else if cfg!(windows) {
        override_path(&["LOCALAPPDATA"])?.unwrap_or_else(|| home.join("AppData/Local"))
    } else {
        return Err("Claude Desktop binding is available on macOS and Windows".into());
    };
    Ok((base.join("Claude"), base.join("Claude-3p")))
}

pub(super) fn claude_profile_state() -> Result<Value, String> {
    let (normal, third_party) = claude_dirs()?;
    let read_mode = |dir: PathBuf| {
        let text = read(&dir.join(CLAUDE_CONFIG))?;
        let value = parse(text.as_deref(), Format::Json)?;
        Ok::<_, String>(value["deploymentMode"].as_str().map(str::to_owned))
    };
    let normal_mode = read_mode(normal)?;
    let third_party_mode = read_mode(third_party.clone())?;
    let mode = match (normal_mode.as_deref(), third_party_mode.as_deref()) {
        (Some("3p"), Some("3p") | None) | (None, Some("3p")) => "thirdParty",
        (None, None) => "unset",
        _ => "other",
    };
    let meta = read(&third_party.join("configLibrary/_meta.json"))?;
    let meta = parse(meta.as_deref(), Format::ClaudeMeta)?;
    let active_profile = match meta["appliedId"].as_str() {
        Some(CLAUDE_PROFILE) => "ofox",
        Some(_) => "other",
        None => "unset",
    };
    Ok(json!({"mode": mode, "activeProfile": active_profile}))
}

pub(super) fn primary_path(tool: BindableTool, dir: &Path) -> Result<PathBuf, String> {
    Ok(match tool {
        Grok | Kimi => dir.join("config.toml"),
        Mcode => dir.join("config.yaml"),
        Omp => dir.join("models.yml"),
        Copilot => override_path(&["COPILOT_PROVIDERS_CONFIG"])?
            .unwrap_or_else(|| dir.join("providers.json")),
        ClaudeDesktop => dir
            .join("configLibrary")
            .join(format!("{CLAUDE_PROFILE}.json")),
        Agy => dir.join("antigravity-cli").join("settings.json"),
        AntigravityApp => dir.join("binding.json"),
        _ => return Err("Unsupported agent configuration".into()),
    })
}

fn leaf(parts: &[&str], value: Value) -> Change {
    (path(parts), Some(value), true)
}

fn default(parts: &[&str], value: Value) -> Change {
    (path(parts), Some(value), false)
}

fn file(
    target: PathBuf,
    format: Format,
    secret: bool,
    changes: Vec<Change>,
    record: Option<&Record>,
) -> Result<FileRecord, String> {
    let saved = record.and_then(|r| r.files.iter().find(|f| f.path == target));
    if record.is_some() && saved.is_none() {
        return Err("Agent configuration path changed".into());
    }
    // An existing OFox identifier without a record belongs to another writer.
    if saved.is_none() {
        let is_claude_profile = changes.iter().any(|(key, _, _)| key == &[CLAUDE_KEY]);
        if is_claude_profile {
            match std::fs::symlink_metadata(&target) {
                Ok(meta) if meta.is_file() => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                _ => return Err("Cannot safely read the Claude Desktop OFox profile".into()),
            }
        }
        let text = read(&target)?;
        let object = parse(text.as_deref(), format)?;
        for (key, _, _) in &changes {
            let mut parent = &object;
            for part in &key[..key.len() - 1] {
                let Some(child) = parent.get(part) else { break };
                if !child.is_object() {
                    return Err("Agent configuration has an incompatible object".into());
                }
                parent = child;
            }
            let protected_claude_field = is_claude_profile
                && (key == &[CLAUDE_KEY] || CLAUDE_ROUTE_FIELDS.iter().any(|name| key == &[*name]));
            if (protected_claude_field
                || key.as_slice() == AGY_MODEL_PATH
                || key.iter().any(|part| {
                    part == PROVIDER || part == CLAUDE_PROFILE || part == "ofox-desktop/default"
                }))
                && get(&object, key).is_some()
            {
                return Err("An OFox entry already exists in this agent configuration".into());
            }
        }
        return plan_from_text(target, format, secret, changes, None, text);
    }
    if changes
        .iter()
        .any(|(key, _, _)| key.as_slice() == AGY_MODEL_PATH)
    {
        let text = read(&target)?;
        let object = parse(text.as_deref(), format)?;
        if !agy_model_map_is_object(&object)
            || saved.is_some_and(|file| {
                file.owned.iter().any(|owned| {
                    let current = get(&object, &owned.path);
                    (owned.connection || current.is_none()) && current != owned.written.as_ref()
                })
            })
        {
            return Err("Antigravity configuration changed before it could be saved".into());
        }
        return plan_from_text(target, format, secret, changes, saved, text);
    }
    plan(target, format, secret, changes, saved)
}

pub(super) fn agy_model_map_is_object(doc: &Value) -> bool {
    doc.get("customModelsConfig").is_none_or(|config| {
        config.is_object() && config.get("customModels").is_none_or(Value::is_object)
    })
}

pub(super) fn model_allowed(tool: BindableTool, model: &FetchedModel) -> bool {
    if model.id.is_empty() || model.id.chars().any(char::is_control) {
        return false;
    }
    match tool {
        ClaudeDesktop => {
            let id = model.id.strip_prefix("anthropic/").unwrap_or(&model.id);
            ["claude-sonnet-", "claude-opus-", "claude-haiku-"]
                .iter()
                .any(|family| id.starts_with(family))
                && !id.starts_with("claude-3-")
        }
        _ => {
            model
                .output_modalities
                .as_ref()
                .is_none_or(|values| values.iter().any(|v| v == "text"))
                && model.supported_parameters.as_ref().is_none_or(|values| {
                    values.is_empty() || values.iter().any(|v| v == "tools" || v == "tool_choice")
                })
        }
    }
}

fn grok_backend(api: &str) -> Result<&'static str, String> {
    match api {
        "openai-completions" => Ok("chat_completions"),
        "openai-responses" => Ok("responses"),
        _ => Err("Unsupported Grok model protocol".into()),
    }
}

pub(super) fn catalog_protocol(tool: BindableTool) -> &'static str {
    match tool {
        ClaudeDesktop => "anthropic",
        Agy | AntigravityApp => "gemini",
        _ => "openai",
    }
}

pub(super) fn make_plan(
    tool: BindableTool,
    dir: &Path,
    key: &str,
    model: &FetchedModel,
    prior: Option<&Record>,
) -> Result<Record, String> {
    let api = super::model_api(tool, model)?;
    let url = super::url(api);
    let id = model.id.as_str();
    let name = model.name.as_deref().unwrap_or(id);
    let target = primary_path(tool, dir)?;
    let files = match tool {
        AntigravityApp => vec![file(
            target,
            Format::Json,
            false,
            vec![leaf(&["model"], json!(id))],
            prior,
        )?],
        Agy => {
            let label = format!("{AGY_LABEL_PREFIX}{id}");
            let wire_model = super::agy_wire_model(id)?;
            vec![file(
                target,
                Format::Json,
                false,
                vec![
                    leaf(&["modelProvider"], json!("gemini")),
                    default(&["model"], json!(label)),
                    leaf(
                        AGY_MODEL_PATH,
                        json!({"modelName": format!("gemini-api://{wire_model}"), "label": label}),
                    ),
                ],
                prior,
            )?]
        }
        Grok => vec![file(
            target,
            Format::Toml,
            true,
            vec![
                leaf(&["model", PROVIDER, "model"], json!(id)),
                leaf(&["model", PROVIDER, "name"], json!(name)),
                leaf(
                    &["model", PROVIDER, "api_backend"],
                    json!(grok_backend(api)?),
                ),
                leaf(&["model", PROVIDER, "base_url"], json!(url)),
                leaf(&["model", PROVIDER, "api_key"], json!(key)),
                default(&["models", "default"], json!(PROVIDER)),
            ],
            prior,
        )?],
        Mcode => vec![file(
            target,
            Format::YamlMap,
            true,
            vec![
                leaf(&["custom_provider", PROVIDER, "name"], json!("OFox")),
                leaf(&["custom_provider", PROVIDER, "kind"], json!("custom")),
                leaf(&["custom_provider", PROVIDER, "enabled"], json!(true)),
                leaf(&["custom_provider", PROVIDER, "api"], json!(api)),
                leaf(
                    &["custom_provider", PROVIDER, "options", "baseURL"],
                    json!(url),
                ),
                leaf(
                    &["custom_provider", PROVIDER, "options", "apiKey"],
                    json!(key),
                ),
                leaf(
                    &["custom_provider", PROVIDER, "models"],
                    json!({id: {"name":name}}),
                ),
                default(
                    &["defaultModel"],
                    json!(format!("custom_provider:{PROVIDER}/{id}")),
                ),
            ],
            prior,
        )?],
        Kimi => vec![file(
            target,
            Format::Toml,
            true,
            vec![
                leaf(
                    &["providers", PROVIDER, "type"],
                    json!(kimi_provider_type(dir)),
                ),
                leaf(&["providers", PROVIDER, "base_url"], json!(url)),
                leaf(&["providers", PROVIDER, "api_key"], json!(key)),
                leaf(&["models", PROVIDER, "provider"], json!(PROVIDER)),
                leaf(&["models", PROVIDER, "model"], json!(id)),
                leaf(&["models", PROVIDER, "max_context_size"], json!(32000)),
                default(&["default_model"], json!(PROVIDER)),
            ],
            prior,
        )?],
        Omp => vec![
            file(
                target,
                Format::YamlMap,
                true,
                vec![
                    leaf(&["providers", PROVIDER, "baseUrl"], json!(url)),
                    leaf(&["providers", PROVIDER, "apiKey"], json!(key)),
                    leaf(&["providers", PROVIDER, "api"], json!(api)),
                    leaf(
                        &["providers", PROVIDER, "models"],
                        json!([{
                            "id":id, "name":name, "contextWindow":32000, "maxTokens":4096
                        }]),
                    ),
                ],
                prior,
            )?,
            file(
                dir.join("config.yml"),
                Format::YamlMap,
                false,
                vec![default(
                    &["modelRoles", "default"],
                    json!(format!("{PROVIDER}/{id}")),
                )],
                prior,
            )?,
        ],
        Copilot => vec![
            file(
                target,
                Format::CopilotRegistry,
                true,
                vec![
                    leaf(&["providers", PROVIDER, "name"], json!(PROVIDER)),
                    leaf(&["providers", PROVIDER, "type"], json!("openai")),
                    leaf(&["providers", PROVIDER, "wireApi"], json!("completions")),
                    leaf(&["providers", PROVIDER, "baseUrl"], json!(url)),
                    leaf(&["providers", PROVIDER, "apiKey"], json!(key)),
                    leaf(
                        &["models", "ofox-desktop/default"],
                        json!({
                            "provider": PROVIDER, "id": COPILOT_MODEL, "name": name, "wireModel": id,
                            "maxPromptTokens": 32000, "maxOutputTokens": 4096,
                            "capabilities": {"supports": {"toolCalls": true, "streaming": true}}
                        }),
                    ),
                ],
                prior,
            )?,
            file(
                dir.join("settings.json"),
                Format::Json,
                false,
                vec![default(
                    &["model"],
                    json!(format!("{PROVIDER}/{COPILOT_MODEL}")),
                )],
                prior,
            )?,
        ],
        ClaudeDesktop => {
            let (normal, _) = claude_dirs()?;
            let library = dir.join("configLibrary");
            vec![
                file(
                    normal.join(CLAUDE_CONFIG),
                    Format::Json,
                    false,
                    vec![leaf(&["deploymentMode"], json!("3p"))],
                    prior,
                )?,
                file(
                    dir.join(CLAUDE_CONFIG),
                    Format::Json,
                    false,
                    vec![leaf(&["deploymentMode"], json!("3p"))],
                    prior,
                )?,
                file(
                    target,
                    Format::Json,
                    true,
                    vec![
                        leaf(&["inferenceProvider"], json!("gateway")),
                        leaf(&["inferenceGatewayBaseUrl"], json!(url)),
                        leaf(&["inferenceGatewayAuthScheme"], json!("bearer")),
                        leaf(&[CLAUDE_KEY], json!(key)),
                        leaf(&["inferenceModels"], json!([{"name":id}])),
                    ],
                    prior,
                )?,
                file(
                    library.join("_meta.json"),
                    Format::ClaudeMeta,
                    false,
                    vec![
                        leaf(
                            &["entries", CLAUDE_PROFILE],
                            json!({"name":"OFox","id":CLAUDE_PROFILE}),
                        ),
                        leaf(&["appliedId"], json!(CLAUDE_PROFILE)),
                    ],
                    prior,
                )?,
            ]
        }
        _ => return Err("Unsupported native Agent".into()),
    };
    Ok(Record {
        version: 1,
        grok_backend_checked: tool == Grok,
        directory: dir.into(),
        files,
    })
}

/// Recheck the live record after fetching the public model catalog without the bind lock.
pub(super) fn repair_grok_backend(
    db: &crate::database::Database,
    catalog: &[FetchedModel],
    apex: &str,
) -> Result<(), String> {
    if crate::ofox_apex::current_apex() != apex {
        return Ok(());
    }
    let Some(mut record) = super::common::load(db, Grok.as_str())? else {
        return Ok(());
    };
    if record.grok_backend_checked
        || super::health(&record, Grok)?.status != super::BindingStatus::Configured
    {
        return Ok(());
    }
    let target = primary_path(Grok, &record.directory)?;
    let file = record
        .files
        .iter_mut()
        .find(|f| f.path == target)
        .ok_or("Grok configuration path changed")?;
    let text = read(&target)?;
    let doc = parse(text.as_deref(), file.format)?;
    let backend_path = path(&["model", PROVIDER, "api_backend"]);
    let model = &doc["model"][PROVIDER];
    if doc["models"]["default"] != PROVIDER
        || model["api_backend"] != "responses"
        || model["base_url"] != crate::ofox_endpoints::openai_v1_base_url()
        || file
            .owned
            .iter()
            .any(|o| o.connection && get(&doc, &o.path) != o.written.as_ref())
        || !file
            .owned
            .iter()
            .any(|o| o.path == backend_path && o.written.as_ref() == Some(&model["api_backend"]))
    {
        return Ok(());
    }
    let Some(selected) = catalog
        .iter()
        .find(|m| model["model"].as_str() == Some(m.id.as_str()))
    else {
        return Ok(());
    };
    let backend = grok_backend(super::model_api(Grok, selected)?)?;
    if backend != "responses" {
        *file = super::common::plan_from_text(
            target,
            file.format,
            file.secret,
            vec![(backend_path, Some(json!(backend)), true)],
            Some(file),
            text,
        )?;
    }
    record.grok_backend_checked = true;
    super::common::commit(db, Grok.as_str(), &record)
}

pub(super) fn scopes(
    record: &Record,
    tool: BindableTool,
) -> Result<Vec<super::NativeScopeModel>, String> {
    let target = primary_path(tool, &record.directory)?;
    let file = record
        .files
        .iter()
        .find(|f| f.path == target)
        .ok_or("Agent configuration path changed")?;
    let text = read(&target)?;
    let doc = parse(text.as_deref(), file.format)?;
    let model = match tool {
        Grok => doc["model"][PROVIDER]["model"].as_str(),
        Mcode => doc["custom_provider"][PROVIDER]["models"]
            .as_object()
            .filter(|models| models.len() == 1)
            .and_then(|models| models.keys().next())
            .map(String::as_str),
        Kimi => doc["models"][PROVIDER]["model"].as_str(),
        Omp => doc["providers"][PROVIDER]["models"][0]["id"].as_str(),
        Copilot => doc["models"]["ofox-desktop/default"]["wireModel"].as_str(),
        ClaudeDesktop => doc["inferenceModels"][0]["name"].as_str(),
        Agy => doc["customModelsConfig"]["customModels"][AGY_MODEL_KEY]["label"]
            .as_str()
            .and_then(|label| label.strip_prefix(AGY_LABEL_PREFIX)),
        AntigravityApp => doc["model"].as_str(),
        _ => None,
    }
    .ok_or("The OFox model is unavailable in the agent configuration")?;
    Ok(vec![super::NativeScopeModel {
        scope: "default".into(),
        model_id: model.into(),
    }])
}

/// A sealed value is opaque. Explicit unbinding can remove it only from the
/// dedicated profile created by this binding, while its route and registry
/// entry still match the recorded settings. The adjusted record is temporary.
pub(super) fn claude_unbind_record(
    record: &Record,
    sources: &[Option<String>],
) -> Result<(Record, Option<usize>), String> {
    let Some((registry_index, registry)) = record
        .files
        .iter()
        .enumerate()
        .find(|(_, file)| file.format == Format::ClaudeMeta)
    else {
        return Err("Claude Desktop profile record is incomplete".into());
    };
    let meta = parse(sources[registry_index].as_deref(), Format::ClaudeMeta)?;
    let mut adjusted = record.clone();
    let mut sealed_profile = None;
    for (index, file) in record
        .files
        .iter()
        .enumerate()
        .filter(|(_, file)| file.secret)
    {
        let current = parse(sources[index].as_deref(), file.format)?;
        if require_claude_credential(file, &current).is_ok() {
            continue;
        }
        let (key_index, key) = file
            .owned
            .iter()
            .enumerate()
            .find(|(_, owned)| owned.path == [CLAUDE_KEY])
            .ok_or(CLAUDE_UNVERIFIED)?;
        let live_key = get(&current, &key.path);
        let profile = primary_path(ClaudeDesktop, &record.directory)?;
        let in_place =
            |path: &Path| std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file());
        let directory_in_place =
            |path: &Path| std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir());
        let owns_entry = registry.owned.iter().any(|entry| {
            entry.path == ["entries", CLAUDE_PROFILE]
                && entry.original.is_none()
                && entry.written.as_ref() == Some(&json!({"name":"OFox","id":CLAUDE_PROFILE}))
                && get(&meta, &entry.path) == entry.written.as_ref()
        });
        let owns_route = CLAUDE_ROUTE_FIELDS.iter().all(|name| {
            file.owned.iter().any(|field| {
                field.path == [*name]
                    && field.original.is_none()
                    && field.written.as_ref().is_some_and(Value::is_string)
                    && get(&current, &field.path) == field.written.as_ref()
            })
        });
        if sealed_profile.is_some()
            || !claude_sealed_key(&key.path, live_key)
            || key.original.is_some()
            || file.format != Format::Json
            || file.path != profile
            || record.directory != super::config_dir(ClaudeDesktop)?
            || registry.path != profile.with_file_name("_meta.json")
            || !in_place(&file.path)
            || !in_place(&registry.path)
            || !directory_in_place(&record.directory)
            || !profile.parent().is_some_and(directory_in_place)
            || !owns_entry
            || !owns_route
        {
            return Err(CLAUDE_UNVERIFIED.into());
        }
        adjusted.files[index].owned[key_index].written = live_key.cloned();
        sealed_profile = Some(index);
    }

    // A different active profile still needs third-party mode.
    if meta["appliedId"]
        .as_str()
        .is_some_and(|id| id != CLAUDE_PROFILE)
    {
        for file in &mut adjusted.files {
            for owned in &mut file.owned {
                if owned.path == ["deploymentMode"] {
                    owned.written = None;
                }
            }
        }
    }
    Ok((adjusted, sealed_profile))
}
