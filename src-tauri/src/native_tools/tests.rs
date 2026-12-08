//! Magpie-derived fixtures run only under a temporary, isolated home.
use super::*;
use serial_test::serial;
use std::{ffi::OsString, fs, path::Path};

struct Home {
    dir: tempfile::TempDir,
    saved: Vec<(&'static str, Option<OsString>)>,
}
impl Home {
    fn new() -> Self {
        let dir = tempfile::Builder::new()
            .prefix("ofox native 中文 ")
            .tempdir()
            .unwrap();
        let vars = [
            ("CC_SWITCH_TEST_HOME", Some(dir.path().to_path_buf())),
            ("PI_CODING_AGENT_DIR", None),
            ("DSH_HOME", None),
            ("OFOX_USE_LOCAL", None),
        ];
        let saved = vars
            .into_iter()
            .map(|(name, next)| {
                let old = std::env::var_os(name);
                if let Some(path) = next {
                    std::env::set_var(name, path);
                } else {
                    std::env::remove_var(name);
                }
                (name, old)
            })
            .collect();
        crate::settings::reload_settings().unwrap();
        Self { dir, saved }
    }
    fn pi(&self, name: &str) -> PathBuf {
        self.dir.path().join(".pi/agent").join(name)
    }
    fn dsh(&self, name: &str) -> PathBuf {
        self.dir.path().join(".dsh").join(name)
    }
}
impl Drop for Home {
    fn drop(&mut self) {
        for (name, value) in &self.saved {
            if let Some(value) = value {
                std::env::set_var(name, value);
            } else {
                std::env::remove_var(name);
            }
        }
        let _ = crate::settings::reload_settings();
    }
}
fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}
fn model(id: &str, endpoint: &str) -> FetchedModel {
    FetchedModel {
        id: id.into(),
        name: Some(id.into()),
        owned_by: None,
        pricing_prompt: None,
        created_at: None,
        is_deprecated: None,
        supported_endpoints: Some(vec![endpoint.into()]),
        supported_parameters: Some(vec!["tools".into()]),
        input_modalities: Some(vec!["text".into()]),
        output_modalities: None,
    }
}
fn catalog() -> Vec<FetchedModel> {
    vec![
        model("deepseek/chat", "/v1/chat/completions"),
        model("openai/response", "/v1/responses"),
        model("anthropic/claude", "/anthropic/v1/messages"),
    ]
}
const KEY: &str = "sk-of-ISOLATED-NATIVE-TEST";

#[tokio::test]
#[serial]
async fn antigravity_app_saves_models_without_touching_cli_or_shared_settings() {
    let sandbox = crate::test_sandbox::sandbox();
    let db = Database::init().unwrap();
    let tool = BindableTool::native("antigravity-app").expect("desktop binding is registered");
    let cli = BindableTool::native("agy").unwrap();
    let shared = sandbox.home().join(".gemini/config/config.json");
    let shared_contents = r#"{"userSettings":{"enableAdc":false}}"#;
    write(&shared, shared_contents);
    let cli_profile = primary_path(cli).unwrap();
    let cli_contents = r#"{"model":"existing CLI model"}"#;
    write(&cli_profile, cli_contents);
    let flash = model("google/gemini-2.5-flash", "/gemini/v1beta/models");
    let lite = model("google/gemini-2.5-flash-lite", "/gemini/v1beta/models");
    let image = model("google/gemini-2.5-flash-image", "/gemini/v1beta/models");

    assert!(model_api(tool, &image).is_err());
    bind_with_catalog(&db, tool, KEY, &flash, std::slice::from_ref(&flash))
        .await
        .unwrap();
    assert_eq!(snapshot(&db, tool).await.unwrap().model_ids, [flash.id]);
    set_model(&db, tool, KEY, &lite).await.unwrap();
    drop(db);
    let db = Database::init().unwrap();
    assert_eq!(snapshot(&db, tool).await.unwrap().model_ids, [lite.id]);
    let (profile, model) = antigravity_app_profile(&db).unwrap();
    assert!(profile.starts_with(sandbox.home()));
    assert_eq!(model, "gemini-2.5-flash-lite");
    assert!(crate::model_selection::revision(&db, tool.as_str()).is_ok());
    let path = primary_path(tool).unwrap();
    assert!(path.starts_with(sandbox.home()));
    assert!(!fs::read_to_string(path).unwrap().contains(KEY));
    assert!(!db
        .get_bind_record("antigravity-app")
        .unwrap()
        .unwrap()
        .record
        .contains(KEY));
    assert_eq!(fs::read_to_string(shared).unwrap(), shared_contents);
    assert_eq!(fs::read_to_string(cli_profile).unwrap(), cli_contents);
}

#[tokio::test]
#[serial]
async fn agy_persists_the_model_for_launch_and_restores_the_private_profile_on_unbind() {
    let sandbox = crate::test_sandbox::sandbox();
    let db = Database::init().unwrap();
    let tool = BindableTool::native("agy").unwrap();
    let first = model("google/gemini-2.5-flash", "/gemini/v1beta/models");
    let mut second = model("google/gemini-2.5-pro", "/gemini/v1beta/models");
    second.supported_endpoints = None;
    let image = model("google/gemini-2.5-flash-image", "/gemini/v1beta/models");
    assert!(model_api(tool, &image).is_err());
    let mut no_tools = first.clone();
    no_tools.supported_parameters = Some(vec!["temperature".into()]);
    assert!(model_api(tool, &no_tools).is_err());
    assert!(agy_launch_args(&db).is_err());

    let profile = primary_path(tool).unwrap();
    assert!(profile.starts_with(sandbox.home()));
    let original = r#"{"historySize":12,"customModelsConfig":{"customModels":{"personal":{"modelName":"gemini-api://gemini-personal"}}}}"#;
    write(&profile, original);
    let legacy = profile
        .ancestors()
        .nth(3)
        .unwrap()
        .join("ofox.ai/antigravity-cli/settings.json");
    write(&legacy, "old terminal-only profile");
    bind_with_catalog(&db, tool, KEY, &first, std::slice::from_ref(&first))
        .await
        .unwrap();
    assert_eq!(
        binding_status(&db, tool).await.status,
        BindingStatus::Configured
    );
    assert_eq!(
        snapshot(&db, tool).await.unwrap().model_ids.as_slice(),
        std::slice::from_ref(&first.id)
    );
    assert_eq!(agy_launch_args(&db).unwrap()[1], "--model=ofox-gemini");

    set_model(&db, tool, KEY, &second).await.unwrap();
    drop(db);
    let db = Database::init().unwrap();
    validate_bind(&db, tool, &first, std::slice::from_ref(&first))
        .await
        .unwrap();
    bind_with_catalog(&db, tool, KEY, &first, std::slice::from_ref(&first))
        .await
        .unwrap();
    assert_eq!(snapshot(&db, tool).await.unwrap().model_ids, [second.id]);
    let contents = fs::read_to_string(&profile).unwrap();
    assert!(!contents.contains(KEY));
    assert!(!db
        .get_bind_record("agy")
        .unwrap()
        .unwrap()
        .record
        .contains(KEY));
    let doc: Value = serde_json::from_str(&contents).unwrap();
    let models = &doc["customModelsConfig"]["customModels"];
    assert_eq!(
        models["ofox-gemini"]["modelName"],
        "gemini-api://gemini-2.5-pro"
    );
    assert_eq!(doc["model"], models["ofox-gemini"]["label"]);
    assert_eq!(
        models["personal"]["modelName"],
        "gemini-api://gemini-personal"
    );
    let foreign = r#"{"customModelsConfig":{"customModels":[{"label":"Personal"}]}}"#;
    write(&profile, foreign);
    assert!(restore_missing(&db, tool, KEY).await.is_err());
    assert_eq!(fs::read_to_string(&profile).unwrap(), foreign);
    write(&profile, &contents);
    unbind(&db, tool, false).await.unwrap();
    assert!(agy_launch_args(&db).is_err());
    let after: Value = serde_json::from_str(&fs::read_to_string(&profile).unwrap()).unwrap();
    assert_eq!(after, serde_json::from_str::<Value>(original).unwrap());
    assert_eq!(
        fs::read_to_string(legacy).unwrap(),
        "old terminal-only profile"
    );
}

#[cfg(any(target_os = "macos", windows))]
#[tokio::test]
#[serial]
async fn claude_desktop_sealed_key_can_unbind_an_owned_profile_and_keep_unrelated_fields() {
    use base64::Engine;

    let home = crate::test_sandbox::sandbox();
    let db = Database::memory().unwrap();
    let tool = BindableTool::ClaudeDesktop;
    let first = model("anthropic/claude-haiku-5.5", "/anthropic/v1/messages");
    let second = model("anthropic/claude-sonnet-5", "/anthropic/v1/messages");
    bind_with_catalog(&db, tool, KEY, &first, std::slice::from_ref(&first))
        .await
        .unwrap();
    let path = extra::primary_path(tool, &config_dir(tool).unwrap()).unwrap();
    #[cfg(windows)]
    assert!(path.starts_with(home.home().join("AppData").join("Local").join("Claude-3p")));
    #[cfg(target_os = "macos")]
    assert!(path.starts_with(home.home().join("Library/Application Support/Claude-3p")));
    assert_eq!(
        extra::claude_profile_state().unwrap(),
        json!({"mode":"thirdParty","activeProfile":"ofox"})
    );
    let mut data = common::parse(common::read(&path).unwrap().as_deref(), Format::Json).unwrap();
    let sealed = format!(
        "__sealed__:v1:{}",
        base64::engine::general_purpose::STANDARD.encode([42; 96])
    );
    let original_url = data["inferenceGatewayBaseUrl"].clone();
    data["inferenceGatewayApiKey"] = json!(sealed);
    data["unmanaged"] = json!(true);
    fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();

    assert_eq!(
        serde_json::to_value(binding_status(&db, tool).await).unwrap()["status"],
        "credentialUnverified"
    );
    set_model(&db, tool, KEY, &second).await.unwrap();
    data["inferenceModels"] = json!([{"name": second.id}]);
    assert_eq!(
        common::parse(common::read(&path).unwrap().as_deref(), Format::Json).unwrap(),
        data
    );
    let bytes = fs::read(&path).unwrap();
    assert!(replace_key(&db, tool, KEY, "replacement").await.is_err());
    assert!(restore_missing(&db, tool, KEY).await.is_err());
    assert!(reconcile_tool_endpoint(&db, tool).await.is_err());
    let preview = unbind(&db, tool, true).await.unwrap();
    assert!(preview
        .removed_keys
        .iter()
        .any(|key| key.ends_with("inferenceGatewayApiKey")));
    assert_eq!(fs::read(&path).unwrap(), bytes);

    let meta = path.with_file_name("_meta.json");
    let registry = fs::read(&meta).unwrap();
    fs::remove_file(&meta).unwrap();
    let incomplete = binding_status(&db, tool).await;
    assert_eq!(incomplete.status, BindingStatus::Modified);
    assert!(!incomplete.missing_files.is_empty());
    assert!(restore_missing(&db, tool, KEY).await.is_err());
    assert!(unbind(&db, tool, true).await.is_err());
    assert!(unbind(&db, tool, false).await.is_err());
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert!(db.get_bind_record(tool.as_str()).unwrap().is_some());
    fs::write(&meta, registry).unwrap();

    data["inferenceGatewayBaseUrl"] = json!("https://fixture.invalid");
    let foreign = serde_json::to_vec(&data).unwrap();
    fs::write(&path, &foreign).unwrap();
    assert_eq!(
        binding_status(&db, tool).await.status,
        BindingStatus::Modified
    );
    assert!(unbind(&db, tool, false).await.is_err());
    assert_eq!(fs::read(&path).unwrap(), foreign);
    assert!(db.get_bind_record(tool.as_str()).unwrap().is_some());
    data["inferenceGatewayBaseUrl"] = original_url;
    data["inferenceGatewayApiKey"] = json!("__sealed__:v1:broken");
    fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();
    assert_eq!(
        binding_status(&db, tool).await.status,
        BindingStatus::Modified
    );
    assert!(unbind(&db, tool, false).await.is_err());
    data.as_object_mut()
        .unwrap()
        .remove("inferenceGatewayApiKey");
    fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();
    assert_eq!(
        binding_status(&db, tool).await.status,
        BindingStatus::Missing
    );
    fs::write(&path, &bytes).unwrap();
    unbind(&db, tool, false).await.unwrap();
    let remaining = common::parse(common::read(&path).unwrap().as_deref(), Format::Json).unwrap();
    assert_eq!(remaining, json!({"unmanaged":true}));
    assert!(db.get_bind_record(tool.as_str()).unwrap().is_none());

    let residual = fs::read(&path).unwrap();
    let foreign = br#"{"unmanaged":true,"inferenceGatewayBaseUrl":"https://fixture.invalid"}"#;
    fs::write(&path, foreign).unwrap();
    assert!(
        bind_with_catalog(&db, tool, KEY, &first, std::slice::from_ref(&first))
            .await
            .is_err()
    );
    assert_eq!(fs::read(&path).unwrap(), foreign);
    assert!(db.get_bind_record(tool.as_str()).unwrap().is_none());
    fs::write(&path, &residual).unwrap();
    bind_with_catalog(&db, tool, KEY, &first, std::slice::from_ref(&first))
        .await
        .unwrap();
    let mut rebound = common::parse(common::read(&path).unwrap().as_deref(), Format::Json).unwrap();
    assert_eq!(rebound["unmanaged"], true);
    rebound["inferenceGatewayApiKey"] = json!(sealed);
    rebound["inferenceModels"] = json!([{"name":"custom-model"}]);
    fs::write(&path, serde_json::to_vec(&rebound).unwrap()).unwrap();
    unbind(&db, tool, false).await.unwrap();
    assert_eq!(
        common::parse(common::read(&path).unwrap().as_deref(), Format::Json).unwrap(),
        json!({"unmanaged":true,"inferenceModels":[{"name":"custom-model"}]})
    );
    assert!(db.get_bind_record(tool.as_str()).unwrap().is_none());
    let edited_profile = fs::read(&path).unwrap();
    bind_with_catalog(&db, tool, KEY, &second, std::slice::from_ref(&second))
        .await
        .unwrap();
    let mut rebound = common::parse(common::read(&path).unwrap().as_deref(), Format::Json).unwrap();
    assert_eq!(rebound["inferenceModels"], json!([{"name":second.id}]));
    rebound["inferenceGatewayApiKey"] = json!(sealed);
    fs::write(&path, serde_json::to_vec(&rebound).unwrap()).unwrap();
    unbind(&db, tool, false).await.unwrap();
    assert_eq!(
        common::parse(common::read(&path).unwrap().as_deref(), Format::Json).unwrap(),
        serde_json::from_slice::<Value>(&edited_profile).unwrap()
    );
    assert!(db.get_bind_record(tool.as_str()).unwrap().is_none());
}

#[cfg(any(target_os = "macos", windows))]
#[tokio::test]
#[serial]
async fn claude_desktop_unbind_removes_a_sealed_managed_profile_and_keeps_another_active_profile() {
    use base64::Engine;

    let _home = crate::test_sandbox::sandbox();
    let db = Database::memory().unwrap();
    let tool = BindableTool::ClaudeDesktop;
    let path = extra::primary_path(tool, &config_dir(tool).unwrap()).unwrap();
    let registry = path.with_file_name("_meta.json");
    let original_registry = json!({
        "entries": [{"name":"Personal","id":"personal"}],
        "appliedId":"personal"
    });
    write(&registry, &original_registry.to_string());
    let first = model("anthropic/claude-haiku-5.5", "/anthropic/v1/messages");
    bind_with_catalog(&db, tool, KEY, &first, std::slice::from_ref(&first))
        .await
        .unwrap();
    let mut profile: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    profile["inferenceGatewayApiKey"] = json!(format!(
        "__sealed__:v1:{}",
        base64::engine::general_purpose::STANDARD.encode([7; 96]),
    ));
    let sealed_bytes = serde_json::to_vec(&profile).unwrap();
    fs::write(&path, &sealed_bytes).unwrap();
    let mut active: Value = serde_json::from_slice(&fs::read(&registry).unwrap()).unwrap();
    active["appliedId"] = json!("personal");
    fs::write(&registry, serde_json::to_vec(&active).unwrap()).unwrap();

    let preview = unbind(&db, tool, true).await.unwrap();
    assert!(preview.files_removed.contains(&path.display().to_string()));
    assert_eq!(fs::read(&path).unwrap(), sealed_bytes);
    unbind(&db, tool, false).await.unwrap();
    assert!(!path.exists());
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&registry).unwrap()).unwrap(),
        original_registry
    );
    assert_eq!(
        extra::claude_profile_state().unwrap(),
        json!({"mode":"thirdParty","activeProfile":"other"})
    );
    assert!(db.get_bind_record(tool.as_str()).unwrap().is_none());
}

const PROFILE:&str="# Your patch layer for this dsh profile.\n- id: llm-deepseek\n  config:\n    apiKeyEnv: DEEPSEEK_API_KEY\n    thinking: enabled\n- id: llm-pi-ai\n  name: \"@deepseek-ai/dsh-llm-pi-ai\"\n  config:\n    providers:\n      mine:\n        displayName: Mine\n        apiKeyEnv: MINE_API_KEY\n        api: openai-completions\n        baseURL: https://mine.example/v1\n        models:\n          - id: m1\n";

#[test]
#[serial]
fn resolver_uses_native_overrides_and_refuses_relative_paths() {
    let h = Home::new();
    assert_eq!(config_dir(BindableTool::Pi).unwrap(), h.pi(""));
    std::env::set_var("PI_CODING_AGENT_DIR", "~/pi custom");
    assert_eq!(
        config_dir(BindableTool::Pi).unwrap(),
        h.dir.path().join("pi custom")
    );
    std::env::set_var("DSH_HOME", h.dir.path().join("custom dsh"));
    assert_eq!(
        config_dir(BindableTool::Dsh).unwrap(),
        h.dir.path().join("custom dsh")
    );
    std::env::set_var("DSH_HOME", "relative");
    assert!(config_dir(BindableTool::Dsh).is_err());
}

#[tokio::test]
#[serial]
async fn pi_native_protocols_scope_and_precise_restore() {
    let h = Home::new();
    let db = Database::memory().unwrap();
    let all = catalog();
    let original="{\n // my custom scope\n \"enabledModels\": [\"anthropic/*:high\"],\n \"theme\": \"mine\"\n}\n";
    write(&h.pi("settings.json"), original);
    bind_with_catalog(&db, BindableTool::Pi, KEY, &all[0], &all)
        .await
        .unwrap();
    let settings = common::parse(
        Some(&fs::read_to_string(h.pi("settings.json")).unwrap()),
        Format::Json,
    )
    .unwrap();
    assert_eq!(
        settings["enabledModels"],
        json!(["anthropic/*:high", "ofox-pi/deepseek/chat"])
    );
    let models = common::parse(
        Some(&fs::read_to_string(h.pi("models.json")).unwrap()),
        Format::Json,
    )
    .unwrap();
    assert_eq!(
        models["providers"]["ofox-pi"]["models"][1]["api"],
        "openai-responses"
    );
    assert_eq!(
        models["providers"]["ofox-pi"]["models"][2]["baseUrl"],
        crate::ofox_endpoints::anthropic_base_url()
    );
    assert!(models["providers"]["ofox-pi"]["models"][0]
        .get("contextWindow")
        .is_none());
    let snap = snapshot(&db, BindableTool::Pi).await.unwrap();
    assert_eq!(snap.model_ids, ["deepseek/chat"]);
    assert!(!serde_json::to_string(&snap).unwrap().contains(KEY));
    set_model(&db, BindableTool::Pi, KEY, &all[1])
        .await
        .unwrap();
    assert_eq!(
        snapshot(&db, BindableTool::Pi).await.unwrap().model_ids,
        ["openai/response"]
    );
    unbind(&db, BindableTool::Pi, false).await.unwrap();
    assert_eq!(fs::read_to_string(h.pi("settings.json")).unwrap(), original);
    assert!(!h.pi("models.json").exists());
}

#[tokio::test]
#[serial]
async fn pi_preserves_user_scope_additions_and_reports_auth_conflicts() {
    let h = Home::new();
    let db = Database::memory().unwrap();
    let all = catalog();
    write(&h.pi("settings.json"), "{\"enabledModels\":[\"mine/*\"]}");
    bind_with_catalog(&db, BindableTool::Pi, KEY, &all[0], &all)
        .await
        .unwrap();
    let mut settings = common::parse(
        common::read(&h.pi("settings.json")).unwrap().as_deref(),
        Format::Json,
    )
    .unwrap();
    settings["enabledModels"]
        .as_array_mut()
        .unwrap()
        .push(json!("another/*:low"));
    settings["theme"] = json!("new");
    write(
        &h.pi("settings.json"),
        &serde_json::to_string(&settings).unwrap(),
    );
    unbind(&db, BindableTool::Pi, false).await.unwrap();
    let settings = common::parse(
        common::read(&h.pi("settings.json")).unwrap().as_deref(),
        Format::Json,
    )
    .unwrap();
    assert_eq!(
        settings["enabledModels"],
        json!(["mine/*", "another/*:low"])
    );
    assert_eq!(settings["theme"], "new");
    write(
        &h.pi("auth.json"),
        "{\"ofox-pi\":{\"type\":\"api_key\",\"key\":\"personal\"}}",
    );
    assert!(bind_with_catalog(&db, BindableTool::Pi, KEY, &all[0], &all)
        .await
        .is_err());
    assert!(!h.pi("models.json").exists());
}

#[tokio::test]
#[serial]
async fn dsh_profiles_routes_credentials_and_model_scope_undo() {
    let h = Home::new();
    let db = Database::memory().unwrap();
    let all = catalog();
    let web = h.dsh("profiles/web/cordis.patch.yml");
    let tui = h.dsh("profiles/tui/cordis.patch.yml");
    write(&web, PROFILE);
    write(&tui, "# TUI profile\n[]\n");
    let meta="# Enable bundled plugins\n- id: llm-pi-ai\n  disabled: false\n- id: agent-default-model\n  disabled: false\n";
    write(&h.dsh("cordis.patch.yml"), meta);
    let creds="version: 1\nrefs:\n  # unrelated ref comment\n  MINE_API_KEY: mine\nrecords:\n  llm-pi-ai/bedrock:\n    kind: api-key\n    env: {AWS_PROFILE: prod}\n";
    write(&h.dsh(".credentials.yaml"), creds);
    bind_with_catalog(&db, BindableTool::Dsh, KEY, &all[0], &all)
        .await
        .unwrap();
    assert_eq!(fs::read_to_string(h.dsh("cordis.patch.yml")).unwrap(), meta);
    let value = dsh::patch_for_test(&web);
    assert_eq!(
        value["llm-pi-ai"]["config"]["providers"]["mine"]["baseURL"],
        "https://mine.example/v1"
    );
    assert_eq!(
        value["llm-pi-ai"]["config"]["providers"]["ofox-dsh-responses"]["models"][0]["id"],
        "openai/response"
    );
    assert_eq!(
        value["llm-pi-ai"]["config"]["providers"]["ofox-dsh-anthropic"]["baseURL"],
        crate::ofox_endpoints::anthropic_base_url()
    );
    assert!(fs::read_to_string(h.dsh(".credentials.yaml"))
        .unwrap()
        .contains("# unrelated ref comment"));
    let mut value = value;
    value["agent-default-model"]["config"]["provider"] = json!("ofox-dsh-responses");
    value["agent-default-model"]["config"]["model"] = json!("openai/response");
    let current = fs::read_to_string(&web).unwrap();
    let before = common::parse(Some(&current), Format::Patch).unwrap();
    write(
        &web,
        &common::render(&current, Format::Patch, &before, &value).unwrap(),
    );
    assert_eq!(
        binding_status(&db, BindableTool::Dsh).await.status,
        BindingStatus::Configured
    );
    let old = snapshot(&db, BindableTool::Dsh).await.unwrap();
    assert_eq!(old.model_ids.len(), 2);
    set_model(&db, BindableTool::Dsh, KEY, &all[2])
        .await
        .unwrap();
    restore_scope_models(&db, BindableTool::Dsh, KEY, &old.scope_models, &all)
        .await
        .unwrap();
    assert_eq!(
        snapshot(&db, BindableTool::Dsh).await.unwrap().scope_models,
        old.scope_models
    );
    write(&h.dsh("profiles/new/cordis.patch.yml"), "[]\n");
    set_model(&db, BindableTool::Dsh, KEY, &all[1])
        .await
        .unwrap();
    assert_eq!(
        fs::read_to_string(h.dsh("profiles/new/cordis.patch.yml")).unwrap(),
        "[]\n"
    );
    unbind(&db, BindableTool::Dsh, false).await.unwrap();
    assert_eq!(fs::read_to_string(&web).unwrap(), PROFILE);
    assert_eq!(fs::read_to_string(&tui).unwrap(), "# TUI profile\n[]\n");
    assert_eq!(
        fs::read_to_string(h.dsh(".credentials.yaml")).unwrap(),
        creds
    );
    assert!(!h.dsh(".env").exists());
}

#[tokio::test]
#[serial]
async fn missing_recovery_key_rotation_region_and_conflicts() {
    let h = Home::new();
    let db = Database::memory().unwrap();
    let all = catalog();
    bind_with_catalog(&db, BindableTool::Pi, KEY, &all[0], &all)
        .await
        .unwrap();
    let before = revision_material(&db, BindableTool::Pi).unwrap();
    fs::remove_file(h.pi("settings.json")).unwrap();
    assert_eq!(
        binding_status(&db, BindableTool::Pi).await.status,
        BindingStatus::Missing
    );
    restore_missing(&db, BindableTool::Pi, KEY).await.unwrap();
    replace_key(&db, BindableTool::Pi, KEY, "sk-of-NEW")
        .await
        .unwrap();
    assert_ne!(revision_material(&db, BindableTool::Pi).unwrap(), before);
    for apex in ["ofox.io", "ofox.ai"] {
        crate::settings::mutate_settings(|s| s.ofox_apex = Some(apex.into())).unwrap();
        reconcile_endpoints(&db).await.unwrap();
        let config = common::parse(
            common::read(&h.pi("models.json")).unwrap().as_deref(),
            Format::Json,
        )
        .unwrap();
        assert_eq!(
            config["providers"]["ofox-pi"]["baseUrl"],
            crate::ofox_endpoints::openai_v1_base_url()
        );
        assert_eq!(
            config["providers"]["ofox-pi"]["models"][2]["baseUrl"],
            crate::ofox_endpoints::anthropic_base_url()
        );
    }
    let mut config = common::parse(
        common::read(&h.pi("models.json")).unwrap().as_deref(),
        Format::Json,
    )
    .unwrap();
    config["providers"]["ofox-pi"]["baseUrl"] = json!("https://user.example/v1");
    write(
        &h.pi("models.json"),
        &serde_json::to_string(&config).unwrap(),
    );
    let preserved = fs::read_to_string(h.pi("models.json")).unwrap();
    assert!(reconcile_endpoints(&db).await.is_err());
    assert!(replace_key(&db, BindableTool::Pi, "sk-of-NEW", "other")
        .await
        .is_err());
    assert_eq!(fs::read_to_string(h.pi("models.json")).unwrap(), preserved);
}

#[tokio::test]
#[serial]
async fn dsh_rejects_unknown_or_shadowing_credentials_without_partial_write() {
    let h = Home::new();
    let db = Database::memory().unwrap();
    let all = catalog();
    let profile = h.dsh("profiles/web/cordis.patch.yml");
    write(&profile, PROFILE);
    for credentials in [
        "OFOX_DSH_API_KEY: personal\n",
        "version: 2\nrefs: {}\n",
        "version: 1\nrefs:\n  OFOX_DSH_API_KEY: personal\n",
    ] {
        write(&h.dsh(".credentials.yaml"), credentials);
        assert!(
            bind_with_catalog(&db, BindableTool::Dsh, KEY, &all[0], &all)
                .await
                .is_err()
        );
        assert_eq!(fs::read_to_string(&profile).unwrap(), PROFILE);
        assert!(!h.dsh(".env").exists());
    }
}

const DSH_01_SETTINGS: &str =
    "agent-default-model:\n  provider: ofox\n  model: anthropic/claude-opus-4.6\n";

#[tokio::test]
#[serial]
async fn dsh_01_settings_yaml_refuses_bind_without_writing() {
    let h = Home::new();
    let db = Database::memory().unwrap();
    let all = catalog();
    let profile = h.dsh("profiles/web/cordis.patch.yml");
    write(&profile, PROFILE);
    write(&h.dsh("settings.yaml"), DSH_01_SETTINGS);

    assert_eq!(
        validate_bind(&db, BindableTool::Dsh, &all[0], &all)
            .await
            .unwrap_err(),
        dsh::UPGRADE_HINT
    );
    let error = bind_with_catalog(&db, BindableTool::Dsh, KEY, &all[0], &all)
        .await
        .unwrap_err();
    assert_eq!(error, dsh::UPGRADE_HINT);
    assert_eq!(fs::read_to_string(&profile).unwrap(), PROFILE);
    assert_eq!(
        fs::read_to_string(h.dsh("settings.yaml")).unwrap(),
        DSH_01_SETTINGS
    );
    assert!(!h.dsh(".env").exists());
}

#[tokio::test]
#[serial]
async fn dsh_settings_yaml_imported_by_02_does_not_block() {
    let h = Home::new();
    let db = Database::memory().unwrap();
    let all = catalog();
    write(&h.dsh("profiles/web/cordis.patch.yml"), PROFILE);
    write(&h.dsh("settings.yaml.imported"), DSH_01_SETTINGS);

    bind_with_catalog(&db, BindableTool::Dsh, KEY, &all[0], &all)
        .await
        .unwrap();
    assert_eq!(
        binding_status(&db, BindableTool::Dsh).await.status,
        BindingStatus::Configured
    );
}

#[tokio::test]
#[serial]
async fn dsh_01_settings_yaml_after_bind_reports_the_upgrade() {
    let h = Home::new();
    let db = Database::memory().unwrap();
    let all = catalog();
    write(&h.dsh("profiles/web/cordis.patch.yml"), PROFILE);
    bind_with_catalog(&db, BindableTool::Dsh, KEY, &all[0], &all)
        .await
        .unwrap();
    write(&h.dsh("settings.yaml"), DSH_01_SETTINGS);

    let status = binding_status(&db, BindableTool::Dsh).await;
    assert_eq!(status.status, BindingStatus::Modified);
    assert_eq!(status.message.as_deref(), Some(dsh::UPGRADE_HINT));
}

/// What dsh 0.2 does when a model is picked: save it as the running profile's default.
fn pick_in_dsh(profile: &Path, provider: &str, model: &str, extra: Option<Value>) {
    let current = fs::read_to_string(profile).unwrap();
    let before = common::parse(Some(&current), Format::Patch).unwrap();
    let mut value = before.clone();
    value["agent-default-model"]["config"]["provider"] = json!(provider);
    value["agent-default-model"]["config"]["model"] = json!(model);
    if let Some(entry) = extra {
        value["llm-pi-ai"]["config"]["providers"][provider]["models"]
            .as_array_mut()
            .unwrap()
            .push(entry);
    }
    write(
        profile,
        &common::render(&current, Format::Patch, &before, &value).unwrap(),
    );
}
fn default_model(profile: &Path) -> (Value, Value) {
    let value = dsh::patch_for_test(profile);
    let config = &value["agent-default-model"]["config"];
    (config["provider"].clone(), config["model"].clone())
}

#[tokio::test]
#[serial]
async fn dsh_model_picked_in_one_profile_is_followed_and_synced() {
    let h = Home::new();
    let db = Database::memory().unwrap();
    let all = catalog();
    let web = h.dsh("profiles/web/cordis.patch.yml");
    let headless = h.dsh("profiles/headless/cordis.patch.yml");
    write(&web, PROFILE);
    write(&headless, "# headless\n[]\n");
    bind_with_catalog(&db, BindableTool::Dsh, KEY, &all[0], &all)
        .await
        .unwrap();

    pick_in_dsh(&web, "ofox-dsh-responses", "openai/response", None);
    let (_, native, _) = model_snapshot(&db, BindableTool::Dsh).await.unwrap();

    assert_eq!(native.observed_model.as_deref(), Some("openai/response"));
    assert_eq!(
        default_model(&headless),
        (json!("ofox-dsh-responses"), json!("openai/response"))
    );
    assert_eq!(
        binding_status(&db, BindableTool::Dsh).await.status,
        BindingStatus::Configured
    );
    unbind(&db, BindableTool::Dsh, false).await.unwrap();
    assert_eq!(fs::read_to_string(&web).unwrap(), PROFILE);
    assert_eq!(fs::read_to_string(&headless).unwrap(), "# headless\n[]\n");
}

#[tokio::test]
#[serial]
async fn dsh_unchanged_profiles_are_not_rewritten_on_refresh() {
    let h = Home::new();
    let db = Database::memory().unwrap();
    let all = catalog();
    let web = h.dsh("profiles/web/cordis.patch.yml");
    write(&web, PROFILE);
    write(&h.dsh("profiles/headless/cordis.patch.yml"), "[]\n");
    bind_with_catalog(&db, BindableTool::Dsh, KEY, &all[0], &all)
        .await
        .unwrap();
    let revision = revision_material(&db, BindableTool::Dsh).unwrap();

    model_snapshot(&db, BindableTool::Dsh).await.unwrap();

    assert_eq!(revision_material(&db, BindableTool::Dsh).unwrap(), revision);
}

#[tokio::test]
#[serial]
async fn dsh_profiles_changed_to_different_models_follow_web() {
    let h = Home::new();
    let db = Database::memory().unwrap();
    let all = catalog();
    let web = h.dsh("profiles/web/cordis.patch.yml");
    let headless = h.dsh("profiles/headless/cordis.patch.yml");
    write(&web, PROFILE);
    write(&headless, "[]\n");
    bind_with_catalog(&db, BindableTool::Dsh, KEY, &all[0], &all)
        .await
        .unwrap();

    pick_in_dsh(&headless, "ofox-dsh-anthropic", "anthropic/claude", None);
    pick_in_dsh(&web, "ofox-dsh-responses", "openai/response", None);
    let (_, native, _) = model_snapshot(&db, BindableTool::Dsh).await.unwrap();

    assert_eq!(native.observed_model.as_deref(), Some("openai/response"));
    assert_eq!(
        default_model(&headless),
        (json!("ofox-dsh-responses"), json!("openai/response"))
    );
}

#[tokio::test]
#[serial]
async fn dsh_model_added_in_one_profile_is_copied_to_the_others() {
    let h = Home::new();
    let db = Database::memory().unwrap();
    let all = catalog();
    let web = h.dsh("profiles/web/cordis.patch.yml");
    let headless = h.dsh("profiles/headless/cordis.patch.yml");
    write(&web, PROFILE);
    write(&headless, "[]\n");
    bind_with_catalog(&db, BindableTool::Dsh, KEY, &all[0], &all)
        .await
        .unwrap();

    let extra = json!({"id": "openai/extra", "name": "Extra"});
    pick_in_dsh(
        &web,
        "ofox-dsh-responses",
        "openai/extra",
        Some(extra.clone()),
    );
    model_snapshot(&db, BindableTool::Dsh).await.unwrap();

    let value = dsh::patch_for_test(&headless);
    let models = value["llm-pi-ai"]["config"]["providers"]["ofox-dsh-responses"]["models"]
        .as_array()
        .unwrap();
    assert!(models.contains(&extra));
    assert_eq!(
        default_model(&headless),
        (json!("ofox-dsh-responses"), json!("openai/extra"))
    );
}

#[tokio::test]
#[serial]
async fn dsh_multiline_flow_credential_refs_bind_and_restore_exactly() {
    let h = Home::new();
    let db = Database::memory().unwrap();
    let all = catalog();
    write(&h.dsh("profiles/web/cordis.patch.yml"), "# web\n[]\n");
    // dsh 0.1.2 writes `refs` as a flow mapping spread over several lines.
    let creds = "version: 1\nrecords:\n  client-connection/browser-session:\n    kind: secret\n    payload:\n      version: 1\n      secret: browser\nrefs:\n  {\n    OFOX_API_KEY: older\n  }\n";
    write(&h.dsh(".credentials.yaml"), creds);
    bind_with_catalog(&db, BindableTool::Dsh, KEY, &all[0], &all)
        .await
        .unwrap();
    let text = fs::read_to_string(h.dsh(".credentials.yaml")).unwrap();
    let bound = common::parse(Some(&text), Format::YamlMap).unwrap();
    assert_eq!(bound["refs"]["OFOX_API_KEY"], "older");
    assert_eq!(bound["refs"]["OFOX_DSH_API_KEY"], KEY);
    assert_eq!(
        bound["records"]["client-connection/browser-session"]["payload"]["secret"],
        "browser"
    );
    assert!(text.starts_with("version: 1\nrecords:\n  client-connection/browser-session:\n"));
    unbind(&db, BindableTool::Dsh, false).await.unwrap();
    assert_eq!(
        fs::read_to_string(h.dsh(".credentials.yaml")).unwrap(),
        creds
    );
}

#[test]
#[serial]
fn absent_native_revision_and_new_tool_metadata_are_safe() {
    let _h = Home::new();
    let db = Database::memory().unwrap();
    for tool in [BindableTool::Pi, BindableTool::Dsh] {
        assert_eq!(revision_material(&db, tool).unwrap()["absent"], true);
        assert_eq!(
            serde_json::from_str::<BindableTool>(&serde_json::to_string(&tool).unwrap()).unwrap(),
            tool
        );
        assert_eq!(tool.as_str().parse::<BindableTool>().unwrap(), tool);
    }
    assert!("pi".parse::<crate::app_config::AppType>().is_err());
}

#[tokio::test]
#[serial]
async fn dsh_duplicate_config_rows_comment_only_and_flow_patches() {
    let h = Home::new();
    let db = Database::memory().unwrap();
    let all = catalog();
    let web = h.dsh("profiles/web/cordis.patch.yml");
    let duplicate="# Duplicate entries are full-field overlays\n- insert: # keep extension\n    - id: user-extension\n      name: user-plugin\n- id: llm-pi-ai\n  config:\n    providers:\n      older: {baseURL: https://old.example}\n- id: llm-pi-ai\n  config: # keep my config comment\n    providers:\n      mine: # keep my provider comment\n        baseURL: https://mine.example/v1\n- id: llm-pi-ai\n  disabled: false\n";
    write(&web, duplicate);
    let comment = h.dsh("profiles/desktop/cordis.patch.yml");
    write(&comment, "# Your patch layer for this dsh profile.\n");
    let flow = h.dsh("profiles/tui/cordis.patch.yml");
    write(&flow,"# flow patch\n[{id: agent-default-model, config: {provider: deepseek-official, model: old}}]\n");
    bind_with_catalog(&db, BindableTool::Dsh, KEY, &all[0], &all)
        .await
        .unwrap();
    let text = fs::read_to_string(&web).unwrap();
    assert!(text.contains(
        "- insert: # keep extension\n    - id: user-extension\n      name: user-plugin\n"
    ));
    assert!(text.contains("# keep my config comment"));
    assert!(text.contains("# keep my provider comment"));
    assert!(text.contains("older: {baseURL: https://old.example}"));
    let value = dsh::patch_for_test(&web);
    assert!(value["llm-pi-ai"]["config"]["providers"]
        .get("older")
        .is_none());
    assert_eq!(
        value["llm-pi-ai"]["config"]["providers"]["mine"]["baseURL"],
        "https://mine.example/v1"
    );
    assert_eq!(value["llm-pi-ai"]["disabled"], false);
    unbind(&db, BindableTool::Dsh, false).await.unwrap();
    assert_eq!(fs::read_to_string(&web).unwrap(), duplicate);
    assert_eq!(
        fs::read_to_string(&comment).unwrap(),
        "# Your patch layer for this dsh profile.\n"
    );
    assert_eq!(fs::read_to_string(&flow).unwrap(),"# flow patch\n[{id: agent-default-model, config: {provider: deepseek-official, model: old}}]\n");
}

#[tokio::test]
#[serial]
async fn dsh_home_config_overlays_are_owned_only_when_present_at_bind() {
    let h = Home::new();
    let db = Database::memory().unwrap();
    let all = catalog();
    write(&h.dsh("profiles/web/cordis.patch.yml"), "[]\n");
    let home="# Shared choice\n- id: agent-default-model\n  config:\n    provider: deepseek-official\n    model: old\n    reasoningEffort: low\n- id: llm-pi-ai\n  config:\n    providers:\n      mine: {baseURL: https://mine.example/v1}\n";
    write(&h.dsh("cordis.patch.yml"), home);
    bind_with_catalog(&db, BindableTool::Dsh, KEY, &all[0], &all)
        .await
        .unwrap();
    let snapshot = snapshot(&db, BindableTool::Dsh).await.unwrap();
    assert_eq!(snapshot.scope_models.len(), 2);
    set_model(&db, BindableTool::Dsh, KEY, &all[1])
        .await
        .unwrap();
    let value = dsh::patch_for_test(&h.dsh("cordis.patch.yml"));
    assert_eq!(
        value["agent-default-model"]["config"]["model"],
        "openai/response"
    );
    assert_eq!(
        value["agent-default-model"]["config"]["reasoningEffort"],
        "low"
    );
    unbind(&db, BindableTool::Dsh, false).await.unwrap();
    assert_eq!(fs::read_to_string(h.dsh("cordis.patch.yml")).unwrap(), home);
}

#[tokio::test]
#[serial]
async fn dsh_region_restart_rotation_recovery_and_store_precedence() {
    let h = Home::new();
    let db = Database::memory().unwrap();
    let all = catalog();
    let profile = h.dsh("profiles/web/cordis.patch.yml");
    write(&profile, PROFILE);
    bind_with_catalog(&db, BindableTool::Dsh, KEY, &all[2], &all)
        .await
        .unwrap();
    for apex in ["ofox.io", "ofox.ai"] {
        crate::settings::mutate_settings(|s| s.ofox_apex = Some(apex.into())).unwrap();
        reconcile_endpoints(&db).await.unwrap();
        let loaded = common::load(&db, "dsh").unwrap().unwrap();
        assert_eq!(
            health(&loaded, BindableTool::Dsh).unwrap().status,
            BindingStatus::Configured
        );
        let value = dsh::patch_for_test(&profile);
        for (route, api) in dsh::routes_for_test() {
            assert_eq!(
                value["llm-pi-ai"]["config"]["providers"][route]["baseURL"],
                url(api)
            );
        }
        assert!(!reconcile_endpoints(&db).await.unwrap());
    }
    replace_key(&db, BindableTool::Dsh, KEY, "sk-of-ROTATED")
        .await
        .unwrap();
    let credentials = common::parse(
        common::read(&h.dsh(".credentials.yaml"))
            .unwrap()
            .as_deref(),
        Format::YamlMap,
    )
    .unwrap();
    assert_eq!(credentials["refs"]["OFOX_DSH_API_KEY"], "sk-of-ROTATED");
    assert_eq!(
        common::parse(
            common::read(&h.dsh(".env")).unwrap().as_deref(),
            Format::Env
        )
        .unwrap()["OFOX_DSH_API_KEY"],
        "sk-of-ROTATED"
    );
    fs::remove_file(&profile).unwrap();
    fs::remove_file(h.dsh(".credentials.yaml")).unwrap();
    assert_eq!(
        binding_status(&db, BindableTool::Dsh).await.status,
        BindingStatus::Missing
    );
    restore_missing(&db, BindableTool::Dsh, "sk-of-ROTATED")
        .await
        .unwrap();
    assert_eq!(
        snapshot(&db, BindableTool::Dsh).await.unwrap().model_ids,
        ["anthropic/claude"]
    );
    assert_eq!(
        binding_status(&db, BindableTool::Dsh).await.status,
        BindingStatus::Configured
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(h.dsh(".credentials.yaml"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
    write(
        &h.dsh(".credentials.yaml"),
        "version: 1\nrefs:\n  OFOX_DSH_API_KEY: personal-shadow\n",
    );
    let preserved = fs::read_to_string(&profile).unwrap();
    assert_eq!(
        binding_status(&db, BindableTool::Dsh).await.status,
        BindingStatus::Modified
    );
    assert!(replace_key(&db, BindableTool::Dsh, "sk-of-ROTATED", "next")
        .await
        .is_err());
    assert!(reconcile_endpoints(&db).await.is_err());
    assert_eq!(fs::read_to_string(&profile).unwrap(), preserved);
}

#[test]
#[serial]
fn file_write_and_database_failures_compensate_every_native_file() {
    let h = Home::new();
    let all = catalog();
    let directory = config_dir(BindableTool::Pi).unwrap();
    write(&h.pi("settings.json"), "{\"theme\":\"mine\"}\n");
    let mut record = pi::plan(&directory, KEY, &all[0], &all, None).unwrap();
    record.files.reverse();
    let db = Database::memory().unwrap();
    fs::create_dir_all(h.pi("models.json")).unwrap();
    assert!(common::commit(&db, "pi", &record).is_err());
    assert_eq!(
        fs::read_to_string(h.pi("settings.json")).unwrap(),
        "{\"theme\":\"mine\"}\n"
    );
    assert!(db.get_bind_record("pi").unwrap().is_none());
    fs::remove_dir(h.pi("models.json")).unwrap();
    // Real SQLite failure after both external files have been written.
    db.conn.lock().unwrap().execute_batch("CREATE TRIGGER native_record_failure BEFORE INSERT ON ofox_bind_snapshot BEGIN SELECT RAISE(ABORT, 'fixture failure'); END;").unwrap();
    assert!(common::commit(&db, "pi", &record).is_err());
    assert_eq!(
        fs::read_to_string(h.pi("settings.json")).unwrap(),
        "{\"theme\":\"mine\"}\n"
    );
    assert!(!h.pi("models.json").exists());
    assert!(db.get_bind_record("pi").unwrap().is_none());
}

#[tokio::test]
#[serial]
async fn pi_recovery_restores_all_deleted_files_and_scope_patterns_need_no_additions() {
    let h = Home::new();
    let db = Database::memory().unwrap();
    let all = catalog();
    write(
        &h.pi("settings.json"),
        "{\"enabledModels\":[\"OFOX-PI/*/*:high\"]}\n",
    );
    bind_with_catalog(&db, BindableTool::Pi, KEY, &all[0], &all)
        .await
        .unwrap();
    assert_eq!(
        common::parse(
            common::read(&h.pi("settings.json")).unwrap().as_deref(),
            Format::Json
        )
        .unwrap()["enabledModels"],
        json!(["OFOX-PI/*/*:high"])
    );
    fs::remove_file(h.pi("settings.json")).unwrap();
    fs::remove_file(h.pi("models.json")).unwrap();
    restore_missing(&db, BindableTool::Pi, KEY).await.unwrap();
    assert_eq!(
        binding_status(&db, BindableTool::Pi).await.status,
        BindingStatus::Configured
    );
    assert_eq!(
        snapshot(&db, BindableTool::Pi).await.unwrap().model_ids,
        ["deepseek/chat"]
    );
    unbind(&db, BindableTool::Pi, false).await.unwrap();
    write(&h.pi("settings.json"), "{}\n");
    bind_with_catalog(&db, BindableTool::Pi, KEY, &all[0], &all)
        .await
        .unwrap();
    assert!(common::parse(
        common::read(&h.pi("settings.json")).unwrap().as_deref(),
        Format::Json
    )
    .unwrap()
    .get("enabledModels")
    .is_none());
}

#[test]
#[serial]
fn settings_roundtrip_retains_legacy_and_native_key_metadata() {
    let _h = Home::new();
    let mut settings = crate::settings::AppSettings::default();
    for tool in [
        BindableTool::Claude,
        BindableTool::Codex,
        BindableTool::Gemini,
        BindableTool::OpenCode,
        BindableTool::OpenClaw,
        BindableTool::Hermes,
        BindableTool::WorkBuddy,
        BindableTool::Dsh,
        BindableTool::Pi,
    ] {
        settings.ofox_api_keys.push(crate::settings::ApiKeyMeta {
            tool,
            key_id: format!("id-{}", tool.as_str()),
            name: None,
            alias: None,
            key_start: None,
            created_at: 1,
            last_used_at: None,
            owner: None,
            revoked: false,
        });
    }
    let encoded = serde_json::to_string(&settings).unwrap();
    let restored: crate::settings::AppSettings = serde_json::from_str(&encoded).unwrap();
    assert_eq!(restored.ofox_api_keys, settings.ofox_api_keys);
}

#[tokio::test]
#[serial]
async fn a_key_store_failure_rolls_back_native_files_record_and_metadata() {
    use crate::ofox_secret::{SecretStore, Slot};
    struct FailNew(crate::ofox_secret::InMemoryStore);
    impl SecretStore for FailNew {
        fn load(&self, slot: Slot) -> Result<Option<String>, String> {
            self.0.load(slot)
        }
        fn save(&self, slot: Slot, value: &str) -> Result<(), String> {
            if value == "sk-of-FAIL" {
                Err("fixture keychain unavailable".into())
            } else {
                self.0.save(slot, value)
            }
        }
        fn clear(&self, slot: Slot) -> Result<(), String> {
            self.0.clear(slot)
        }
    }
    let h = Home::new();
    let db = Database::memory().unwrap();
    let all = catalog();
    bind_with_catalog(&db, BindableTool::Pi, KEY, &all[0], &all)
        .await
        .unwrap();
    let store: std::sync::Arc<dyn SecretStore> =
        std::sync::Arc::new(FailNew(crate::ofox_secret::InMemoryStore::new()));
    store
        .save(
            Slot::ApiKey {
                tool: BindableTool::Pi,
            },
            KEY,
        )
        .unwrap();
    let meta = crate::settings::ApiKeyMeta {
        tool: BindableTool::Pi,
        key_id: "old-id".into(),
        name: None,
        alias: None,
        key_start: None,
        created_at: 1,
        last_used_at: None,
        owner: None,
        revoked: false,
    };
    crate::settings::upsert_api_key_meta(meta.clone()).unwrap();
    let before = fs::read_to_string(h.pi("models.json")).unwrap();
    let revision = revision_material(&db, BindableTool::Pi).unwrap();
    assert!(replace_key_with_metadata(
        &db,
        BindableTool::Pi,
        KEY,
        "sk-of-FAIL",
        crate::settings::ApiKeyMeta {
            key_id: "new-id".into(),
            ..meta.clone()
        },
        &store
    )
    .await
    .is_err());
    assert_eq!(fs::read_to_string(h.pi("models.json")).unwrap(), before);
    assert_eq!(revision_material(&db, BindableTool::Pi).unwrap(), revision);
    assert_eq!(
        store
            .load(Slot::ApiKey {
                tool: BindableTool::Pi
            })
            .unwrap()
            .as_deref(),
        Some(KEY)
    );
    assert_eq!(
        crate::settings::get_api_key_meta(BindableTool::Pi),
        Some(meta)
    );
}

#[tokio::test]
#[serial]
async fn unplanned_files_preserve_post_bind_edits_during_model_key_region_and_undo() {
    let h = Home::new();
    let db = Database::memory().unwrap();
    let all = catalog();
    write(&h.dsh("profiles/web/cordis.patch.yml"), PROFILE);
    bind_with_catalog(&db, BindableTool::Dsh, KEY, &all[0], &all)
        .await
        .unwrap();
    let old = snapshot(&db, BindableTool::Dsh).await.unwrap();
    let env_path = h.dsh(".env");
    let creds_path = h.dsh(".credentials.yaml");
    let mut env = fs::read_to_string(&env_path).unwrap();
    env.push_str("FOO=bar\n");
    write(&env_path, &env);
    let mut creds = fs::read_to_string(&creds_path).unwrap();
    creds.push_str("records:\n  extra: {kind: api-key}\n");
    write(&creds_path, &creds);
    set_model(&db, BindableTool::Dsh, KEY, &all[1])
        .await
        .unwrap();
    restore_scope_models(&db, BindableTool::Dsh, KEY, &old.scope_models, &all)
        .await
        .unwrap();
    assert_eq!(fs::read_to_string(&env_path).unwrap(), env);
    assert_eq!(fs::read_to_string(&creds_path).unwrap(), creds);
    replace_key(&db, BindableTool::Dsh, KEY, "sk-of-D2")
        .await
        .unwrap();
    assert!(fs::read_to_string(&env_path).unwrap().contains("FOO=bar"));
    assert!(fs::read_to_string(&creds_path)
        .unwrap()
        .contains("extra: {kind: api-key}"));
    crate::settings::mutate_settings(|s| s.ofox_apex = Some("ofox.io".into())).unwrap();
    reconcile_endpoints(&db).await.unwrap();
    assert!(fs::read_to_string(&env_path).unwrap().contains("FOO=bar"));
    assert!(fs::read_to_string(&creds_path)
        .unwrap()
        .contains("extra: {kind: api-key}"));
    bind_with_catalog(&db, BindableTool::Pi, KEY, &all[0], &all)
        .await
        .unwrap();
    let settings_path = h.pi("settings.json");
    let mut settings = common::parse(
        common::read(&settings_path).unwrap().as_deref(),
        Format::Json,
    )
    .unwrap();
    settings["defaultModel"] = json!("openai/response");
    settings["extensions"] = json!(["npm:user-extension"]);
    write(&settings_path, &serde_json::to_string(&settings).unwrap());
    let raw = fs::read_to_string(&settings_path).unwrap();
    replace_key(&db, BindableTool::Pi, KEY, "sk-of-P2")
        .await
        .unwrap();
    assert_eq!(fs::read_to_string(&settings_path).unwrap(), raw);
    crate::settings::mutate_settings(|s| s.ofox_apex = Some("ofox.ai".into())).unwrap();
    reconcile_endpoints(&db).await.unwrap();
    assert_eq!(fs::read_to_string(&settings_path).unwrap(), raw);
    assert_eq!(
        snapshot(&db, BindableTool::Pi).await.unwrap().model_ids,
        ["openai/response"]
    );
}

#[test]
#[serial]
fn planned_files_refuse_external_edits_instead_of_overwriting_them() {
    let h = Home::new();
    let db = Database::memory().unwrap();
    let all = catalog();
    let record = pi::plan(
        &config_dir(BindableTool::Pi).unwrap(),
        KEY,
        &all[0],
        &all,
        None,
    )
    .unwrap();
    write(&h.pi("settings.json"), "{\"theme\":\"external\"}\n");
    assert!(common::commit(&db, "pi", &record).is_err());
    assert_eq!(
        fs::read_to_string(h.pi("settings.json")).unwrap(),
        "{\"theme\":\"external\"}\n"
    );
    assert!(!h.pi("models.json").exists());
    assert!(db.get_bind_record("pi").unwrap().is_none());
}

#[tokio::test]
#[serial]
async fn failed_keychain_save_preserves_cli_edits_made_during_the_keychain_call() {
    use crate::ofox_secret::{SecretStore, Slot};
    struct EditThenFail {
        store: crate::ofox_secret::InMemoryStore,
        path: PathBuf,
    }
    impl SecretStore for EditThenFail {
        fn load(&self, slot: Slot) -> Result<Option<String>, String> {
            self.store.load(slot)
        }
        fn save(&self, slot: Slot, value: &str) -> Result<(), String> {
            if value == "sk-of-FAIL" {
                let mut settings =
                    common::parse(common::read(&self.path)?.as_deref(), Format::Json)?;
                settings["extensions"] = json!(["npm:added-during-keychain"]);
                settings["defaultModel"] = json!("openai/response");
                fs::write(&self.path, serde_json::to_vec(&settings).unwrap()).unwrap();
                Err("fixture keychain rejected".into())
            } else {
                self.store.save(slot, value)
            }
        }
        fn clear(&self, slot: Slot) -> Result<(), String> {
            self.store.clear(slot)
        }
    }
    let h = Home::new();
    let db = Database::memory().unwrap();
    let all = catalog();
    bind_with_catalog(&db, BindableTool::Pi, KEY, &all[0], &all)
        .await
        .unwrap();
    let store: std::sync::Arc<dyn SecretStore> = std::sync::Arc::new(EditThenFail {
        store: crate::ofox_secret::InMemoryStore::new(),
        path: h.pi("settings.json"),
    });
    store
        .save(
            Slot::ApiKey {
                tool: BindableTool::Pi,
            },
            KEY,
        )
        .unwrap();
    let meta = crate::settings::ApiKeyMeta {
        tool: BindableTool::Pi,
        key_id: "new-id".into(),
        name: None,
        alias: None,
        key_start: None,
        created_at: 1,
        last_used_at: None,
        owner: None,
        revoked: false,
    };
    assert!(
        replace_key_with_metadata(&db, BindableTool::Pi, KEY, "sk-of-FAIL", meta, &store)
            .await
            .is_err()
    );
    let settings = common::parse(
        common::read(&h.pi("settings.json")).unwrap().as_deref(),
        Format::Json,
    )
    .unwrap();
    assert_eq!(settings["extensions"], json!(["npm:added-during-keychain"]));
    assert_eq!(settings["defaultModel"], "openai/response");
    assert_eq!(
        common::parse(
            common::read(&h.pi("models.json")).unwrap().as_deref(),
            Format::Json
        )
        .unwrap()["providers"]["ofox-pi"]["apiKey"],
        KEY
    );
    assert_eq!(
        binding_status(&db, BindableTool::Pi).await.status,
        BindingStatus::Configured
    );
}

#[tokio::test]
#[serial]
async fn deleted_native_configs_restore_to_the_new_region_in_both_directions() {
    let h = Home::new();
    let db = Database::memory().unwrap();
    let all = catalog();
    let profile = h.dsh("profiles/web/cordis.patch.yml");
    write(&profile, PROFILE);
    bind_with_catalog(&db, BindableTool::Pi, KEY, &all[2], &all)
        .await
        .unwrap();
    bind_with_catalog(&db, BindableTool::Dsh, KEY, &all[2], &all)
        .await
        .unwrap();
    for apex in ["ofox.io", "ofox.ai"] {
        fs::remove_file(h.pi("models.json")).unwrap();
        fs::remove_file(&profile).unwrap();
        crate::settings::mutate_settings(|settings| settings.ofox_apex = Some(apex.into()))
            .unwrap();
        assert!(reconcile_endpoints(&db).await.is_err());
        assert!(!h.pi("models.json").exists());
        assert!(!profile.exists());
        restore_missing(&db, BindableTool::Pi, KEY).await.unwrap();
        restore_missing(&db, BindableTool::Dsh, KEY).await.unwrap();
        let pi = common::parse(
            common::read(&h.pi("models.json")).unwrap().as_deref(),
            Format::Json,
        )
        .unwrap();
        assert_eq!(
            pi["providers"]["ofox-pi"]["baseUrl"],
            crate::ofox_endpoints::openai_v1_base_url()
        );
        assert_eq!(
            pi["providers"]["ofox-pi"]["models"][2]["baseUrl"],
            crate::ofox_endpoints::anthropic_base_url()
        );
        let dsh = dsh::patch_for_test(&profile);
        for (route, api) in dsh::routes_for_test() {
            assert_eq!(
                dsh["llm-pi-ai"]["config"]["providers"][route]["baseURL"],
                url(api)
            );
        }
        for tool in [BindableTool::Pi, BindableTool::Dsh] {
            assert_eq!(
                binding_status(&db, tool).await.status,
                BindingStatus::Configured
            );
            assert_eq!(
                snapshot(&db, tool).await.unwrap().model_ids,
                ["anthropic/claude"]
            );
        }
    }
}

#[test]
fn dsh_insert_cannot_shadow_a_managed_model_plugin() {
    for inserts in [
        "[{id: llm-pi-ai, name: custom}]",
        "[{group: true, config: [{id: agent-default-model, name: custom}]}]",
    ] {
        let patch = format!("- insert: {inserts}");
        assert!(common::parse(Some(&patch), common::Format::Patch).is_err());
    }
}

#[test]
fn dsh_keeps_tagged_flow_inserts_read_only_when_rendering_would_strip_tags() {
    let patch = "[{insert: [{id: custom, config: {flag: !!js 'ctx.flag'}}]}]";
    assert!(common::parse(Some(patch), common::Format::Patch).is_err());
}

#[tokio::test]
#[serial]
async fn grok_binds_the_advertised_chat_backend_and_preserves_responses_only_models() {
    let home = crate::test_sandbox::sandbox();
    let db = Database::memory().unwrap();
    let path = home.home().join(".grok/config.toml");
    let original = "[models]\ndefault='personal'\n[model.personal]\nmodel='mine'\n";
    write(&path, original);
    let mut dual = model("deepseek/deepseek-v4.1-flash-1017", "/v1/responses");
    dual.supported_endpoints
        .as_mut()
        .unwrap()
        .push("/v1/chat/completions".into());
    let responses = model("responses-only", "/v1/responses");
    let chat = model("chat-only", "/v1/chat/completions");
    let tool = BindableTool::Grok;
    let backend = || {
        common::parse(common::read(&path).unwrap().as_deref(), Format::Toml).unwrap()["model"]
            ["ofox-desktop"]["api_backend"]
            .clone()
    };
    bind_with_catalog(&db, tool, KEY, &dual, std::slice::from_ref(&dual))
        .await
        .unwrap();
    assert_eq!(backend(), "chat_completions");
    set_model(&db, tool, KEY, &responses).await.unwrap();
    assert_eq!(backend(), "responses");
    bind_with_catalog(&db, tool, KEY, &dual, std::slice::from_ref(&dual))
        .await
        .unwrap();
    assert_eq!(backend(), "responses");
    assert_eq!(snapshot(&db, tool).await.unwrap().model_ids, [responses.id]);
    set_model(&db, tool, KEY, &chat).await.unwrap();
    assert_eq!(backend(), "chat_completions");
    unbind(&db, tool, false).await.unwrap();
    assert_eq!(fs::read_to_string(path).unwrap(), original);
}

#[tokio::test]
#[serial]
async fn grok_repairs_legacy_binding_with_fresh_catalog_and_keeps_user_edits() {
    let sandbox = crate::test_sandbox::sandbox();
    let db = Database::memory().unwrap();
    let tool = BindableTool::Grok;
    let apex = crate::ofox_apex::current_apex();
    let path = sandbox.home().join(".grok/config.toml");
    let original = "[models]\ndefault='personal'\n";
    write(&path, original);
    let legacy = model("deepseek/deepseek-v4.1-flash-1017", "/v1/responses");
    bind_with_catalog(&db, tool, KEY, &legacy, std::slice::from_ref(&legacy))
        .await
        .unwrap();
    let record = common::load(&db, tool.as_str()).unwrap().unwrap();
    let mut old = serde_json::to_value(record).unwrap();
    old.as_object_mut().unwrap().remove("grok_backend_checked");
    db.upsert_bind_record(tool.as_str(), &old.to_string())
        .unwrap();
    let mut dual = legacy.clone();
    dual.supported_endpoints
        .as_mut()
        .unwrap()
        .push("/v1/chat/completions".into());
    // This is the successful Responses probe cached by the previous release.
    let cache = crate::config::get_app_config_dir().join("model-compat-cache.json");
    let k = format!(
        "{}|grok|{}|/v1/chat/completions,/v1/responses",
        crate::ofox_apex::gateway_base(),
        dual.id
    );
    write(
        &cache,
        &json!({"entries":{k:{"protocol":"responses","checked_at":chrono::Utc::now()}}})
            .to_string(),
    );
    let saved = fs::read_to_string(&path).unwrap();
    let edited = saved.replace("responses", "messages");
    write(&path, &edited);
    extra::repair_grok_backend(&db, std::slice::from_ref(&dual), apex).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), edited);
    let custom = format!("{saved}\n# local editor settings\n[editor]\ntheme='mine'\n");
    write(&path, &custom);
    let other = if apex == "ofox.ai" {
        "ofox.io"
    } else {
        "ofox.ai"
    };
    extra::repair_grok_backend(&db, std::slice::from_ref(&dual), other).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), custom);
    extra::repair_grok_backend(&db, &[], apex).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), custom);
    extra::repair_grok_backend(&db, std::slice::from_ref(&dual), apex).unwrap();
    let current = fs::read_to_string(&path).unwrap();
    assert_eq!(
        common::parse(Some(&current), Format::Toml).unwrap()["model"]["ofox-desktop"]
            ["api_backend"],
        "chat_completions"
    );
    assert!(
        common::load(&db, tool.as_str())
            .unwrap()
            .unwrap()
            .grok_backend_checked
    );
    extra::repair_grok_backend(&db, &[dual], apex).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), current);
    unbind(&db, tool, false).await.unwrap();
    let restored = fs::read_to_string(&path).unwrap();
    assert!(restored.contains("# local editor settings"));
    let parsed = common::parse(Some(&restored), Format::Toml).unwrap();
    assert_eq!(parsed["editor"]["theme"], "mine");
    assert_eq!(parsed["models"]["default"], "personal");
    assert!(parsed.pointer("/model/ofox-desktop").is_none());
}
