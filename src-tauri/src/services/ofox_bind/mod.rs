//! Ofox 绑定记录：每个工具绑定前的状态，存在本机专属的 `ofox_bind_snapshot`
//! 表里（见 `database/dao/ofox_bind.rs`）。
//!
//! 所有直接改配置文件的工具（Codex 含 ChatGPT 桌面版的 Codex 模式、Claude Code、
//! Gemini CLI、OpenCode、OpenClaw、Hermes）都走这里的「绑定前快照 + 精确还原」：
//! 解绑时只把接入方式（地址、key、登录方式、模型）还原成绑定前的样子，MCP、
//! skills、插件等其余配置一律不动；绑定之后用户自己改过的值也留给用户（见
//! [`ownership`]）。WorkBuddy 走 `workbuddy_config`。

pub(crate) mod chatgpt_state;
pub(crate) mod claude;
pub(crate) mod codex;
pub(crate) mod codex_probe;
pub(crate) mod effort;
pub(crate) mod endpoint;
mod env_file;
pub(crate) mod gemini;
mod hermes;
pub(crate) mod json_file;
mod live_model;
pub(crate) mod model_state;
mod route;
pub(crate) use live_model::display_model_or;
mod openclaw;
mod opencode;
pub(crate) mod opencode_state;
mod ownership;
mod plan;
pub(crate) mod record;
pub(crate) mod relocate;
pub(crate) mod report;
pub(crate) mod status;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::app_config::AppType;
use crate::config::{file_mode, FileTxn};
use crate::database::Database;

use ownership::Leaves;
use plan::{read_text, FileEdit, RestorePlan};
use record::{
    parse_record, serialize_record, BindEnvelope, FileBaseline, ManagedFile, PreviousProvider,
    RecordKind, StoredRecord,
};
use report::{display_path, UnbindReport};

/// 绑定、解绑、切换模型都会改同一批文件和记录，串行执行。
pub(crate) static BIND_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// 走「快照 + 精确还原」的工具。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tool {
    Codex,
    Claude,
    Gemini,
    OpenCode,
    OpenClaw,
    Hermes,
}

impl Tool {
    pub(crate) fn from_app(app: &AppType) -> Self {
        match app {
            AppType::Codex => Self::Codex,
            AppType::Claude => Self::Claude,
            AppType::Gemini => Self::Gemini,
            AppType::OpenCode => Self::OpenCode,
            AppType::OpenClaw => Self::OpenClaw,
            AppType::Hermes => Self::Hermes,
        }
    }

    pub(crate) fn app(self) -> AppType {
        match self {
            Self::Codex => AppType::Codex,
            Self::Claude => AppType::Claude,
            Self::Gemini => AppType::Gemini,
            Self::OpenCode => AppType::OpenCode,
            Self::OpenClaw => AppType::OpenClaw,
            Self::Hermes => AppType::Hermes,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Claude => "Claude",
            Self::Gemini => "Gemini",
            Self::OpenCode => "OpenCode",
            Self::OpenClaw => "OpenClaw",
            Self::Hermes => "Hermes",
        }
    }

    /// 绑定记录的主键。Codex 和 ChatGPT 共用 `codex` 这一行（同一份 `~/.codex`）。
    fn record_key(self) -> &'static str {
        self.app().as_str()
    }

    fn provider_id(self) -> &'static str {
        match self {
            Self::Codex => "ofox-codex",
            Self::Claude => "ofox-claude",
            Self::Gemini => "ofox-gemini",
            Self::OpenCode => "ofox-opencode",
            Self::OpenClaw => "ofox-openclaw",
            Self::Hermes => "ofox-hermes",
        }
    }

    /// 官方服务商（`providers_seed.rs` 的 OFFICIAL_SEEDS）；可同时配多家的工具没有。
    fn official_id(self) -> Option<&'static str> {
        match self {
            Self::Codex => Some("codex-official"),
            Self::Claude => Some("claude-official"),
            Self::Gemini => Some("gemini-official"),
            Self::OpenCode | Self::OpenClaw | Self::Hermes => None,
        }
    }

    fn files(self) -> &'static [ManagedFile] {
        match self {
            Self::Codex => &[ManagedFile::CodexConfig],
            Self::Claude => &[ManagedFile::ClaudeSettings],
            Self::Gemini => &[ManagedFile::GeminiEnv, ManagedFile::GeminiSettings],
            Self::OpenCode => &[ManagedFile::OpenCodeConfig],
            Self::OpenClaw => &[ManagedFile::OpenClawConfig],
            Self::Hermes => &[ManagedFile::HermesConfig],
        }
    }
}

/// 前端的工具名 → (工具, 绑定方)。`codex` 和 `chatgpt` 都绑定到 `~/.codex`。
pub(crate) fn tool_for(app: &str) -> Option<(Tool, &'static str)> {
    match app.trim().to_ascii_lowercase().as_str() {
        "codex" => Some((Tool::Codex, "codex")),
        "chatgpt" => Some((Tool::Codex, "chatgpt")),
        "claude" => Some((Tool::Claude, "claude")),
        "gemini" => Some((Tool::Gemini, "gemini")),
        "opencode" => Some((Tool::OpenCode, "opencode")),
        "openclaw" => Some((Tool::OpenClaw, "openclaw")),
        "hermes" => Some((Tool::Hermes, "hermes")),
        _ => None,
    }
}

impl ManagedFile {
    fn current_path(self) -> PathBuf {
        match self {
            Self::CodexConfig => codex::config_path(),
            Self::ClaudeSettings => claude::settings_path(),
            Self::GeminiEnv => gemini::env_path(),
            Self::GeminiSettings => gemini::settings_path(),
            Self::OpenCodeConfig => opencode::config_path(),
            Self::OpenClawConfig => openclaw::config_path(),
            Self::HermesConfig => hermes::config_path(),
        }
    }

    fn validate(self, text: &str) -> Result<(), String> {
        match self {
            Self::CodexConfig => codex::validate(text),
            Self::ClaudeSettings => claude::validate(text),
            // .env 按行读，没有「解析失败」。
            Self::GeminiEnv => Ok(()),
            Self::GeminiSettings => gemini::validate_settings(text),
            Self::OpenCodeConfig => opencode::validate(text),
            Self::OpenClawConfig => openclaw::validate(text),
            Self::HermesConfig => hermes::validate(text),
        }
    }

    /// 受管字段和它们解绑时的还原规则。
    fn leaf_rules(self) -> &'static [ownership::Leaf] {
        match self {
            Self::CodexConfig => codex::LEAVES,
            Self::ClaudeSettings => claude::LEAVES,
            Self::GeminiEnv => gemini::ENV_LEAVES,
            Self::GeminiSettings => gemini::SETTINGS_LEAVES,
            Self::OpenCodeConfig => opencode::LEAVES,
            Self::OpenClawConfig => openclaw::LEAVES,
            Self::HermesConfig => hermes::LEAVES,
        }
    }

    /// 文件里各受管字段的值（文件不存在时全是 `Null`）。
    fn leaves(self, text: Option<&str>) -> Result<Leaves, String> {
        match self {
            Self::CodexConfig => codex::leaves(text),
            Self::ClaudeSettings => claude::leaves(text),
            Self::GeminiEnv => Ok(gemini::env_leaves(text)),
            Self::GeminiSettings => gemini::settings_leaves(text),
            Self::OpenCodeConfig => opencode::leaves(text),
            Self::OpenClawConfig => openclaw::leaves(text),
            Self::HermesConfig => hermes::leaves(text),
        }
    }

    /// `keep` 是留给用户、不还原的字段（见 [`kept_fields`]），记在 `kept_keys` 里。
    fn plan_restore(
        self,
        original: Option<&str>,
        current: Option<&str>,
        keep: BTreeSet<String>,
    ) -> Result<RestorePlan, String> {
        let mut plan = match self {
            Self::CodexConfig => codex::plan_restore(original, current, &keep),
            Self::ClaudeSettings => claude::plan_restore(original, current, &keep),
            Self::GeminiEnv => Ok(gemini::plan_restore_env(original, current, &keep)),
            Self::GeminiSettings => gemini::plan_restore_settings(original, current, &keep),
            Self::OpenCodeConfig => opencode::plan_restore(original, current, &keep),
            Self::OpenClawConfig => openclaw::plan_restore(original, current, &keep),
            Self::HermesConfig => hermes::plan_restore(original, current, &keep),
        }?;
        plan.kept_keys = keep.into_iter().collect();
        Ok(plan)
    }
}

/// 解绑时每个受管文件里留给用户的字段（和 `envelope.files` 一一对应；`currents` 是各
/// 文件现在的内容）。一起算，因为模型可以跟着另一个文件里的接入方式走。
fn kept_fields(
    envelope: &BindEnvelope,
    currents: &[Option<String>],
) -> Result<Vec<BTreeSet<String>>, String> {
    let mut states = Vec::new();
    for (baseline, current) in envelope.files.iter().zip(currents) {
        // 已经删掉的文件解绑不会再建，不用判断。
        let Some(current) = current else { continue };
        // 记录里 Ofox 写了什么，只对它写的那个文件有意义（配置目录换过就照旧全部还原）。
        let written = envelope
            .written
            .get(baseline.file.id())
            .filter(|_| baseline.file.current_path() == Path::new(&baseline.path));
        states.push(ownership::FileState {
            file: baseline.file.id(),
            rules: baseline.file.leaf_rules(),
            current: baseline.file.leaves(Some(current))?,
            original: baseline.file.leaves(baseline.original.as_deref())?,
            written,
        });
    }
    let mut kept = ownership::kept(&states);
    Ok(envelope
        .files
        .iter()
        .map(|baseline| kept.remove(baseline.file.id()).unwrap_or_default())
        .collect())
}

/// 工具每个受管文件现在的受管字段；Ofox 写配置之前读一次，写完后和写入后的比对。
fn read_leaves(tool: Tool) -> Result<Vec<(ManagedFile, Leaves)>, String> {
    tool.files()
        .iter()
        .map(|file| {
            let text = read_text(&file.current_path())?;
            Ok((*file, file.leaves(text.as_deref())?))
        })
        .collect()
}

/// Ofox 写完配置之后（`before` 是写之前读的 [`read_leaves`]），把这次写了什么记进
/// `envelope.written`。
fn capture_written(
    envelope: &mut BindEnvelope,
    before: &[(ManagedFile, Leaves)],
) -> Result<(), String> {
    for (file, before) in before {
        let path = file.current_path();
        let after = file.leaves(read_text(&path)?.as_deref())?;
        // 绑定前的样子：配置目录没换过时才有意义。
        let original = envelope
            .files
            .iter()
            .find(|baseline| baseline.file == *file && Path::new(&baseline.path) == path)
            .map(|baseline| file.leaves(baseline.original.as_deref()))
            .transpose()?;
        let written = envelope.written.entry(file.id().to_string()).or_default();
        ownership::record_write(written, before, &after, original.as_ref());
    }
    Ok(())
}

/// [`capture_written`] 并保存记录。失败时调用方回滚这次写的文件。
fn store_written(
    db: &Database,
    tool: Tool,
    envelope: &mut BindEnvelope,
    before: &[(ManagedFile, Leaves)],
) -> Result<(), String> {
    capture_written(envelope, before)?;
    db.upsert_bind_record(tool.record_key(), &serialize_record(envelope)?)
        .map_err(|e| format!("保存 {} 绑定记录失败：{e}", tool.label()))
}

/// 已经绑定的工具又被 Ofox 写了一次（换 key、保存模型、换区域、迁移）：更新记录里
/// Ofox 写了什么。旧格式的记录、没有记录的，没有可更新的。
fn record_written(
    db: &Database,
    tool: Tool,
    before: &[(ManagedFile, Leaves)],
) -> Result<(), String> {
    match load_record(db, tool)? {
        Some((_, StoredRecord::Envelope(mut envelope))) => {
            store_written(db, tool, &mut envelope, before)
        }
        _ => Ok(()),
    }
}

/// [`codex::migrate_legacy_shape`]，迁移写下的也记进绑定记录。
fn migrate_codex(
    db: &Database,
    stored_key: impl FnOnce() -> Option<String>,
) -> Result<bool, String> {
    codex::migrate_legacy_shape(stored_key, |before| {
        let before = [(ManagedFile::CodexConfig, codex::leaves(Some(before))?)];
        record_written(db, Tool::Codex, &before)
    })
}

/// 启动 Codex 前去掉它明确不认的 `disable_response_storage`（见
/// [`codex::strip_flag_codex_ignores`]），去掉的也记进绑定记录。
pub(crate) fn strip_codex_flag_ignored(db: &Database) -> Result<bool, String> {
    codex::strip_flag_codex_ignores(|before| {
        let before = [(ManagedFile::CodexConfig, codex::leaves(Some(before))?)];
        record_written(db, Tool::Codex, &before)
    })
}

/// 绑定前的文件原样。解析不了就拒绝绑定——不能把一份坏掉的文件当成原样保存，
/// 再在它上面写配置。
fn capture_baseline(file: ManagedFile) -> Result<FileBaseline, String> {
    let path = file.current_path();
    let original = read_text(&path)?;
    if let Some(text) = original.as_deref() {
        file.validate(text)?;
    }
    Ok(FileBaseline {
        file,
        path: path.to_string_lossy().into_owned(),
        existed: original.is_some(),
        dir_existed: path.parent().is_some_and(Path::exists),
        mode: file_mode(&path),
        original,
    })
}

/// 磁盘上已经是 Ofox 的配置：旧版本绑定的，或者绑定记录丢了。
fn bound_on_disk(tool: Tool) -> Result<bool, String> {
    let (path, is_bound): (PathBuf, fn(&str) -> bool) = match tool {
        Tool::Codex => (codex::config_path(), codex::is_ofox_bound),
        Tool::Claude => (claude::settings_path(), claude::is_ofox_bound),
        Tool::Gemini => (gemini::env_path(), gemini::is_ofox_bound),
        Tool::OpenCode => (opencode::config_path(), opencode::is_ofox_bound),
        Tool::OpenClaw => (openclaw::config_path(), openclaw::is_ofox_bound),
        Tool::Hermes => (hermes::config_path(), hermes::is_ofox_bound),
    };
    Ok(read_text(&path)?.as_deref().is_some_and(is_bound))
}

/// Background migration must not recreate a configuration the user deleted.
pub(crate) fn all_config_files_present(tool: Tool) -> bool {
    tool.files()
        .iter()
        .all(|file| std::fs::metadata(file.current_path()).is_ok_and(|metadata| metadata.is_file()))
}

/// DB 里 `ofox-<app>` 服务商的 settings_config：Ofox 的地址和当前选的模型。
fn template(db: &Database, tool: Tool) -> Result<Value, String> {
    let mut value = db
        .get_provider_by_id(tool.provider_id(), tool.app().as_str())
        .map_err(|e| format!("读取 Ofox {} 模板失败：{e}", tool.label()))?
        .map(|provider| provider.settings_config)
        .ok_or_else(|| format!("Ofox {} 模板缺失", tool.label()))?;
    if !value.is_object() {
        return Err("Ofox 模板格式无效".into());
    }
    // A saved model must survive restoration; runtime URLs always use the selected apex.
    match tool {
        Tool::Codex => {
            let config = value
                .get("config")
                .and_then(Value::as_str)
                .ok_or_else(|| "Ofox Codex 模板缺少 config".to_string())?;
            let mut doc = config
                .parse::<toml_edit::DocumentMut>()
                .map_err(|_| "Ofox Codex 模板无效".to_string())?;
            let provider = doc
                .get_mut("model_providers")
                .and_then(toml_edit::Item::as_table_like_mut)
                .and_then(|providers| providers.get_mut("ofox"))
                .and_then(toml_edit::Item::as_table_like_mut)
                .ok_or_else(|| "Ofox Codex 模板缺少服务商".to_string())?;
            provider.insert(
                "base_url",
                toml_edit::value(crate::ofox_endpoints::openai_v1_base_url()),
            );
            value["config"] = Value::String(doc.to_string());
        }
        Tool::Claude => json_file::set(
            &mut value,
            &["env", "ANTHROPIC_BASE_URL"],
            crate::ofox_endpoints::anthropic_base_url().into(),
        ),
        Tool::Gemini => json_file::set(
            &mut value,
            &["env", "GOOGLE_GEMINI_BASE_URL"],
            crate::ofox_endpoints::gemini_base_url().into(),
        ),
        Tool::OpenCode => json_file::set(
            &mut value,
            &["options", "baseURL"],
            crate::ofox_endpoints::openai_v1_base_url().into(),
        ),
        Tool::OpenClaw => json_file::set(
            &mut value,
            &["baseUrl"],
            crate::ofox_endpoints::openai_v1_base_url().into(),
        ),
        Tool::Hermes => json_file::set(
            &mut value,
            &["base_url"],
            crate::ofox_endpoints::openai_v1_base_url().into(),
        ),
    }
    Ok(value)
}

/// `select_route`：让工具的默认模型/路由指向 Ofox（绑定、保存模型）；否则（换 key、
/// 修复、重写）路由已经指向 Ofox 时不动，保留用户在 agent 里选的模型。
fn write_bound(
    tool: Tool,
    template: &Value,
    api_key: &str,
    select_route: bool,
    txn: &mut FileTxn,
) -> Result<(), String> {
    match tool {
        Tool::Codex => {
            let config = template
                .get("config")
                .and_then(Value::as_str)
                .ok_or_else(|| "Ofox Codex 模板缺少 config".to_string())?;
            codex::write_bound_config(config, api_key, txn)
        }
        Tool::Claude => claude::write_bound(
            template,
            api_key,
            select_route,
            &claude::catalog_families(),
            txn,
        ),
        Tool::Gemini => gemini::write_bound(template, api_key, select_route, txn),
        Tool::OpenCode => opencode::write_bound(template, api_key, select_route, txn),
        Tool::OpenClaw => openclaw::write_bound(template, api_key, select_route, txn),
        Tool::Hermes => hermes::write_bound(template, api_key, select_route, txn),
    }
}

/// `legacy` 是旧版本留下的绑定记录（OpenClaw / Hermes 的记录里可能有绑定前的路由）。
fn legacy_edits(tool: Tool, legacy: Option<&Value>) -> Result<Vec<FileEdit>, String> {
    match tool {
        Tool::Codex => codex::legacy_edits(),
        Tool::Claude => claude::legacy_edits(),
        Tool::Gemini => gemini::legacy_edits(),
        Tool::OpenCode => opencode::legacy_edits(),
        Tool::OpenClaw => openclaw::legacy_edits(legacy),
        Tool::Hermes => hermes::legacy_edits(legacy),
    }
}

/// 回滚文件，把回滚结果附在 `error` 后面。
pub(crate) fn rollback_with(txn: FileTxn, error: String) -> String {
    match txn.rollback() {
        Ok(()) => format!("{error}（已回滚文件）"),
        Err(rollback_error) => {
            format!("{error}；回滚文件也失败：{rollback_error}，请检查该工具的配置文件")
        }
    }
}

fn previous_provider(db: &Database, app: &AppType) -> Result<PreviousProvider, String> {
    Ok(PreviousProvider {
        settings: crate::settings::get_current_provider(app),
        db: db
            .get_current_provider(app.as_str())
            .map_err(|e| format!("读取当前服务商失败：{e}"))?,
    })
}

fn set_current_provider(db: &Database, app: &AppType, id: &str) -> Result<(), String> {
    crate::settings::set_current_provider(app, Some(id))
        .map_err(|e| format!("设置 {} 当前服务商失败：{e}", app.as_str()))?;
    db.set_current_provider(app.as_str(), id)
        .map_err(|e| format!("更新 {} 当前服务商失败：{e}", app.as_str()))
}

/// 把当前服务商写回 `previous`（settings 和 DB 各自）。
fn write_previous_provider(
    db: &Database,
    app: &AppType,
    previous: &PreviousProvider,
) -> Result<(), String> {
    crate::settings::set_current_provider(app, previous.settings.as_deref())
        .map_err(|e| format!("还原 {} 当前服务商失败：{e}", app.as_str()))?;
    match previous.db.as_deref() {
        Some(id) => db.set_current_provider(app.as_str(), id),
        None => db.clear_current_provider(app.as_str()),
    }
    .map_err(|e| format!("还原 {} 当前服务商失败：{e}", app.as_str()))
}

fn provider_exists(db: &Database, app: &AppType, id: &str) -> Result<bool, String> {
    db.get_provider_by_id(id, app.as_str())
        .map(|provider| provider.is_some())
        .map_err(|e| format!("读取服务商 {id} 失败：{e}"))
}

/// 当前服务商（settings 或 DB）还是 Ofox。
fn provider_is_ofox(db: &Database, tool: Tool) -> Result<bool, String> {
    let current = previous_provider(db, &tool.app())?;
    Ok([current.settings, current.db]
        .iter()
        .any(|id| id.as_deref() == Some(tool.provider_id())))
}

fn current_binding_is_ofox(db: &Database, tool: Tool) -> Result<bool, String> {
    let current = previous_provider(db, &tool.app())?;
    let ids: Vec<_> = [current.settings, current.db]
        .into_iter()
        .flatten()
        .collect();
    Ok(!ids.is_empty() && ids.iter().all(|id| id == tool.provider_id()))
}

fn require_existing_ofox_config(tool: Tool) -> Result<(), String> {
    for file in tool.files() {
        let path = file.current_path();
        let text = read_text(&path)
            .map_err(|_| "无法读取工具配置，已停止写入。".to_string())?
            .ok_or_else(|| "工具配置已删除，请先恢复 Ofox 接入配置。".to_string())?;
        file.validate(&text)
            .map_err(|_| "工具配置格式无效，已停止写入。".to_string())?;
    }
    if !bound_on_disk(tool).map_err(|_| "无法确认 Ofox 接入配置，已停止写入。".to_string())?
    {
        return Err("工具接入配置已被修改，已停止自动覆盖。".into());
    }
    Ok(())
}

/// 解绑后当前服务商该是什么。
#[derive(Debug, PartialEq)]
enum ProviderTarget {
    /// 绑定前的那个。
    Previous(PreviousProvider),
    Official,
    /// 没有官方服务商的工具：还指着 Ofox 就清掉。
    ClearIfOfox,
}

/// 绑定前的服务商还在就回到它；不在了（或根本没有快照）就退回官方服务商。
/// 预览和实际解绑共用这个决定，报告里的内容两边一致。
fn provider_target(
    db: &Database,
    tool: Tool,
    previous: Option<&PreviousProvider>,
    report: &mut UnbindReport,
) -> Result<ProviderTarget, String> {
    if let Some(previous) = previous {
        let app = tool.app();
        let mut missing = false;
        for id in [previous.settings.as_deref(), previous.db.as_deref()]
            .into_iter()
            .flatten()
        {
            missing |= !provider_exists(db, &app, id)?;
        }
        if !missing {
            report.provider_restored_to = previous.settings.clone().or_else(|| previous.db.clone());
            return Ok(ProviderTarget::Previous(previous.clone()));
        }
        report.warn("previousProviderMissing", None);
    }
    report.provider_restored_to = tool.official_id().map(str::to_string);
    Ok(match tool.official_id() {
        Some(_) => ProviderTarget::Official,
        None => ProviderTarget::ClearIfOfox,
    })
}

fn apply_provider_target(db: &Database, tool: Tool, target: ProviderTarget) -> Result<(), String> {
    let app = tool.app();
    match target {
        ProviderTarget::Previous(previous) => write_previous_provider(db, &app, &previous),
        ProviderTarget::Official => {
            set_current_provider(db, &app, tool.official_id().expect("has official"))
        }
        ProviderTarget::ClearIfOfox => {
            if provider_is_ofox(db, tool)? {
                write_previous_provider(db, &app, &PreviousProvider::default())
            } else {
                Ok(())
            }
        }
    }
}

/// 绑定期间不再需要接管模式的代理开关；留着会让启动自愈把刚解绑的工具又绑回去。
/// 先关它再动文件：关不掉就不解绑。
async fn disable_proxy_flag(db: &Database, app: &AppType) -> Result<(), String> {
    let mut config = db
        .get_proxy_config_for_app(app.as_str())
        .await
        .map_err(|e| format!("读取 {} 代理开关失败：{e}", app.as_str()))?;
    if config.enabled {
        config.enabled = false;
        db.update_proxy_config_for_app(config)
            .await
            .map_err(|e| format!("关闭 {} 代理开关失败：{e}", app.as_str()))?;
    }
    Ok(())
}

fn load_record(db: &Database, tool: Tool) -> Result<Option<(String, StoredRecord)>, String> {
    let key = tool.record_key();
    let Some(row) = db
        .get_bind_record(key)
        .map_err(|e| format!("读取 {key} 绑定记录失败：{e}"))?
    else {
        return Ok(None);
    };
    let parsed = parse_record(&row.record)?;
    Ok(Some((row.record, parsed)))
}

/// 工具配置文件所在模块的锁：和应用里其它改同一份文件的路径互斥。拿到之后
/// 不能再 `.await`。
fn file_locks(_tool: Tool) -> crate::config_io::IoGuard {
    crate::config_io::lock()
}

/// 已经绑定的工具（切换模型时）：按 DB 模板重写接入字段，其余内容不动。
#[cfg(test)]
pub(crate) async fn rewrite_bound_config(
    db: &Database,
    tool: Tool,
    api_key: &str,
) -> Result<(), String> {
    let _guard = BIND_LOCK.lock().await;
    let _file_locks = file_locks(tool);
    if !current_binding_is_ofox(db, tool)? {
        return Err("当前服务商已变化，已停止写入 Ofox 配置。".into());
    }
    require_existing_ofox_config(tool)?;
    if tool == Tool::Codex {
        migrate_codex(db, || Some(api_key.to_string()))?;
    }
    let template = template(db, tool)?;
    let before = read_leaves(tool)?;
    let mut txn = FileTxn::new();
    let result = write_bound(tool, &template, api_key, false, &mut txn)
        .and_then(|()| record_written(db, tool, &before));
    if let Err(error) = result {
        return Err(rollback_with(txn, error));
    }
    Ok(())
}

/// 这个工具现在是不是绑定在 Ofox 上（当前服务商是 `ofox-<tool>`）。
pub(crate) fn is_bound(db: &Database, tool: Tool) -> bool {
    current_binding_is_ofox(db, tool).unwrap_or(false)
}

/// 换了账号后，把工具配置里的 key 换成当前账号的。先用旧 key 核对配置没被
/// 改过——改过就停下，不覆盖用户的修改；其余内容（模型等）一律不动。
pub(crate) async fn replace_key(
    db: &Database,
    tool: Tool,
    old_key: &str,
    new_key: &str,
) -> Result<(), String> {
    crate::agent_env::ready().await;
    let _guard = BIND_LOCK.lock().await;
    let _file_locks = file_locks(tool);
    let health = status::inspect(db, tool, Some(old_key))
        .map_err(|_| "无法确认现有 Ofox 接入配置，已停止更换 key。".to_string())?;
    if health.status != status::BindingStatus::Configured {
        return Err(health
            .message
            .unwrap_or_else(|| "Ofox 接入配置已变化，已停止更换 key。".into()));
    }
    // 重写前先采纳用户在 CLI 里选的模型，否则会被模板里的旧模型盖回去。
    live_model::adopt_live_model(db, tool)?;
    let template = template(db, tool)?;
    let before = read_leaves(tool)?;
    let mut txn = FileTxn::new();
    let result = write_bound(tool, &template, new_key, false, &mut txn)
        .and_then(|()| record_written(db, tool, &before));
    if let Err(error) = result {
        return Err(rollback_with(txn, error));
    }
    Ok(())
}

/// 用户在 CLI 里换了模型：配置仍是 Ofox 的接入方式时，把它采纳进模板，主页显示的
/// 模型才和实际一致。出错只记日志——这只是展示用的同步，不该让状态查询失败。
/// Claude 的家族别名按 Ofox 模型目录映射（见 `claude::catalog_families`）：写配置前
/// 先把目录拉进缓存（十分钟内有就不重复请求）。拉不到（离线、超时）就算了，写配置时
/// 保留已有的映射；限时 3 秒，失败后十分钟内不再试，离线时不拖慢状态刷新。
pub(crate) async fn prefetch_model_catalog(tool: Tool) {
    static FAILED_AT: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    const RETRY_AFTER: std::time::Duration = std::time::Duration::from_secs(10 * 60);
    if tool != Tool::Claude {
        return;
    }
    if FAILED_AT
        .lock()
        .ok()
        .and_then(|at| *at)
        .is_some_and(|at| at.elapsed() < RETRY_AFTER)
    {
        return;
    }
    let fetch = crate::services::model_fetch::fetch_ofox_models("anthropic", None);
    let failed = match tokio::time::timeout(std::time::Duration::from_secs(3), fetch).await {
        Ok(Ok(_)) => false,
        Ok(Err(error)) => {
            log::warn!("[ofox_bind] 拉取 Claude 模型目录失败：{error}");
            true
        }
        Err(_) => {
            log::warn!("[ofox_bind] 拉取 Claude 模型目录超时");
            true
        }
    };
    if let Ok(mut at) = FAILED_AT.lock() {
        *at = failed.then(std::time::Instant::now);
    }
}

pub(crate) async fn sync_live_model(db: &Database, tool: Tool, api_key: Option<&str>) {
    crate::agent_env::ready().await;
    let _guard = BIND_LOCK.lock().await;
    let _file_locks = file_locks(tool);
    match status::inspect(db, tool, api_key) {
        Ok(health) if health.status == status::BindingStatus::Configured => {
            if let Err(error) = live_model::adopt_live_model(db, tool) {
                log::warn!("[ofox_bind] 采纳 {} 的模型失败：{error}", tool.label());
            }
        }
        _ => {}
    }
}

/// Save a model and its live configuration under the same binding lock. The
/// old DB template is still available while verifying the old on-disk model.
pub(crate) async fn persist_bound_settings(
    db: &Database,
    tool: Tool,
    api_key: &str,
    previous: &Value,
    updated: &Value,
) -> Result<(), String> {
    crate::agent_env::ready().await;
    let _guard = BIND_LOCK.lock().await;
    let _file_locks = file_locks(tool);
    let mut journal_paths = model_state::revision_paths(tool);
    if tool == Tool::Codex {
        journal_paths.push(crate::codex_config::get_codex_auth_path());
    }
    let _journal = crate::services::assistant::tools::transaction::begin(
        Some(db),
        tool.app().as_str(),
        journal_paths,
    )?;

    crate::model_selection::check_write_revision(db, tool.record_key())?;
    let current = db
        .get_provider_by_id(tool.provider_id(), tool.app().as_str())
        .map_err(|_| "读取当前 Ofox 模型失败。".to_string())?
        .ok_or_else(|| "未找到保存的 Ofox 模型。".to_string())?;
    if current.settings_config != *previous {
        return Err("保存期间模型配置已变化，请刷新后重试。".into());
    }
    let health = status::inspect(db, tool, Some(api_key))
        .map_err(|_| "无法确认现有配置，已停止保存模型。".to_string())?;
    if health.status != status::BindingStatus::Configured {
        return Err(health
            .message
            .unwrap_or_else(|| "请先恢复 Ofox 接入配置。".into()));
    }
    let before = read_leaves(tool).map_err(|_| "无法确认现有配置，已停止保存模型。".to_string())?;
    db.update_provider_settings_config(tool.app().as_str(), tool.provider_id(), updated)
        .map_err(|_| "保存 Ofox 模型失败。".to_string())?;
    let mut txn = FileTxn::new();
    let result = template(db, tool)
        .and_then(|template| write_bound(tool, &template, api_key, true, &mut txn))
        .and_then(|()| record_written(db, tool, &before));
    if result.is_err() {
        let error = rollback_with(txn, "保存模型时写入工具配置失败。".into());
        return Err(
            match db.update_provider_settings_config(
                tool.app().as_str(),
                tool.provider_id(),
                previous,
            ) {
                Ok(()) => error,
                Err(_) => format!("{error}；还原已保存模型也失败，请刷新后重试。"),
            },
        );
    }
    crate::model_selection::record_write_receipt(db, tool.record_key());
    Ok(())
}

/// Save a tool's reasoning effort under the binding lock: into the config the
/// tool reads, and for Codex into the DB template too, which a later model
/// switch writes from. `None` leaves the effort to the tool.
pub(crate) async fn persist_bound_effort(
    db: &Database,
    tool: Tool,
    effort: Option<&str>,
) -> Result<(), String> {
    let effort = effort::validate(tool, effort)?;
    crate::agent_env::ready().await;
    let _guard = BIND_LOCK.lock().await;
    let _file_locks = file_locks(tool);
    crate::model_selection::check_write_revision(db, tool.record_key())?;
    let previous = if tool == Tool::Codex {
        let provider = db
            .get_provider_by_id(tool.provider_id(), tool.app().as_str())
            .map_err(|_| "读取当前 Ofox 模型失败。".to_string())?
            .ok_or_else(|| "未找到保存的 Ofox 模型。".to_string())?;
        let mut updated = provider.settings_config.clone();
        codex::set_template_effort(&mut updated, effort.as_deref())?;
        db.update_provider_settings_config(tool.app().as_str(), tool.provider_id(), &updated)
            .map_err(|_| "保存推理强度失败。".to_string())?;
        Some(provider.settings_config)
    } else {
        None
    };
    let mut txn = FileTxn::new();
    let written = match tool {
        Tool::Codex => codex::write_effort(effort.as_deref(), &mut txn),
        Tool::Claude => claude::write_effort(effort.as_deref(), &mut txn),
        Tool::Hermes => hermes::write_effort(effort.as_deref(), &mut txn),
        Tool::Gemini | Tool::OpenCode | Tool::OpenClaw => {
            Err("这个工具不能在 Ofox 里设置推理强度。".into())
        }
    };
    if let Err(error) = written {
        let error = rollback_with(txn, error);
        if let Some(previous) = previous {
            if db
                .update_provider_settings_config(tool.app().as_str(), tool.provider_id(), &previous)
                .is_err()
            {
                return Err(format!("{error}；还原推理强度也失败，请刷新后重试。"));
            }
        }
        return Err(error);
    }
    crate::model_selection::record_write_receipt(db, tool.record_key());
    Ok(())
}

/// 启动时把旧版本绑定的 Codex 迁成「服务商自带 key」，堵住 ChatGPT 令牌外发。
pub(crate) async fn migrate_codex_on_startup(db: &Database) {
    crate::agent_env::ready().await;
    let _guard = BIND_LOCK.lock().await;
    let stored_key = || {
        let slot = crate::ofox_secret::Slot::ApiKey {
            tool: AppType::Codex.into(),
        };
        match crate::ofox_secret::default_store().load(slot) {
            Ok(key) => key,
            Err(e) => {
                log::warn!("[ofox_bind] 读取 Codex 的 Ofox key 失败：{e}");
                None
            }
        }
    };
    match migrate_codex(db, stored_key) {
        Ok(true) => log::info!("✓ Migrated legacy Codex Ofox binding"),
        Ok(false) => {}
        Err(e) => log::warn!("✗ Failed to migrate legacy Codex Ofox binding: {e}"),
    }
}

/// 把工具绑定到 Ofox。第一次绑定时记下受管文件的原样和当前服务商，之后重复
/// 绑定只增加绑定方，不覆盖快照。
pub(crate) async fn bind(
    db: &Database,
    tool: Tool,
    holder: &str,
    api_key: &str,
) -> Result<(), String> {
    bind_inner(db, tool, holder, api_key, None).await
}

/// Populate the managed model once. The catalog is read-only, and the
/// locked settings writer rejects changes made while it was being fetched.
pub(crate) async fn initialize_default_model(
    db: &Database,
    tool: Tool,
    api_key: &str,
    ofox_manager: &std::sync::Arc<tokio::sync::RwLock<crate::ofox_auth::OfoxAuthManager>>,
) -> Result<(), String> {
    use crate::commands::manage_tool::{read_model_from_settings, write_model_into_settings};
    use crate::model_selection::{revision, ExpectedWrite, EXPECTED_WRITE};
    use crate::services::model_fetch::{fetch_binding_catalog, preferred_binding_model};

    let app = tool.app();
    let target = tool.record_key();
    let original_revision = revision(db, target)?;
    let provider = db
        .get_provider_by_id(tool.provider_id(), app.as_str())
        .map_err(|_| "无法读取 Ofox 模型配置".to_string())?
        .ok_or("未找到 Ofox 模型配置")?;
    let previous = provider.settings_config;
    let saved = read_model_from_settings(&app, &previous);
    if !saved.trim().is_empty() || !display_model_or(tool, saved).trim().is_empty() {
        return Ok(());
    }
    let access = ofox_manager
        .read()
        .await
        .get_valid_access_token()
        .await
        .ok();
    let catalog = fetch_binding_catalog(app.into(), access.as_deref()).await;
    let selected = catalog
        .as_ref()
        .ok()
        .and_then(|catalog| preferred_binding_model(app.into(), &catalog.models));
    let model = match selected {
        Some(model) => model.id.as_str(),
        // Codex needs a model to start. Use a known Responses model only
        // when the catalog cannot be reached.
        None if tool == Tool::Codex && catalog.is_err() => "openai/gpt-6.2-sol",
        None => {
            return Err(catalog
                .err()
                .unwrap_or_else(|| "暂无兼容的 Ofox 对话模型".into()))
        }
    };
    let mut updated = previous.clone();
    write_model_into_settings(&app, &mut updated, model)?;
    if tool == Tool::OpenCode {
        let protocol = crate::model_compat::opencode_protocol_for_save(
            selected.expect("only Codex has an offline model"),
        )?;
        let npm = if protocol == "responses" {
            crate::opencode_config::OFOX_RESPONSES_NPM
        } else {
            crate::opencode_config::OFOX_CHAT_NPM
        };
        updated["models"][model]["provider"] = serde_json::json!({ "npm": npm });
    }
    EXPECTED_WRITE
        .scope(
            ExpectedWrite {
                target: target.into(),
                revision: original_revision,
            },
            persist_bound_settings(db, tool, api_key, &previous, &updated),
        )
        .await
}

pub(crate) async fn bind_existing(
    db: &Database,
    tool: Tool,
    holder: &str,
    api_key: &str,
) -> Result<(), String> {
    bind_inner(
        db,
        tool,
        holder,
        api_key,
        Some(status::BindingStatus::Configured),
    )
    .await
}

/// An explicit, user-approved repair: the Ofox entry is still on disk but its
/// managed fields (address, key, transport) were edited. They are rewritten
/// from the region's template; the model the user chose in the tool is kept.
pub(crate) async fn reset_modified_binding(
    db: &Database,
    tool: Tool,
    holder: &str,
    api_key: &str,
) -> Result<(), String> {
    bind_inner(
        db,
        tool,
        holder,
        api_key,
        Some(status::BindingStatus::Modified),
    )
    .await
}

/// `existing`: `None` binds afresh; otherwise the Ofox entry must already be on
/// disk with exactly this health before anything is rewritten.
async fn bind_inner(
    db: &Database,
    tool: Tool,
    holder: &str,
    api_key: &str,
    existing: Option<status::BindingStatus>,
) -> Result<(), String> {
    crate::agent_env::ready().await;
    let _guard = BIND_LOCK.lock().await;
    let _file_locks = file_locks(tool);
    let mut journal_paths = model_state::revision_paths(tool);
    if tool == Tool::Codex {
        journal_paths.push(crate::codex_config::get_codex_auth_path());
    }
    let _journal = crate::services::assistant::tools::transaction::begin(
        Some(db),
        tool.app().as_str(),
        journal_paths,
    )?;

    if let Some(expected) = existing {
        require_existing_ofox_config(tool)?;
        let health = status::inspect_managed_fields(db, tool, Some(api_key))
            .map_err(|_| "无法确认现有 Ofox 接入配置，已停止启动修复。".to_string())?;
        if health.status != expected {
            return Err(health
                .message
                .unwrap_or_else(|| "Ofox 接入配置已变化，已停止启动修复。".into()));
        }
        // 修复会按模板重写，先采纳用户在 CLI 里选的模型。
        live_model::adopt_live_model(db, tool)?;
    }
    if tool == Tool::Codex {
        migrate_codex(db, || Some(api_key.to_string()))?;
    }
    let template = template(db, tool)?;
    let app = tool.app();
    let previous = previous_provider(db, &app)?;

    let existing = load_record(db, tool)?;
    let previous_text = existing.as_ref().map(|(text, _)| text.clone());
    let bound = bound_on_disk(tool)?;
    let mut envelope = match existing {
        // 磁盘上还是 Ofox 的配置：沿用记录，只加绑定方。
        Some((_, StoredRecord::Envelope(mut envelope))) if bound => {
            envelope.holders.insert(holder.to_string());
            envelope
        }
        // 旧版本的记录没有绑定前快照；带上它，解绑时还能用里面的默认路由。
        Some((_, StoredRecord::Legacy(record))) if bound => {
            BindEnvelope::legacy_adopted(holder, Some(record))
        }
        // 磁盘上已经是 Ofox 的配置、又没有记录（旧版本绑定的）：不能把它当成原样。
        None if bound => BindEnvelope::legacy_adopted(holder, None),
        // 没绑定过，或者上次解绑后记录没删掉：重新拍快照。
        _ => BindEnvelope::snapshot(
            holder,
            previous.clone(),
            tool.files()
                .iter()
                .map(|file| capture_baseline(*file))
                .collect::<Result<_, _>>()?,
        ),
    };
    let before = read_leaves(tool)?;
    let key = tool.record_key();
    db.upsert_bind_record(key, &serialize_record(&envelope)?)
        .map_err(|e| format!("保存 {} 绑定记录失败：{e}", tool.label()))?;

    let mut txn = FileTxn::new();
    let result = write_bound(tool, &template, api_key, true, &mut txn)
        .and_then(|()| store_written(db, tool, &mut envelope, &before))
        .and_then(|()| set_current_provider(db, &app, tool.provider_id()));
    if let Err(error) = result {
        let mut error = rollback_with(txn, error);
        if let Err(e) = write_previous_provider(db, &app, &previous) {
            error.push_str(&format!("；还原当前服务商也失败：{e}"));
        }
        let record_rollback = match previous_text {
            Some(text) => db.upsert_bind_record(key, &text),
            None => db.delete_bind_record(key),
        };
        if let Err(e) = record_rollback {
            error.push_str(&format!("；还原绑定记录也失败：{e}"));
        }
        return Err(error);
    }
    Ok(())
}

/// Explicitly restore missing connection fields using the saved model. Existing
/// managed values must agree with the saved binding before any file is written.
pub(crate) async fn restore_missing_binding(
    db: &Database,
    tool: Tool,
    holder: &str,
    still_bound: &[String],
    api_key: &str,
) -> Result<(), String> {
    crate::agent_env::ready().await;
    let _guard = BIND_LOCK.lock().await;
    let _file_locks = file_locks(tool);
    let _journal = crate::services::assistant::tools::transaction::begin(
        Some(db),
        tool.app().as_str(),
        model_state::revision_paths(tool),
    )?;
    let health = status::inspect(db, tool, Some(api_key))
        .map_err(|_| "无法确认配置缺失，已停止恢复，请检查文件权限和格式。".to_string())?;
    if health.status != status::BindingStatus::Missing {
        return Err(health
            .message
            .unwrap_or_else(|| "配置未缺失，无需恢复。".into()));
    }
    let existing = load_record(db, tool)?;
    let previous_text = existing.as_ref().map(|(text, _)| text.clone());
    let mut envelope = match existing {
        Some((_, StoredRecord::Envelope(envelope))) => envelope,
        Some((_, StoredRecord::Legacy(value))) => BindEnvelope::legacy_adopted(holder, Some(value)),
        None => BindEnvelope::legacy_adopted(holder, None),
    };
    envelope.holders.insert(holder.into());
    envelope.holders.extend(
        still_bound
            .iter()
            .filter_map(|app| tool_for(app))
            .filter(|(other, _)| *other == tool)
            .map(|(_, holder)| holder.to_string()),
    );
    let key = tool.record_key();
    let before = read_leaves(tool)
        .map_err(|_| "无法确认配置缺失，已停止恢复，请检查文件权限和格式。".to_string())?;
    db.upsert_bind_record(key, &serialize_record(&envelope)?)
        .map_err(|_| "保存绑定记录失败，已停止恢复。".to_string())?;
    let mut txn = FileTxn::new();
    let result = template(db, tool)
        .and_then(|template| write_bound(tool, &template, api_key, false, &mut txn))
        .and_then(|()| match status::inspect(db, tool, Some(api_key)) {
            Ok(health) if health.status == status::BindingStatus::Configured => Ok(()),
            _ => Err("恢复后的配置验证失败".to_string()),
        })
        .and_then(|()| store_written(db, tool, &mut envelope, &before));
    if result.is_err() {
        let error = rollback_with(txn, "恢复 Ofox 接入配置失败，请检查文件权限和内容。".into());
        let rollback = match previous_text {
            Some(text) => db.upsert_bind_record(key, &text),
            None => db.delete_bind_record(key),
        };
        return Err(match rollback {
            Ok(()) => error,
            Err(_) => format!("{error}；还原绑定记录也失败，请重试。"),
        });
    }
    Ok(())
}

fn remove_dir_if_empty(path: &Path) {
    // 目录里还有别的东西（失败）就留着。
    let _ = std::fs::remove_dir(path);
}

fn prefixed<'a>(shown: &str, keys: &'a [String]) -> impl Iterator<Item = String> + 'a {
    let shown = shown.to_string();
    keys.iter().map(move |key| format!("{shown}: {key}"))
}

/// 按快照还原受管文件，返回绑定时新建、现在可能已空的目录。
fn restore_snapshot(
    envelope: &BindEnvelope,
    report: &mut UnbindReport,
    dry_run: bool,
) -> Result<Vec<PathBuf>, String> {
    let currents = envelope
        .files
        .iter()
        .map(|baseline| read_text(Path::new(&baseline.path)))
        .collect::<Result<Vec<_>, _>>()?;
    let keeps = kept_fields(envelope, &currents)?;
    let mut txn = FileTxn::new();
    let mut dirs_to_prune = Vec::new();
    let result = (|| {
        for ((baseline, current), keep) in envelope.files.iter().zip(currents).zip(keeps) {
            let path = PathBuf::from(&baseline.path);
            let shown = display_path(&path);
            // Deleting a configuration is a user action. Unbind clears our bookkeeping,
            // but must never bring back a removed file or its containing directory.
            if current.is_none() {
                report.warn("configAlreadyMissing", Some(shown));
                continue;
            }
            let plan = baseline.file.plan_restore(
                baseline.original.as_deref(),
                current.as_deref(),
                keep,
            )?;
            report
                .restored_keys
                .extend(prefixed(&shown, &plan.restored_keys));
            report
                .removed_keys
                .extend(prefixed(&shown, &plan.removed_keys));
            report.kept_keys.extend(prefixed(&shown, &plan.kept_keys));
            match plan.content {
                Some(text) => {
                    if plan.exact {
                        report.exact_files.push(shown.clone());
                    }
                    if !baseline.existed {
                        report.warn("fileKeptHasOtherContent", Some(shown.clone()));
                    }
                    if !dry_run {
                        txn.write(&path, text.as_bytes())
                            .map_err(|e| e.to_string())?;
                        if let Some(mode) = baseline.mode {
                            txn.set_mode(&path, mode).map_err(|e| e.to_string())?;
                        }
                    }
                }
                None => {
                    if current.is_some() {
                        report.files_removed.push(shown.clone());
                        if !dry_run {
                            txn.remove(&path).map_err(|e| e.to_string())?;
                        }
                    }
                    if !baseline.dir_existed {
                        if let Some(parent) = path.parent() {
                            dirs_to_prune.push(parent.to_path_buf());
                        }
                    }
                }
            }
        }
        Ok(())
    })();
    if let Err(error) = result {
        return Err(rollback_with(txn, error));
    }
    if !report.kept_keys.is_empty() {
        report.warn("userValueKept", None);
    }
    Ok(dirs_to_prune)
}

/// 快照记的是拍快照时的路径；之后改过配置目录的话，现在的路径上可能也有 Ofox
/// 的配置。
fn paths_moved(envelope: &BindEnvelope) -> bool {
    envelope
        .files
        .iter()
        .any(|baseline| baseline.file.current_path() != Path::new(&baseline.path))
}

/// 没有快照时的尽力清理。返回是否找到了 Ofox 的配置。
fn apply_legacy_edits(
    edits: Vec<FileEdit>,
    report: &mut UnbindReport,
    dry_run: bool,
) -> Result<bool, String> {
    let mut txn = FileTxn::new();
    for edit in &edits {
        let shown = display_path(&edit.path);
        report
            .restored_keys
            .extend(prefixed(&shown, &edit.restored_keys));
        report
            .removed_keys
            .extend(prefixed(&shown, &edit.removed_keys));
        if edit.content.is_none() {
            report.files_removed.push(shown);
        }
        if dry_run {
            continue;
        }
        let result = match edit.content.as_deref() {
            Some(text) => txn.write(&edit.path, text.as_bytes()),
            None => txn.remove(&edit.path),
        };
        if let Err(e) = result {
            let error = format!("清理 {} 失败：{e}", display_path(&edit.path));
            return Err(rollback_with(txn, error));
        }
    }
    Ok(!edits.is_empty())
}

/// 解除工具的绑定。`still_bound` 是前端认为仍然绑定的其它工具，用来兼容只在
/// 前端记过 ChatGPT 绑定的旧安装。`dry_run` 只算不写（预览）。
pub(crate) async fn unbind(
    db: &Database,
    tool: Tool,
    holder: &str,
    still_bound: &[String],
    dry_run: bool,
) -> Result<UnbindReport, String> {
    crate::agent_env::ready().await;
    let _guard = BIND_LOCK.lock().await;
    let mut report = UnbindReport::new(holder, dry_run);
    let stored = load_record(db, tool)?.map(|(_, record)| record);
    let key = tool.record_key();

    let mut remaining: BTreeSet<String> = match &stored {
        Some(StoredRecord::Envelope(envelope)) => envelope.holders.clone(),
        _ => BTreeSet::new(),
    };
    remaining.extend(
        still_bound
            .iter()
            .filter_map(|app| tool_for(app))
            .filter(|(other, _)| *other == tool)
            .map(|(_, other_holder)| other_holder.to_string()),
    );
    remaining.remove(holder);
    if !remaining.is_empty() {
        report.shared_kept_by = remaining.into_iter().collect();
        if !dry_run {
            if let Some(StoredRecord::Envelope(mut envelope)) = stored {
                envelope.holders.remove(holder);
                db.upsert_bind_record(key, &serialize_record(&envelope)?)
                    .map_err(|e| format!("更新 {} 绑定记录失败：{e}", tool.label()))?;
            }
        }
        return Ok(report);
    }

    if !dry_run {
        disable_proxy_flag(db, &tool.app()).await?;
    }
    let _file_locks = file_locks(tool);

    match stored {
        Some(StoredRecord::Envelope(envelope)) if envelope.kind == RecordKind::Snapshot => {
            let dirs_to_prune = restore_snapshot(&envelope, &mut report, dry_run)?;
            if paths_moved(&envelope) && bound_on_disk(tool)? {
                apply_legacy_edits(legacy_edits(tool, None)?, &mut report, dry_run)?;
                report.warn("leftoverRemoved", None);
            }
            let target = provider_target(db, tool, Some(&envelope.previous_provider), &mut report)?;
            if !dry_run {
                apply_provider_target(db, tool, target)?;
                dirs_to_prune
                    .iter()
                    .for_each(|dir| remove_dir_if_empty(dir));
            }
        }
        stored => {
            for file in tool.files() {
                let path = file.current_path();
                if read_text(&path)?.is_none() {
                    report.warn("configAlreadyMissing", Some(display_path(&path)));
                }
            }
            let legacy = match &stored {
                Some(StoredRecord::Legacy(value)) => Some(value),
                Some(StoredRecord::Envelope(envelope)) => envelope.legacy.as_ref(),
                None => None,
            };
            let found = apply_legacy_edits(legacy_edits(tool, legacy)?, &mut report, dry_run)?;
            // 上次清理后服务商没切回来（比如中途出错）：这次补上。
            if found || provider_is_ofox(db, tool)? {
                report.legacy = found;
                let target = provider_target(db, tool, None, &mut report)?;
                if !dry_run {
                    apply_provider_target(db, tool, target)?;
                }
            } else {
                report.already_unbound = true;
            }
        }
    }

    if !dry_run {
        db.delete_bind_record(key)
            .map_err(|_| "清理本地绑定记录失败，请重试解除绑定。".to_string())?;
    }
    Ok(report)
}
