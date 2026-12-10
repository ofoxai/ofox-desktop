// unused imports removed
use std::path::PathBuf;

use crate::config::{
    atomic_write, delete_file, sanitize_provider_name, write_json_file, write_text_file,
};
use crate::error::AppError;
use serde_json::Value;
use std::fs;
use std::path::Path;
use toml_edit::DocumentMut;

/// 获取 Codex 配置目录路径：设置里的覆盖目录 → `CODEX_HOME` → `~/.codex`
/// （见 [`crate::agent_env`]）。
pub fn get_codex_config_dir() -> PathBuf {
    crate::agent_env::dir(crate::agent_env::AgentTool::Codex).dir
}

/// 获取 Codex auth.json 路径
pub fn get_codex_auth_path() -> PathBuf {
    get_codex_config_dir().join("auth.json")
}

/// 获取 Codex config.toml 路径
pub fn get_codex_config_path() -> PathBuf {
    get_codex_config_dir().join("config.toml")
}

/// 获取 Codex 供应商配置文件路径
#[allow(dead_code)]
pub fn get_codex_provider_paths(
    provider_id: &str,
    provider_name: Option<&str>,
) -> (PathBuf, PathBuf) {
    let base_name = provider_name
        .map(sanitize_provider_name)
        .unwrap_or_else(|| sanitize_provider_name(provider_id));

    let auth_path = get_codex_config_dir().join(format!("auth-{base_name}.json"));
    let config_path = get_codex_config_dir().join(format!("config-{base_name}.toml"));

    (auth_path, config_path)
}

/// 删除 Codex 供应商配置文件
#[allow(dead_code)]
pub fn delete_codex_provider_config(
    provider_id: &str,
    provider_name: &str,
) -> Result<(), AppError> {
    let (auth_path, config_path) = get_codex_provider_paths(provider_id, Some(provider_name));

    delete_file(&auth_path).ok();
    delete_file(&config_path).ok();

    Ok(())
}

/// 原子写 Codex 的 `auth.json` 与 `config.toml`，在第二步失败时回滚第一步
pub fn write_codex_live_atomic(
    auth: &Value,
    config_text_opt: Option<&str>,
) -> Result<(), AppError> {
    let _io = crate::config_io::lock();
    let auth_path = get_codex_auth_path();
    let config_path = get_codex_config_path();

    if let Some(parent) = auth_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| AppError::io(parent, e))?;
    }

    // 读取旧内容用于回滚
    let old_auth = if auth_path.exists() {
        Some(fs::read(&auth_path).map_err(|e| AppError::io(&auth_path, e))?)
    } else {
        None
    };
    let _old_config = if config_path.exists() {
        Some(fs::read(&config_path).map_err(|e| AppError::io(&config_path, e))?)
    } else {
        None
    };

    // 准备写入内容
    let cfg_text = preserve_current_mcp(config_text_opt.unwrap_or(""))?;
    if !cfg_text.trim().is_empty() {
        toml::from_str::<toml::Table>(&cfg_text)
            .map_err(|e| AppError::toml(&config_path, &cfg_text, e))?;
    }

    // 第一步：写 auth.json
    write_json_file(&auth_path, auth)?;

    // 第二步：写 config.toml（失败则回滚 auth.json）
    if let Err(e) = write_text_file(&config_path, &cfg_text) {
        // 回滚 auth.json
        if let Some(bytes) = old_auth {
            let _ = atomic_write(&auth_path, &bytes);
        } else {
            let _ = delete_file(&auth_path);
        }
        return Err(e);
    }

    Ok(())
}

/// Model/proxy snapshots never own the current native MCP subtree.
/// Missing current MCP stays missing, even if an old snapshot contains it.
pub(crate) fn preserve_current_mcp(proposed: &str) -> Result<String, AppError> {
    let _io = crate::config_io::lock();
    let current =
        crate::services::library::coordinator::read(&get_codex_config_path())?.unwrap_or_default();
    let mut next: toml_edit::DocumentMut = proposed
        .parse()
        .map_err(|_| AppError::Config("library.nativeInvalid".into()))?;
    let current: toml_edit::DocumentMut = current
        .parse()
        .map_err(|_| AppError::Config("library.nativeInvalid".into()))?;
    match current.get("mcp_servers") {
        Some(item) => {
            next["mcp_servers"] = item.clone();
        }
        None => {
            next.as_table_mut().remove("mcp_servers");
        }
    }
    let current_trailing = current.trailing().as_str().unwrap_or("");
    let proposed_trailing = next.trailing().as_str().unwrap_or("");
    if !current_trailing.is_empty() && !proposed_trailing.contains(current_trailing) {
        next.set_trailing(format!("{proposed_trailing}\n{current_trailing}"));
    }
    Ok(next.to_string())
}

/// 读取 `~/.codex/config.toml`，若不存在返回空字符串
pub fn read_codex_config_text() -> Result<String, AppError> {
    let path = get_codex_config_path();
    if path.exists() {
        std::fs::read_to_string(&path).map_err(|e| AppError::io(&path, e))
    } else {
        Ok(String::new())
    }
}

/// 对非空的 TOML 文本进行语法校验
pub fn validate_config_toml(text: &str) -> Result<(), AppError> {
    if text.trim().is_empty() {
        return Ok(());
    }
    toml::from_str::<toml::Table>(text)
        .map(|_| ())
        .map_err(|e| AppError::toml(Path::new("config.toml"), text, e))
}

/// 读取并校验 `~/.codex/config.toml`，返回文本（可能为空）
pub fn read_and_validate_codex_config_text() -> Result<String, AppError> {
    let s = read_codex_config_text()?;
    validate_config_toml(&s)?;
    Ok(s)
}

/// Update a field in Codex config.toml using toml_edit (syntax-preserving).
///
/// Supported fields:
/// - `"base_url"`: writes to `[model_providers.<current>].base_url` if `model_provider` exists.
///   Returns `Err` when `model_provider` is missing — codex CLI v0.140 only reads
///   `[model_providers.<model_provider>].base_url`, so silently writing to top-level
///   `base_url` would be a dead-write that callers mistake for success.
/// - `"model"`: writes to top-level `model` field.
///
/// Empty value removes the field.
pub fn update_codex_toml_field(toml_str: &str, field: &str, value: &str) -> Result<String, String> {
    let mut doc = toml_str.parse::<DocumentMut>().map_err(|e| {
        format!(
            "TOML parse error: {}",
            crate::redact::describe_toml_error(toml_str, &e)
        )
    })?;

    let trimmed = value.trim();

    match field {
        "base_url" => {
            let model_provider = doc
                .get("model_provider")
                .and_then(|item| item.as_str())
                .map(str::to_string);

            let provider_key = model_provider.ok_or_else(|| {
                "config.toml 缺少 model_provider；codex CLI v0.140 仅读取 \
                 [model_providers.<model_provider>].base_url，无法在顶层 base_url \
                 上生效。请先用完整 provider 模板播种 live 配置。"
                    .to_string()
            })?;

            // Ensure [model_providers] table exists
            if doc.get("model_providers").is_none() {
                doc["model_providers"] = toml_edit::table();
            }

            let model_providers = doc["model_providers"]
                .as_table_like_mut()
                .ok_or("Invalid Codex model_providers table")?;
            if !model_providers.contains_key(&provider_key) {
                model_providers.insert(&provider_key, toml_edit::table());
            }
            let provider_table = model_providers
                .get_mut(&provider_key)
                .and_then(toml_edit::Item::as_table_like_mut)
                .ok_or("Invalid active Codex provider")?;
            if trimmed.is_empty() {
                provider_table.remove("base_url");
            } else {
                provider_table.insert("base_url", toml_edit::value(trimmed));
            }
        }
        "model" => {
            if trimmed.is_empty() {
                doc.as_table_mut().remove("model");
            } else {
                doc["model"] = toml_edit::value(trimmed);
            }
        }
        _ => return Err(format!("unsupported field: {field}")),
    }

    Ok(doc.to_string())
}

/// Remove `base_url` from the active model_provider section only if it matches `predicate`.
/// Also removes top-level `base_url` if it matches.
/// Used by proxy cleanup to strip local proxy URLs without touching user-configured URLs.
pub fn remove_codex_toml_base_url_if(toml_str: &str, predicate: impl Fn(&str) -> bool) -> String {
    let mut doc = match toml_str.parse::<DocumentMut>() {
        Ok(doc) => doc,
        Err(_) => return toml_str.to_string(),
    };

    let model_provider = doc
        .get("model_provider")
        .and_then(|item| item.as_str())
        .map(str::to_string);

    if let Some(provider_key) = model_provider {
        if let Some(model_providers) = doc
            .get_mut("model_providers")
            .and_then(|v| v.as_table_mut())
        {
            if let Some(provider_table) = model_providers
                .get_mut(provider_key.as_str())
                .and_then(|v| v.as_table_mut())
            {
                let should_remove = provider_table
                    .get("base_url")
                    .and_then(|item| item.as_str())
                    .map(&predicate)
                    .unwrap_or(false);
                if should_remove {
                    provider_table.remove("base_url");
                }
            }
        }
    }

    // Fallback: also clean up top-level base_url if it matches
    let should_remove_root = doc
        .get("base_url")
        .and_then(|item| item.as_str())
        .map(&predicate)
        .unwrap_or(false);
    if should_remove_root {
        doc.as_table_mut().remove("base_url");
    }

    doc.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    // Fixture validation for the low-level atomic writer. Production takeover uses a memory candidate.
    fn write_codex_live_from_provider_settings(settings_config: &Value) -> Result<(), AppError> {
        let obj = settings_config
            .as_object()
            .ok_or_else(|| AppError::Config("Codex provider settings_config 必须是对象".into()))?;
        let auth = obj.get("auth").ok_or_else(|| {
            AppError::Config("Codex provider settings_config 缺少 auth 字段".into())
        })?;
        if !auth.is_object() {
            return Err(AppError::Config(
                "Codex provider settings_config 的 auth 必须是对象".into(),
            ));
        }
        let cfg_text = obj.get("config").and_then(Value::as_str);
        write_codex_live_atomic(auth, cfg_text)
    }

    #[test]
    #[serial_test::serial]
    fn provider_writes_preserve_mcp_document_trailing_comments() {
        let _sandbox = crate::test_sandbox::sandbox();
        let original = "model = \"personal\"\n[mcp_servers.current]\ncommand = \"server\"\n\n# retained MCP array note\n";
        crate::config::atomic_write(&get_codex_config_path(), original.as_bytes()).unwrap();
        let result = preserve_current_mcp("model = \"next\"\n# template note\n").unwrap();
        assert!(result.contains("# retained MCP array note"));
        assert!(result.contains("# template note"));
        assert_eq!(
            toml::from_str::<toml::Value>(&result).unwrap()["mcp_servers"]["current"]["command"]
                .as_str(),
            Some("server")
        );
    }

    #[test]
    #[serial_test::serial]
    fn provider_writes_keep_current_mcp_and_do_not_revive_deleted_servers() {
        let _sandbox = crate::test_sandbox::sandbox();
        let path = get_codex_config_path();
        let proposed = "model = \"next\"\n[mcp_servers.stale]\ncommand = \"old\"\n";
        for original in [
            "model = \"personal\"\n# current MCP\n[mcp_servers.current]\ncommand = \"new\"\n",
            "model = \"personal\"\n",
        ] {
            crate::config::atomic_write(&path, original.as_bytes()).unwrap();
            write_codex_live_atomic(
                &serde_json::json!({"OPENAI_API_KEY":"sandbox"}),
                Some(proposed),
            )
            .unwrap();
            let result = std::fs::read_to_string(&path).unwrap();
            let value: toml::Value = toml::from_str(&result).unwrap();
            assert_eq!(value["model"].as_str(), Some("next"));
            assert!(value
                .get("mcp_servers")
                .and_then(|v| v.get("stale"))
                .is_none());
            if original.contains("current MCP") {
                assert_eq!(
                    value["mcp_servers"]["current"]["command"].as_str(),
                    Some("new")
                );
                assert!(result.contains("# current MCP"));
            }
        }
    }

    #[test]
    fn base_url_writes_into_correct_model_provider_section() {
        let input = r#"model_provider = "any"
model = "gpt-5.1-codex"

[model_providers.any]
name = "any"
wire_api = "responses"
"#;

        let result = update_codex_toml_field(input, "base_url", "https://example.com/v1").unwrap();
        let parsed: toml::Value = toml::from_str(&result).unwrap();

        let base_url = parsed
            .get("model_providers")
            .and_then(|v| v.get("any"))
            .and_then(|v| v.get("base_url"))
            .and_then(|v| v.as_str())
            .expect("base_url should be in model_providers.any");
        assert_eq!(base_url, "https://example.com/v1");

        // Should NOT have top-level base_url
        assert!(parsed.get("base_url").is_none());

        // wire_api preserved
        let wire_api = parsed
            .get("model_providers")
            .and_then(|v| v.get("any"))
            .and_then(|v| v.get("wire_api"))
            .and_then(|v| v.as_str());
        assert_eq!(wire_api, Some("responses"));
    }

    #[test]
    fn base_url_creates_section_when_missing() {
        let input = r#"model_provider = "custom"
model = "gpt-4"
"#;

        let result = update_codex_toml_field(input, "base_url", "https://custom.api/v1").unwrap();
        let parsed: toml::Value = toml::from_str(&result).unwrap();

        let base_url = parsed
            .get("model_providers")
            .and_then(|v| v.get("custom"))
            .and_then(|v| v.get("base_url"))
            .and_then(|v| v.as_str())
            .expect("should create section and set base_url");
        assert_eq!(base_url, "https://custom.api/v1");
    }

    #[test]
    fn base_url_returns_err_when_no_model_provider() {
        let input = r#"model = "gpt-4"
"#;

        let err = update_codex_toml_field(input, "base_url", "https://fallback.api/v1")
            .expect_err("missing model_provider must be an error, not a top-level fallback");
        assert!(
            err.contains("model_provider"),
            "error message should mention model_provider, got: {err}"
        );
    }

    #[test]
    fn clearing_base_url_removes_only_from_correct_section() {
        let input = r#"model_provider = "any"

[model_providers.any]
name = "any"
base_url = "https://old.api/v1"
wire_api = "responses"

[mcp_servers.context7]
command = "npx"
"#;

        let result = update_codex_toml_field(input, "base_url", "").unwrap();
        let parsed: toml::Value = toml::from_str(&result).unwrap();

        // base_url removed from model_providers.any
        let any_section = parsed
            .get("model_providers")
            .and_then(|v| v.get("any"))
            .expect("model_providers.any should exist");
        assert!(any_section.get("base_url").is_none());

        // wire_api preserved
        assert_eq!(
            any_section.get("wire_api").and_then(|v| v.as_str()),
            Some("responses")
        );

        // mcp_servers untouched
        assert!(parsed.get("mcp_servers").is_some());
    }

    #[test]
    fn model_field_operates_on_top_level() {
        let input = r#"model_provider = "any"
model = "gpt-4"

[model_providers.any]
name = "any"
"#;

        let result = update_codex_toml_field(input, "model", "gpt-5").unwrap();
        let parsed: toml::Value = toml::from_str(&result).unwrap();
        assert_eq!(parsed.get("model").and_then(|v| v.as_str()), Some("gpt-5"));

        // Clear model
        let result2 = update_codex_toml_field(&result, "model", "").unwrap();
        let parsed2: toml::Value = toml::from_str(&result2).unwrap();
        assert!(parsed2.get("model").is_none());
    }

    #[test]
    fn preserves_comments_and_whitespace() {
        let input = r#"# My Codex config
model_provider = "any"
model = "gpt-4"

# Provider section
[model_providers.any]
name = "any"
base_url = "https://old.api/v1"
"#;

        let result = update_codex_toml_field(input, "base_url", "https://new.api/v1").unwrap();

        // Comments should be preserved
        assert!(result.contains("# My Codex config"));
        assert!(result.contains("# Provider section"));
    }

    #[test]
    fn does_not_misplace_when_profiles_section_follows() {
        let input = r#"model_provider = "any"

[model_providers.any]
name = "any"
base_url = "https://old.api/v1"

[profiles.default]
model = "gpt-4"
"#;

        let result = update_codex_toml_field(input, "base_url", "https://new.api/v1").unwrap();
        let parsed: toml::Value = toml::from_str(&result).unwrap();

        // base_url in correct section
        let base_url = parsed
            .get("model_providers")
            .and_then(|v| v.get("any"))
            .and_then(|v| v.get("base_url"))
            .and_then(|v| v.as_str());
        assert_eq!(base_url, Some("https://new.api/v1"));

        // profiles section untouched
        let profile_model = parsed
            .get("profiles")
            .and_then(|v| v.get("default"))
            .and_then(|v| v.get("model"))
            .and_then(|v| v.as_str());
        assert_eq!(profile_model, Some("gpt-4"));
    }

    #[test]
    fn remove_base_url_if_predicate() {
        let input = r#"model_provider = "any"

[model_providers.any]
name = "any"
base_url = "http://127.0.0.1:5000/v1"
wire_api = "responses"
"#;

        let result =
            remove_codex_toml_base_url_if(input, |url| url.starts_with("http://127.0.0.1"));
        let parsed: toml::Value = toml::from_str(&result).unwrap();

        let any_section = parsed
            .get("model_providers")
            .and_then(|v| v.get("any"))
            .unwrap();
        assert!(any_section.get("base_url").is_none());
        assert_eq!(
            any_section.get("wire_api").and_then(|v| v.as_str()),
            Some("responses")
        );
    }

    #[test]
    fn remove_base_url_if_keeps_non_matching() {
        let input = r#"model_provider = "any"

[model_providers.any]
base_url = "https://production.api/v1"
"#;

        let result =
            remove_codex_toml_base_url_if(input, |url| url.starts_with("http://127.0.0.1"));
        let parsed: toml::Value = toml::from_str(&result).unwrap();

        let base_url = parsed
            .get("model_providers")
            .and_then(|v| v.get("any"))
            .and_then(|v| v.get("base_url"))
            .and_then(|v| v.as_str());
        assert_eq!(base_url, Some("https://production.api/v1"));
    }

    // ---- write_codex_live_from_provider_settings ----

    /// Run a test in the shared sandbox: a private home, and `CODEX_HOME` and the
    /// other agent directory variables cleared. Callers also need `#[serial]`.
    fn with_test_home<T>(test_fn: impl FnOnce() -> T) -> T {
        let _sandbox = crate::test_sandbox::sandbox();
        test_fn()
    }

    #[test]
    #[serial_test::serial]
    fn write_codex_live_from_provider_settings_writes_full_template() {
        with_test_home(|| {
            // Mirror the ofox-codex seed shape (database/dao/providers_seed.rs:122).
            let settings = serde_json::json!({
                "auth": { "OPENAI_API_KEY": "tok-abc" },
                "config": "model_provider = \"ofox\"\nmodel = \"bailian/qwen3-coder-plus\"\n\n[model_providers.ofox]\nname = \"ofox\"\nbase_url = \"https://api.ofox.ai/v1\"\nwire_api = \"responses\"\nrequires_openai_auth = true\n",
            });

            write_codex_live_from_provider_settings(&settings).expect("write should succeed");

            let auth_text = std::fs::read_to_string(get_codex_auth_path()).unwrap();
            let auth: serde_json::Value = serde_json::from_str(&auth_text).unwrap();
            assert_eq!(
                auth.get("OPENAI_API_KEY").and_then(|v| v.as_str()),
                Some("tok-abc")
            );

            let cfg_text = std::fs::read_to_string(get_codex_config_path()).unwrap();
            let cfg: toml::Value = toml::from_str(&cfg_text).unwrap();
            assert_eq!(
                cfg.get("model_provider").and_then(|v| v.as_str()),
                Some("ofox")
            );
            let base_url = cfg
                .get("model_providers")
                .and_then(|v| v.get("ofox"))
                .and_then(|v| v.get("base_url"))
                .and_then(|v| v.as_str());
            assert_eq!(base_url, Some("https://api.ofox.ai/v1"));
        });
    }

    #[test]
    fn config_toml_errors_never_echo_the_key_in_the_broken_file() {
        let broken = "model = \"gpt-5\"\nexperimental_bearer_token = \"sk-of-abc123456789\" oops\n";

        let validate = validate_config_toml(broken).unwrap_err().to_string();
        let update = update_codex_toml_field(broken, "model", "gpt-6").unwrap_err();

        for error in [validate, update] {
            assert!(error.contains("line 2, column"), "{error}");
            assert!(!error.contains("abc123456789"), "{error}");
        }
    }

    #[test]
    fn write_codex_live_from_provider_settings_rejects_non_object() {
        let settings = serde_json::json!("not-an-object");
        let err = write_codex_live_from_provider_settings(&settings).unwrap_err();
        assert!(format!("{err}").contains("必须是对象"));
    }

    #[test]
    fn write_codex_live_from_provider_settings_requires_auth() {
        let settings = serde_json::json!({ "config": "" });
        let err = write_codex_live_from_provider_settings(&settings).unwrap_err();
        assert!(format!("{err}").contains("缺少 auth"));
    }
}
