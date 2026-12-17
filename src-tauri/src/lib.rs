mod agent_env;
mod app_config;
mod app_store;
mod auto_launch;
mod claude_mcp;
mod claude_plugin;
mod codex_config;
mod commands;
mod config;
mod config_io;
mod database;
mod deeplink;
mod error;
mod gemini_config;
#[cfg(test)]
mod gemini_mcp;
pub mod hermes_config;
mod init_status;
mod json5_sections;
mod lastgood;
mod lightweight;
#[cfg(target_os = "linux")]
mod linux_fix;
mod mcp;
mod ofox_auth;
// `ofox_auth_sync` 模块在 bind 直写改造（commit 4）后整体废弃——OAuth
// access_token 不再被当 LLM key 写进 ofox-* provider 的 settings_config。
// 历史实现见 git log。
mod model_compat;
mod model_profiles;
mod model_selection;
mod native_tools;
mod ofox_apex;
mod ofox_api_keys;
mod ofox_endpoints;
mod ofox_secret;
mod openclaw_config;
mod opencode_config;
mod panic_hook;
#[cfg(debug_assertions)]
pub mod preview_eval;
mod prompt;
mod prompt_files;
mod provider;
mod provider_defaults;
mod proxy;
mod redact;
mod services;
mod session_manager;
mod settings;
mod store;
// Shared by the unit tests and (re-exported by tests/support.rs) the integration
// tests; the app never calls it.
#[doc(hidden)]
pub mod test_sandbox;

mod tray;
mod tray_popover;
mod usage_script;
mod workbuddy_config;
pub mod zip_security;

pub use app_config::{AppType, InstalledSkill, McpApps, McpServer, MultiAppConfig, SkillApps};
pub use codex_config::{get_codex_auth_path, get_codex_config_path, write_codex_live_atomic};
pub use commands::open_provider_terminal;
pub use commands::*;
pub use config::{get_claude_mcp_path, get_claude_settings_path, read_json_file, AGENT_DIR_VARS};
pub use database::Database;
pub use deeplink::{import_provider_from_deeplink, parse_deeplink_url, DeepLinkImportRequest};
pub use error::AppError;
pub use gemini_config::get_gemini_settings_path;
pub use mcp::{
    import_from_claude, import_from_codex, import_from_gemini, import_from_hermes,
    import_from_opencode, remove_server_from_claude, remove_server_from_codex,
    remove_server_from_gemini, remove_server_from_hermes, remove_server_from_opencode,
    strip_ignored_type_from_codex_config, sync_enabled_to_claude, sync_enabled_to_codex,
    sync_enabled_to_gemini, sync_single_server_to_claude, sync_single_server_to_codex,
    sync_single_server_to_gemini, sync_single_server_to_hermes, sync_single_server_to_opencode,
};
pub use provider::{Provider, ProviderMeta};
pub use services::assistant;
#[cfg(windows)]
pub use services::assistant::documents::runner::verify_windows_document_engines;
pub use services::library::{
    apply_operation as apply_resource_operation, assistant_target, delete_mcp_draft,
    preview_mcp_resource, recover_operation as recover_resource_operation, save_mcp_draft,
    skill_resource::preview as preview_skills_resource, Operation as ResourceOperation,
};
pub use services::{
    skill::{migrate_skills_to_ssot, ImportSkillSelection},
    ConfigService, EndpointLatency, McpService, PromptService, ProviderService, ProxyService,
    SkillService, SpeedtestService,
};
pub use settings::{
    reload_settings, reset_unreadable, settings_health, update_settings, AppSettings,
    SettingsHealth, SettingsHealthState,
};
pub use store::AppState;
use tauri_plugin_deep_link::DeepLinkExt;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

use std::sync::Arc;
#[cfg(target_os = "macos")]
use tauri::image::Image;
use tauri::tray::{TrayIconBuilder, TrayIconEvent};
use tauri::RunEvent;
use tauri::{Emitter, Listener, Manager};

fn redact_url_for_log(url_str: &str) -> String {
    match url::Url::parse(url_str) {
        Ok(url) if ["ccswitch", "ofoxswitch"].contains(&url.scheme()) => {
            format!("{}://[redacted]", url.scheme())
        }
        _ => "[redacted]".into(),
    }
}

fn deeplink_error_view(url_str: &str, _error: &crate::AppError) -> serde_json::Value {
    serde_json::json!({"url":redact_url_for_log(url_str),"error":"deeplink.invalidLink"})
}

#[cfg(test)]
mod assistant_wiring_tests {
    /// Chat and its attachment intake (S2 picker, dropped and pasted files)
    /// only: no approval, memory, export, purge, backup or usage command
    /// reaches the renderer.
    #[test]
    fn only_the_chat_assistant_commands_are_registered() {
        let source = include_str!("lib.rs");
        // The last one: this test's own text names the macro too.
        let handler = source
            .rsplit_once("tauri::generate_handler![")
            .unwrap()
            .1
            .split_once("]);")
            .unwrap()
            .0;
        let mut registered: Vec<_> = handler
            .lines()
            .map(|line| line.trim().trim_end_matches(','))
            .filter_map(|line| line.strip_prefix("commands::"))
            .filter(|name| name.starts_with("assistant_"))
            .collect();
        registered.sort_unstable();
        assert_eq!(
            registered,
            [
                "assistant_backup",
                "assistant_bootstrap",
                "assistant_cancel_video",
                "assistant_compact",
                "assistant_create_local_diagnostic",
                "assistant_create_session",
                "assistant_delete_session",
                "assistant_discard_audio",
                "assistant_empty_trash",
                "assistant_export_markdown",
                "assistant_file_preview",
                "assistant_file_preview_html",
                "assistant_file_preview_page",
                "assistant_fork",
                "assistant_get_preferences",
                "assistant_get_session",
                "assistant_import_audio",
                "assistant_import_drop",
                "assistant_import_pasted",
                "assistant_list_sessions",
                "assistant_list_skills",
                "assistant_list_video_projects",
                "assistant_local_changes",
                "assistant_pick_attachments",
                "assistant_pick_audio",
                "assistant_quote_media",
                "assistant_regenerate_media",
                "assistant_respond_approval",
                "assistant_restore",
                "assistant_restore_local_changes",
                "assistant_resume_video",
                "assistant_save_media",
                "assistant_send",
                "assistant_set_permission",
                "assistant_set_preferences",
                "assistant_set_search_provider",
                "assistant_steer",
                "assistant_stop",
                "assistant_switch_version",
                "assistant_synthesize_audio",
                "assistant_transcribe_audio",
                "assistant_update_session",
                "assistant_usage_summary",
                "assistant_video_budget",
                "assistant_video_cut",
                "assistant_video_frame_quote",
                "assistant_video_platforms",
                "assistant_video_quality",
                "assistant_video_retake",
                "assistant_video_revision",
            ]
        );
    }
}

#[cfg(test)]
mod resource_logging_tests {
    #[test]
    fn deeplink_errors_never_export_private_url_or_parser_values() {
        let value = super::deeplink_error_view(
            "ccswitch://v1/import?config=private-fixture",
            &crate::AppError::InvalidInput("invalid private-fixture".into()),
        );
        assert!(!value.to_string().contains("private-fixture"));
        let source = include_str!("lib.rs");
        let handler = source
            .rsplit_once("fn handle_deep_link")
            .unwrap()
            .1
            .split("\n    true\n}")
            .next()
            .unwrap();
        assert!(!handler.contains("log::debug!(\"Deep link URL (raw)"));
        assert!(!source.contains("log::info!(\"RunEvent::Opened with URL: {url_str}\")"));
        for url in [
            "private-fixture",
            "ccswitch://private-fixture/private-fixture?private-fixture=secret",
        ] {
            assert!(!super::redact_url_for_log(url).contains("private-fixture"));
        }
    }

    #[test]
    fn the_ipc_parser_uses_safe_errors_and_never_logs_raw_links() {
        let error = crate::commands::parse_deeplink(
            "ccswitch://v1/private-fixture?apiKey=private-fixture".into(),
        )
        .unwrap_err();
        assert!(!error.contains("private-fixture"));
        assert!(!include_str!("commands/deeplink.rs")
            .contains("log::info!(\"Parsing deep link URL: {url}\")"));
    }
}

/// 统一处理 ccswitch:// 和 ofoxswitch:// 深链接 URL
///
/// - 解析深链接 URL
/// - 向前端发射 `deeplink-import` / `deeplink-error` 事件
/// - 可选：在成功时聚焦主窗口
fn handle_deeplink_url(
    app: &tauri::AppHandle,
    url_str: &str,
    focus_main_window: bool,
    source: &str,
) -> bool {
    // Normalize ofoxswitch:// to ccswitch:// for standard deep link handling
    let normalized = if url_str.starts_with("ofoxswitch://") {
        url_str.replacen("ofoxswitch://", "ccswitch://", 1)
    } else if url_str.starts_with("ccswitch://") {
        url_str.to_string()
    } else {
        return false;
    };

    let redacted_url = redact_url_for_log(&normalized);
    log::info!("✓ Deep link URL detected from {source}: {redacted_url}");

    match crate::deeplink::parse_deeplink_url(&normalized) {
        Ok(request) => {
            log::info!(
                "✓ Successfully parsed deep link: resource={}, app={:?}, name={:?}",
                request.resource,
                request.app,
                request.name
            );

            if let Err(e) = app.emit("deeplink-import", &request) {
                log::error!("✗ Failed to emit deeplink-import event: {e}");
            } else {
                log::info!("✓ Emitted deeplink-import event to frontend");
            }

            if focus_main_window {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.unminimize();
                    let _ = window.show();
                    let _ = window.set_focus();
                    #[cfg(target_os = "linux")]
                    {
                        linux_fix::nudge_main_window(window.clone());
                    }
                    log::info!("✓ Window shown and focused");
                }
            }
        }
        Err(e) => {
            log::error!("✗ Failed to parse deep link URL");

            if let Err(emit_err) = app.emit("deeplink-error", deeplink_error_view(url_str, &e)) {
                log::error!("✗ Failed to emit deeplink-error event: {emit_err}");
            }
        }
    }

    true
}

/// 前端在切换服务商、保存设置后调用。托盘左右键都打开 popover，不再把原生
/// 菜单装回托盘：装上后右键会弹出旧菜单而不是 popover（见 `tray::refresh_tray_menu`）。
#[tauri::command]
async fn update_tray_menu(app: tauri::AppHandle) -> Result<bool, String> {
    tray::refresh_tray_menu(&app);
    Ok(true)
}

#[cfg(target_os = "macos")]
fn macos_tray_icon() -> Option<Image<'static>> {
    const ICON_BYTES: &[u8] = include_bytes!("../icons/tray/macos/statusbar_template_3x.png");

    match Image::from_bytes(ICON_BYTES) {
        Ok(icon) => Some(icon),
        Err(err) => {
            log::warn!("Failed to load macOS tray icon: {err}");
            None
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // 设置 panic hook，在应用崩溃时记录日志到 <app_config_dir>/crash.log（默认 ~/.ofox-desktop/crash.log）
    panic_hook::setup_panic_hook();

    let mut builder = tauri::Builder::default();

    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            log::info!("=== Single Instance Callback Triggered ===");
            log::debug!("Args count: {}", args.len());
            for (i, arg) in args.iter().enumerate() {
                log::debug!("  arg[{i}]: {}", redact_url_for_log(arg));
            }

            if crate::lightweight::is_lightweight_mode() {
                if let Err(e) = crate::lightweight::exit_lightweight_mode(app) {
                    log::error!("退出轻量模式重建窗口失败: {e}");
                }
            }

            // Check for deep link URL in args (mainly for Windows/Linux command line)
            let mut found_deeplink = false;
            for arg in &args {
                if handle_deeplink_url(app, arg, false, "single_instance args") {
                    found_deeplink = true;
                    break;
                }
            }

            if !found_deeplink {
                log::info!("ℹ No deep link URL found in args (this is expected on macOS when launched via system)");
            }

            // Show and focus window regardless
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
                #[cfg(target_os = "linux")]
                {
                    linux_fix::nudge_main_window(window.clone());
                }
            }
        }));
    }

    let builder = builder
        .register_asynchronous_uri_scheme_protocol("assistant-media", |ctx,request,responder| {
            let host=ctx.app_handle().try_state::<Arc<services::assistant::AssistantHost>>().map(|host|host.inner().clone());
            tauri::async_runtime::spawn(async move {
                let response=match host {
                    Some(host)=>host.media_response(request).await,
                    None=>tauri::http::Response::builder().status(403).body(Vec::<u8>::new()).unwrap(),
                };
                responder.respond(response);
            });
        })
        // 注册 deep-link 插件（处理 macOS AppleEvent 和其他平台的深链接）
        .plugin(tauri_plugin_deep_link::init())
        // 拦截窗口关闭：根据设置决定是否最小化到托盘
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::DragDrop(drag) = event {
                commands::handle_assistant_drag_drop(window.app_handle(), drag);
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let settings = crate::settings::get_settings();

                if settings.minimize_to_tray_on_close {
                    api.prevent_close();
                    let _ = window.hide();
                    #[cfg(target_os = "windows")]
                    {
                        let _ = window.set_skip_taskbar(true);
                    }
                    #[cfg(target_os = "macos")]
                    {
                        tray::apply_tray_policy(window.app_handle(), false);
                    }
                } else {
                    window.app_handle().exit(0);
                }
            }
        })
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_store::Builder::new().build())
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            // Keep ring as the TLS crypto provider to avoid aws-lc-rs native build toolchains on Windows.
            #[allow(deprecated)]
            let _ = rustls::crypto::ring::default_provider().install_default();

            // 预先刷新 Store 覆盖配置，确保后续路径读取正确（日志/数据库等）
            app_store::refresh_app_config_dir_override(app.handle());
            panic_hook::init_app_config_dir(crate::config::get_app_config_dir());

            // 注册 Updater 插件（桌面端）
            #[cfg(desktop)]
            {
                if let Err(e) = app
                    .handle()
                    .plugin(tauri_plugin_updater::Builder::new().build())
                {
                    // 若配置不完整（如缺少 pubkey），跳过 Updater 而不中断应用
                    log::warn!("初始化 Updater 插件失败，已跳过：{e}");
                }
            }
            // 初始化日志（单文件输出到 <app_config_dir>/logs/ofox-switch.log）
            {
                use tauri_plugin_log::{RotationStrategy, Target, TargetKind, TimezoneStrategy};

                let log_dir = panic_hook::get_log_dir();

                // 确保日志目录存在
                if let Err(e) = std::fs::create_dir_all(&log_dir) {
                    eprintln!("创建日志目录失败: {e}");
                }

                // 启动时删除旧日志文件，实现单文件覆盖效果
                let log_file_path = log_dir.join("ofox-switch.log");
                let _ = std::fs::remove_file(&log_file_path);

                app.handle().plugin(
                    tauri_plugin_log::Builder::default()
                        // 初始化为 Trace，允许后续通过 log::set_max_level() 动态调整级别
                        .level(log::LevelFilter::Trace)
                        .targets([
                            Target::new(TargetKind::Stdout),
                            Target::new(TargetKind::Folder {
                                path: log_dir,
                                file_name: Some("ofox-switch".into()),
                            }),
                        ])
                        // 单文件模式：启动时删除旧文件，达到大小时轮转
                        // 注意：KeepSome(n) 内部会做 n-2 运算，n=1 会导致 usize 下溢
                        // KeepSome(2) 是最小安全值，表示不保留轮转文件
                        .rotation_strategy(RotationStrategy::KeepSome(2))
                        // 单文件大小限制 1GB
                        .max_file_size(1024 * 1024 * 1024)
                        .timezone_strategy(TimezoneStrategy::UseLocal)
                        // 放在 timezone_strategy 之后（它会重设行格式）：每条日志先脱敏再落盘
                        .format(redact::log_format)
                        .build(),
                )?;
            }

            // CODEX_HOME / CLAUDE_CONFIG_DIR as the user's login shell has them: use the
            // snapshot saved by the last run now and refresh it in the background, or,
            // on a first launch, ask the shell now (in parallel with the steps below).
            crate::agent_env::start();

            // 初始化数据库
            let app_config_dir = crate::config::get_app_config_dir();
            let db_path = app_config_dir.join("ofox-desktop.db");
            let json_path = app_config_dir.join("config.json");

            // 检查是否需要从 config.json 迁移到 SQLite
            let has_json = json_path.exists();
            let has_db = db_path.exists();

            // 如果需要迁移，先验证 config.json 是否可以加载（在创建数据库之前）
            // 这样如果加载失败用户选择退出，数据库文件还没被创建，下次可以正常重试
            let migration_config = if !has_db && has_json {
                log::info!("检测到旧版配置文件，验证配置文件...");

                // 循环：支持用户重试加载配置文件
                loop {
                    match crate::app_config::MultiAppConfig::load() {
                        Ok(config) => {
                            log::info!("✓ 配置文件加载成功");
                            break Some(config);
                        }
                        Err(e) => {
                            log::error!("加载旧配置文件失败: {e}");
                            // 弹出系统对话框让用户选择
                            if !show_migration_error_dialog(app.handle(), &e.to_string()) {
                                // 用户选择退出（此时数据库还没创建，下次启动可以重试）
                                log::info!("用户选择退出程序");
                                std::process::exit(1);
                            }
                            // 用户选择重试，继续循环
                            log::info!("用户选择重试加载配置文件");
                        }
                    }
                }
            } else {
                None
            };

            // 现在创建数据库（包含 Schema 迁移）
            //
            // 说明：从 v3.8.* 升级的用户通常会走到这里的 SQLite schema 迁移，
            // 若迁移失败（数据库损坏/权限不足/user_version 过新等），需要给用户明确提示，
            // 否则表现可能只是“应用打不开/闪退”。
            let db = loop {
                match crate::database::Database::init() {
                    Ok(db) => break Arc::new(db),
                    Err(e) => {
                        log::error!("Failed to init database: {e}");

                        if !show_database_init_error_dialog(app.handle(), &db_path, &e.to_string())
                        {
                            log::info!("用户选择退出程序");
                            std::process::exit(1);
                        }

                        log::info!("用户选择重试初始化数据库");
                    }
                }
            };

            // 如果有预加载的配置，执行迁移
            if let Some(config) = migration_config {
                log::info!("开始执行数据迁移...");

                match db.migrate_from_json(&config) {
                    Ok(_) => {
                        log::info!("✓ 配置迁移成功");
                        // 标记迁移成功，供前端显示 Toast
                        crate::init_status::set_migration_success();
                        // 归档旧配置文件（重命名而非删除，便于用户恢复）
                        let archive_path = json_path.with_extension("json.migrated");
                        if let Err(e) = std::fs::rename(&json_path, &archive_path) {
                            log::warn!("归档旧配置文件失败: {e}");
                        } else {
                            log::info!("✓ 旧配置已归档为 config.json.migrated");
                        }
                    }
                    Err(e) => {
                        // 配置加载成功但迁移失败的情况极少（磁盘满等），仅记录日志
                        log::error!("配置迁移失败: {e}，将从现有配置导入");
                    }
                }
            }

            let app_state = AppState::new(db);

            // 设置 AppHandle 用于代理故障转移时的 UI 更新
            app_state.proxy_service.set_app_handle(app.handle().clone());

            // The steps below read Codex / Claude files (skills migration, importing
            // the live config, relocating legacy bind rows, and the takeover check they
            // run), and everything after setup relies on the snapshot existing too.
            // With a snapshot saved by an earlier run this returns at once. Only a first
            // launch (or one after the saved file is gone) waits for the login shell:
            // about a second with a typical zsh rc (measured 0.9-1.2 s), at most 5 s,
            // minus the time DB init above already used while the shell ran in parallel.
            tauri::async_runtime::block_on(crate::agent_env::ready());

            // ============================================================
            // 按表独立判断的导入逻辑（各类数据独立检查，互不影响）
            // ============================================================

            // 1. 初始化默认 Skills 仓库（已有内置检查：表非空则跳过）
            match app_state.db.init_default_skill_repos() {
                Ok(count) if count > 0 => {
                    log::info!("✓ Initialized {count} default skill repositories");
                }
                Ok(_) => {} // 表非空，静默跳过
                Err(e) => log::warn!("✗ Failed to initialize default skill repos: {e}"),
            }

            // 1.1. Skills 统一管理迁移：当数据库迁移到 v3 结构后，自动从各应用目录导入到 SSOT
            // 触发条件由 schema 迁移设置 settings.skills_ssot_migration_pending = true 控制。
            match app_state.db.get_setting("skills_ssot_migration_pending") {
                Ok(Some(flag)) if flag == "true" || flag == "1" => {
                    // 安全保护：如果用户已经有 v3 结构的 Skills 数据，就不要自动清空重建。
                    let has_existing = app_state
                        .db
                        .get_all_installed_skills()
                        .map(|skills| !skills.is_empty())
                        .unwrap_or(false);

                    if has_existing {
                        log::info!(
                            "Detected skills_ssot_migration_pending but skills table not empty; skipping auto import."
                        );
                        let _ = app_state
                            .db
                            .set_setting("skills_ssot_migration_pending", "false");
                    } else {
                        match crate::services::skill::migrate_skills_to_ssot(&app_state.db) {
                            Ok(count) => {
                                log::info!("✓ Auto imported {count} skill(s) into SSOT");
                                if count > 0 {
                                    crate::init_status::set_skills_migration_result(count);
                                }
                                let _ = app_state
                                    .db
                                    .set_setting("skills_ssot_migration_pending", "false");
                            }
                            Err(e) => {
                                log::warn!("✗ Failed to auto import legacy skills to SSOT: {e}");
                                crate::init_status::set_skills_migration_error(e.to_string());
                                // 保留 pending 标志，方便下次启动重试
                            }
                        }
                    }
                }
                Ok(_) => {} // 未开启迁移标志，静默跳过
                Err(e) => log::warn!("✗ Failed to read skills migration flag: {e}"),
            }

            // 1.5. 自动导入 live 配置 + seed 官方预设供应商（Claude / Codex / Gemini）
            //
            // 先 import 后 seed 是有意为之：先把用户手动配置的 settings.json / auth.json / .env
            // 落成 "default" provider 设为 current，再追加官方预设（is_current=false）。
            // 这样用户切到官方预设时，回填机制会保护原 live 配置不丢失。
            //
            // 捕获首次运行快照：所有全新装用户都会看到欢迎弹窗介绍 Ofox Switch 的工作方式。
            // 读失败时默认不弹，宁可漏弹也不要因为故障打扰用户。
            let first_run_already_confirmed = crate::settings::get_settings()
                .first_run_notice_confirmed
                .unwrap_or(false);
            let fresh_install_at_startup =
                app_state.db.is_providers_empty().unwrap_or(false);

            for app_type in
                crate::app_config::AppType::all().filter(|t| !t.is_additive_mode())
            {
                match crate::services::provider::import_default_config(
                    &app_state,
                    app_type,
                ) {
                    Ok(true) => log::info!(
                        "✓ Imported live config for {} as default provider",
                        app_type.as_str()
                    ),
                    Ok(false) => log::debug!(
                        "○ {} already has providers; live import skipped",
                        app_type.as_str()
                    ),
                    Err(e) => log::debug!(
                        "○ No live config to import for {}: {e}",
                        app_type.as_str()
                    ),
                }
            }

            match app_state.db.init_default_official_providers() {
                Ok(count) if count > 0 => {
                    log::info!("✓ Seeded {count} official provider(s)");
                }
                Ok(_) => {}
                Err(e) => log::warn!("✗ Failed to seed official providers: {e}"),
            }

            match app_state.db.init_default_ofox_providers() {
                Ok(count) if count > 0 => {
                    log::info!("✓ Seeded {count} OfoxAI provider(s)");
                }
                Ok(_) => {}
                Err(e) => log::warn!("✗ Failed to seed OfoxAI providers: {e}"),
            }

            // 旧版把 Ofox 绑定数据和接管备份混存在 proxy_live_backup，退出/崩溃
            // 清理会整表删除。搬到本机专属的 ofox_bind_snapshot（可重复执行）。
            // 必须早于下面异步任务里的 recover_from_crash——它会清空旧表。
            match crate::services::ofox_bind::relocate::relocate_legacy_rows(&app_state.db, |app| {
                app_state
                    .proxy_service
                    .detect_takeover_in_live_config_for_app(app)
            }) {
                Ok(moved) if !moved.is_empty() => {
                    log::info!("✓ Relocated Ofox bind records: {moved:?}");
                }
                Ok(_) => {}
                Err(e) => log::warn!("✗ Failed to relocate Ofox bind records: {e}"),
            }

            // OpenCode's legacy compatible adapter expects streamed
            // `delta.content`, while Ofox's Chat Completions endpoint returns
            // a final `message.content` event. Migrate only the Ofox-managed
            // provider to the Responses adapter; unrelated providers remain
            // untouched.
            match crate::opencode_config::migrate_ofox_provider_transport() {
                Ok(true) => log::info!("✓ Migrated Ofox OpenCode provider to Responses API"),
                Ok(false) => {}
                Err(e) => log::warn!("✗ Failed to migrate Ofox OpenCode provider: {e}"),
            }

            // 老用户 / 已确认的路径由 `fresh_install_at_startup` 自行拦截，这里不做写入。
            // 字段只由前端在用户点击"我知道了"时 save_settings 回写，语义是"用户显式确认过"。
            if !first_run_already_confirmed && fresh_install_at_startup {
                log::info!("✓ First-run welcome notice pending");
            }

            // 1.6. 自动同步 OpenCode / OpenClaw 的 live providers 到数据库
            //
            // additive 模式（OpenCode / OpenClaw）的 import 函数本身按 id 幂等，
            // 已有的 provider 会被跳过，所以每次启动都跑是安全的——既保证新装
            // 用户开箱可见 live 中的供应商，也让外部修改的 live 文件能在重启
            // 后同步到数据库（与之前依赖前端"导入当前配置"按钮手动触发不同）。
            //
            // 底层 read_*_config 在文件不存在时返回默认空配置，因此新装且无
            // live 文件的用户走 Ok(0) 路径，不会产生错误日志噪音。
            match crate::services::provider::import_opencode_providers_from_live(&app_state) {
                Ok(count) if count > 0 => {
                    log::info!("✓ Imported {count} OpenCode provider(s) from live config");
                }
                Ok(_) => log::debug!("○ No new OpenCode providers to import"),
                Err(e) => log::warn!("✗ Failed to import OpenCode providers: {e}"),
            }
            match crate::services::provider::import_openclaw_providers_from_live(&app_state) {
                Ok(count) if count > 0 => {
                    log::info!("✓ Imported {count} OpenClaw provider(s) from live config");
                }
                Ok(_) => log::debug!("○ No new OpenClaw providers to import"),
                Err(e) => log::warn!("✗ Failed to import OpenClaw providers: {e}"),
            }
            match crate::services::provider::import_hermes_providers_from_live(&app_state) {
                Ok(count) if count > 0 => {
                    log::info!("✓ Imported {count} Hermes provider(s) from live config");
                }
                Ok(_) => log::debug!("○ No new Hermes providers to import"),
                Err(e) => log::warn!("✗ Failed to import Hermes providers: {e}"),
            }

            // 2. OMO 配置导入（当数据库中无 OMO provider 时，从本地文件导入）
            {
                let has_omo = app_state
                    .db
                    .get_all_providers("opencode")
                    .map(|providers| providers.values().any(|p| p.category.as_deref() == Some("omo")))
                    .unwrap_or(false);
                if !has_omo {
                    match crate::services::OmoService::import_from_local(&app_state, &crate::services::omo::STANDARD) {
                        Ok(provider) => {
                            log::info!("✓ Imported OMO config from local as provider '{}'", provider.name);
                        }
                        Err(AppError::OmoConfigNotFound) => {
                            log::debug!("○ No OMO config to import");
                        }
                        Err(e) => {
                            log::warn!("✗ Failed to import OMO config from local: {e}");
                        }
                    }
                }
            }

            // 2.3 OMO Slim config import (when no omo-slim provider in DB, import from local)
            {
                let has_omo_slim = app_state
                    .db
                    .get_all_providers("opencode")
                    .map(|providers| {
                        providers
                            .values()
                            .any(|p| p.category.as_deref() == Some("omo-slim"))
                    })
                    .unwrap_or(false);
                if !has_omo_slim {
                    match crate::services::OmoService::import_from_local(&app_state, &crate::services::omo::SLIM) {
                        Ok(provider) => {
                            log::info!(
                                "✓ Imported OMO Slim config from local as provider '{}'",
                                provider.name
                            );
                        }
                        Err(AppError::OmoConfigNotFound) => {
                            log::debug!("○ No OMO Slim config to import");
                        }
                        Err(e) => {
                            log::warn!("✗ Failed to import OMO Slim config from local: {e}");
                        }
                    }
                }
            }

            // 3. 导入 MCP 服务器配置（表空时触发）
            if app_state.db.is_mcp_table_empty().unwrap_or(false) {
                log::info!("MCP table empty, importing from live configurations...");

                match crate::services::mcp::McpService::import_from_claude(&app_state) {
                    Ok(count) if count > 0 => {
                        log::info!("✓ Imported {count} MCP server(s) from Claude");
                    }
                    Ok(_) => log::debug!("○ No Claude MCP servers found to import"),
                    Err(e) => log::warn!("✗ Failed to import Claude MCP: {e}"),
                }

                match crate::services::mcp::McpService::import_from_codex(&app_state) {
                    Ok(count) if count > 0 => {
                        log::info!("✓ Imported {count} MCP server(s) from Codex");
                    }
                    Ok(_) => log::debug!("○ No Codex MCP servers found to import"),
                    Err(e) => log::warn!("✗ Failed to import Codex MCP: {e}"),
                }

                match crate::services::mcp::McpService::import_from_gemini(&app_state) {
                    Ok(count) if count > 0 => {
                        log::info!("✓ Imported {count} MCP server(s) from Gemini");
                    }
                    Ok(_) => log::debug!("○ No Gemini MCP servers found to import"),
                    Err(e) => log::warn!("✗ Failed to import Gemini MCP: {e}"),
                }

                match crate::services::mcp::McpService::import_from_opencode(&app_state) {
                    Ok(count) if count > 0 => {
                        log::info!("✓ Imported {count} MCP server(s) from OpenCode");
                    }
                    Ok(_) => log::debug!("○ No OpenCode MCP servers found to import"),
                    Err(e) => log::warn!("✗ Failed to import OpenCode MCP: {e}"),
                }

                match crate::services::mcp::McpService::import_from_hermes(&app_state) {
                    Ok(count) if count > 0 => {
                        log::info!("✓ Imported {count} MCP server(s) from Hermes");
                    }
                    Ok(_) => log::debug!("○ No Hermes MCP servers found to import"),
                    Err(e) => log::warn!("✗ Failed to import Hermes MCP: {e}"),
                }
            }

            // 4. 导入提示词文件（表空时触发）
            if app_state.db.is_prompts_table_empty().unwrap_or(false) {
                log::info!("Prompts table empty, importing from live configurations...");

                for app in [
                    crate::app_config::AppType::Claude,
                    crate::app_config::AppType::Codex,
                    crate::app_config::AppType::Gemini,
                    crate::app_config::AppType::OpenCode,
                    crate::app_config::AppType::OpenClaw,
                    crate::app_config::AppType::Hermes,
                ] {
                    match crate::services::prompt::PromptService::import_from_file_on_first_launch(
                        &app_state,
                        app,
                    ) {
                        Ok(count) if count > 0 => {
                            log::info!("✓ Imported {count} prompt(s) for {}", app.as_str());
                        }
                        Ok(_) => log::debug!("○ No prompt file found for {}", app.as_str()),
                        Err(e) => log::warn!("✗ Failed to import prompt for {}: {e}", app.as_str()),
                    }
                }
            }

            // 迁移旧的 app_config_dir 配置到 Store
            if let Err(e) = app_store::migrate_app_config_dir_from_settings(app.handle()) {
                log::warn!("迁移 app_config_dir 失败: {e}");
            }

            // 启动阶段不再无条件保存,避免意外覆盖用户配置。

            // 注册 deep-link URL 处理器（使用正确的 DeepLinkExt API）
            log::info!("=== Registering deep-link URL handler ===");

            // Linux 和 Windows 调试模式需要显式注册
            #[cfg(any(target_os = "linux", all(debug_assertions, windows)))]
            {
                #[cfg(target_os = "linux")]
                {
                    // Use Tauri's path API to get correct path (includes app identifier)
                    // tauri-plugin-deep-link writes to: ~/.local/share/com.ccswitch.desktop/applications/cc-switch-handler.desktop
                    // Only register if .desktop file doesn't exist to avoid overwriting user customizations
                    let should_register = app
                        .path()
                        .data_dir()
                        .map(|d| !d.join("applications/ofox-switch-handler.desktop").exists())
                        .unwrap_or(true);

                    if should_register {
                        if let Err(e) = app.deep_link().register_all() {
                            log::error!("✗ Failed to register deep link schemes: {}", e);
                        } else {
                            log::info!("✓ Deep link schemes registered (Linux)");
                        }
                    } else {
                        log::info!("⊘ Deep link handler already exists, skipping registration");
                    }
                }

                #[cfg(all(debug_assertions, windows))]
                {
                    if let Err(e) = app.deep_link().register_all() {
                        log::error!("✗ Failed to register deep link schemes: {}", e);
                    } else {
                        log::info!("✓ Deep link schemes registered (Windows debug)");
                    }
                }
            }

            // 注册 URL 处理回调（所有平台通用）
            app.deep_link().on_open_url({
                let app_handle = app.handle().clone();
                move |event| {
                    log::info!("=== Deep Link Event Received (on_open_url) ===");
                    let urls = event.urls();
                    log::info!("Received {} URL(s)", urls.len());

                    if crate::lightweight::is_lightweight_mode() {
                        if let Err(e) = crate::lightweight::exit_lightweight_mode(&app_handle) {
                            log::error!("退出轻量模式重建窗口失败: {e}");
                        }
                    }

                    for (i, url) in urls.iter().enumerate() {
                        let url_str = url.as_str();
                        log::debug!("  URL[{i}]: {}", redact_url_for_log(url_str));

                        if handle_deeplink_url(&app_handle, url_str, true, "on_open_url") {
                            break; // Process only first ccswitch:// URL
                        }
                    }
                }
            });
            log::info!("✓ Deep-link URL handler registered");

            // 创建动态托盘菜单
            //
            // 历史上这个 menu 会绑到 tray 上做 macOS/Windows 右键菜单，但 OFox
            // 改版后右键也统一走 popover 窗口（与左键一致），所以不再 `.menu()`
            // 它，只调用 `create_tray_menu` 是为了保留 provider/工具的状态构建
            // 路径——避免下面那一摞 set_menu 调用突然踩空。`refresh_tray_menu`
            // 已被改写成 noop，create 出来的 menu 这里就直接丢弃。
            let _menu = tray::create_tray_menu(app.handle(), &app_state)?;

            // 构建托盘
            //
            // 左/右键都走自定义 popover——不绑 native menu。Tauri 2.x 的
            // tray-icon 在没绑 menu 时，所有鼠标事件都会进 `on_tray_icon_event`，
            // 这是把右键统一成左键行为的最干净做法（show_menu_on_left_click
            // 只能控制左键不弹 menu，右键的 native popup 必须靠"不绑"来禁用）。
            let mut tray_builder = TrayIconBuilder::with_id(tray::TRAY_ID)
                .on_tray_icon_event(|tray, event| match event {
                    // 鼠标按键松开时切换 popover——左键和右键走同一逻辑。
                    //
                    // 用 button_state == Up 而不是 Down，避免在 macOS 上"按下
                    // 还没抬起"那一帧 popover 已弹但鼠标还在按着导致 focus
                    // 错乱。两个按键统一一份代码，没有任何 button-specific 逻辑。
                    TrayIconEvent::Click {
                        button: tauri::tray::MouseButton::Left | tauri::tray::MouseButton::Right,
                        button_state: tauri::tray::MouseButtonState::Up,
                        rect,
                        ..
                    } => {
                        let app = tray.app_handle().clone();
                        // 同时刷新用量缓存
                        tauri::async_runtime::spawn(async move {
                            crate::tray::refresh_all_usage_in_tray(&app).await;
                        });
                        if let Err(e) = crate::tray_popover::toggle_popover(tray.app_handle(), rect) {
                            log::error!("切换 tray popover 失败: {e}");
                        }
                    }
                    // 鼠标悬停时刷新用量缓存
                    TrayIconEvent::Enter { .. } => {
                        let app = tray.app_handle().clone();
                        tauri::async_runtime::spawn(async move {
                            crate::tray::refresh_all_usage_in_tray(&app).await;
                        });
                    }
                    _ => log::debug!("unhandled event {event:?}"),
                })
                .show_menu_on_left_click(false);

            // 使用平台对应的托盘图标（macOS 使用模板图标适配深浅色）
            #[cfg(target_os = "macos")]
            {
                if let Some(icon) = macos_tray_icon() {
                    tray_builder = tray_builder.icon(icon).icon_as_template(true);
                } else if let Some(icon) = app.default_window_icon() {
                    log::warn!("Falling back to default window icon for tray");
                    tray_builder = tray_builder.icon(icon.clone());
                } else {
                    log::warn!("Failed to load macOS tray icon for tray");
                }
            }

            #[cfg(not(target_os = "macos"))]
            {
                if let Some(icon) = app.default_window_icon() {
                    tray_builder = tray_builder.icon(icon.clone());
                } else {
                    log::warn!("Failed to get default window icon for tray");
                }
            }

            let _tray = tray_builder.build(app)?;
            // Windows：等启动完成后预先建好 popover，否则第一次点托盘图标只闪一下。
            // 在后台线程里建：Windows 上在主线程同步创建 webview 窗口会卡死。
            #[cfg(target_os = "windows")]
            {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                    crate::tray_popover::prewarm(&handle);
                });
            }
            crate::services::webdav_auto_sync::start_worker(
                app_state.db.clone(),
                app.handle().clone(),
            );
            // 将同一个实例注入到全局状态，避免重复创建导致的不一致
            app.manage(app_state);

            // 从数据库加载日志配置并应用
            {
                let db = &app.state::<AppState>().db;
                if let Ok(log_config) = db.get_log_config() {
                    log::set_max_level(log_config.to_level_filter());
                    log::info!(
                        "已加载日志配置: enabled={}, level={}",
                        log_config.enabled,
                        log_config.level
                    );
                }
            }

            // 初始化 SkillService
            let skill_service = SkillService::new();
            app.manage(commands::skill::SkillServiceState(Arc::new(skill_service)));

            // 初始化 CopilotAuthManager
            {
                use crate::proxy::providers::copilot_auth::CopilotAuthManager;
                use commands::CopilotAuthState;
                use tokio::sync::RwLock;

                let app_config_dir = crate::config::get_app_config_dir();
                let copilot_auth_manager = CopilotAuthManager::new(app_config_dir);
                app.manage(CopilotAuthState(Arc::new(RwLock::new(copilot_auth_manager))));
                log::info!("✓ CopilotAuthManager initialized");
            }

            // 初始化 CodexOAuthManager (ChatGPT Plus/Pro 反代)
            {
                use crate::proxy::providers::codex_oauth_auth::CodexOAuthManager;
                use commands::CodexOAuthState;
                use tokio::sync::RwLock;

                let app_config_dir = crate::config::get_app_config_dir();
                let codex_oauth_manager = CodexOAuthManager::new(app_config_dir);
                app.manage(CodexOAuthState(Arc::new(RwLock::new(codex_oauth_manager))));
                log::info!("✓ CodexOAuthManager initialized");
            }

            // Initialize the saved outbound proxy before apex detection. The
            // latter can run while credential storage awaits Keychain access.
            {
                let db = &app.state::<AppState>().db;
                let proxy_url = db.get_global_proxy_url().ok().flatten();

                if let Err(e) = crate::proxy::http_client::init(proxy_url.as_deref()) {
                    log::error!(
                        "[GlobalProxy] [GP-005] Failed to initialize with saved config: {e}"
                    );

                    if proxy_url.is_some() {
                        log::warn!(
                            "[GlobalProxy] [GP-006] Clearing invalid proxy config from database"
                        );
                        if let Err(clear_err) = db.set_global_proxy_url(None) {
                            log::error!(
                                "[GlobalProxy] [GP-007] Failed to clear invalid config: {clear_err}"
                            );
                        }
                    }

                    if let Err(fallback_err) = crate::proxy::http_client::init(None) {
                        log::error!(
                            "[GlobalProxy] [GP-008] Failed to initialize direct connection: {fallback_err}"
                        );
                    }
                }
            }

            // 初始化 OfoxAuthManager
            {
                use crate::ofox_auth::OfoxAuthManager;
                use commands::ofox_auth::OfoxAuthState;
                use tokio::sync::RwLock;

                let app_config_dir = crate::config::get_app_config_dir();
                let ofox_auth_manager = OfoxAuthManager::new(app_config_dir);
                let state = OfoxAuthState(Arc::new(RwLock::new(ofox_auth_manager)));

                // Hand the manager an AppHandle so it can emit lifecycle
                // events (`ofox-auth-expired`, `ofox-auth-restored`) directly.
                let attach_handle = app.handle().clone();
                let attach_state = state.0.clone();
                tauri::async_runtime::spawn(async move {
                    let manager = attach_state.read().await;
                    manager.attach_app_handle(attach_handle).await;
                });

                // Periodic silent refresh: tick every 30 min and, if the
                // session is Active and the access token is near expiry,
                // refresh it. With OFox's default 1 h token TTL and a 60 s
                // refresh buffer, a 30 min cadence guarantees at least one
                // check inside every "expiring soon" window — so Claude /
                // Codex requests can't catch a stale bearer cached in the
                // ofox-* provider rows. Servers see ~2 silent refreshes/hour
                // per active session, well within OAuth norms.
                //
                // Note: this is belt-and-suspenders alongside the on-demand
                // lazy refresh inside `get_valid_access_token()`. Anything
                // touching the token from the UI (balance pill, bind tool,
                // user-info refetch) already triggers a refresh when it
                // matters; this loop just covers the "user opened cc-switch
                // and never clicked anything for an hour" scenario.
                let bg_state = state.0.clone();
                tauri::async_runtime::spawn(async move {
                    use crate::ofox_auth::OfoxAuthState as AuthState;
                    let mut ticker =
                        tokio::time::interval(std::time::Duration::from_secs(1800));
                    // Skip the immediate first tick — startup already refreshes
                    // user info on demand when the UI calls ofoxGetUserInfo.
                    ticker.tick().await;
                    loop {
                        ticker.tick().await;
                        let manager = bg_state.read().await;
                        let status = manager.get_auth_status().await;
                        if status.state != AuthState::Active {
                            continue;
                        }
                        // get_valid_access_token() internally refreshes when
                        // the cached token is within TOKEN_REFRESH_BUFFER_MS
                        // of expiry. We discard the returned token; we only
                        // care about the side effect.
                        if let Err(e) = manager.get_valid_access_token().await {
                            log::debug!(
                                "[OfoxAuth] periodic refresh ended with: {e}"
                            );
                        }
                    }
                });

                // 历史上这里挂一个 `ofox-auth-token-refreshed` listener，把
                // 新 access_token 同步进每个 `ofox-*` provider 的 settings_config
                // ——proxy 转发请求时从那份 settings_config 读 token 注入。
                // **bind 直写改造后**（commit 4），ofox 路径已经把真实 sk-of-
                // 明文直接写进工具的真实配置文件、不再经 proxy 转发；OAuth
                // access_token 也不再被当 LLM key 用。这个同步因此变得无意
                // 义——保留只会在 access_token 刷新时反复"写一份不会被读"
                // 的字段进 DB，徒增混淆。整段移除。

                app.manage(state);
                log::info!("✓ OfoxAuthManager initialized");
            }

            // 内置助手：运行由 host 管理。登录失效/恢复、切换地区时取消进行中的运行；
            // 上次进程没跑完（崩溃）的对话在启动时收尾。
            {
                let host = services::assistant::AssistantHost::new(Arc::new(
                    commands::AssistantEnvironment::new(app.handle().clone()),
                ));
                for event in ["ofox-auth-expired", "ofox-auth-restored", "ofox-apex-changed"] {
                    let host = host.clone();
                    app.listen(event, move |_| host.cancel_all());
                }
                #[cfg(windows)]
                {
                    let host = host.clone();
                    tauri::async_runtime::spawn(async move { host.start_document_preparation() });
                }
                let recovering = host.clone();
                tauri::async_runtime::spawn(async move { recovering.recover_all().await });
                app.manage(host);
            }

            // 每次启动按出口 IP 探测区域；结果变了就切换（会清旧域登录态，所以放在
            // OfoxAuthState 注册之后）。再安全迁移各工具现存的 OFox 网关地址。
            let apex_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                crate::ofox_apex::probe_apex_on_startup(&apex_handle).await;
                if let Some(state) = apex_handle.try_state::<crate::store::AppState>() {
                    if !commands::ofox_apex::reconcile_tool_endpoints(&state.db).await {
                        log::warn!("[OfoxApex] startup retained tool endpoint conflicts");
                    }
                    if crate::native_tools::repair_grok_backend(&state.db).await.is_err() {
                        log::warn!("Grok backend migration deferred until its next launch");
                    }
                    // The console may have checked the old endpoint before
                    // asynchronous startup reconciliation completed.
                    if let Err(error) = apex_handle.emit("ofox-prefs-updated", ()) {
                        log::warn!("[OfoxApex] emit configuration refresh failed: {error}");
                    }
                }
            });

            // 之前装在 fnm/nvm 某个 Node 版本里的 npm 工具补上启动脚本，进入锁定了
            // 别的 Node 版本的目录也能用（fizzy #1351）。
            #[cfg(unix)]
            tauri::async_runtime::spawn(commands::node_launcher::reconcile_all());

            // 异常退出恢复 + 代理状态自动恢复
            let app_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let state = app_handle.state::<AppState>();

                // Everything below reads or writes Codex / Claude files.
                crate::agent_env::ready().await;

                // 启动自愈：检测 Live 配置里是否有 takeover 占位符残留
                // （`PROXY_MANAGED` token / `127.0.0.1:port` baseURL）。
                //
                // **不再单看 `has_any_live_backup`**：bind 直写改造后 DB 里的
                // live_backups 是 ofox bind 的"正常状态"——unbind 才删。把它
                // 当成"异常退出标志"会在每次启动把刚 bind 好的真 sk-of- 当成
                // takeover 残留擦掉。
                //
                // `detect_takeover_in_live_configs` 实际读 ~/.claude/settings.json /
                // ~/.codex/auth.json / ~/.gemini/.env 看里头有没有占位符——这才
                // 是真正的"上次异常退出（用户被 takeover 走完一半 SIGKILL）"
                // 的判据。
                let live_taken_over = state.proxy_service.detect_takeover_in_live_configs();

                if live_taken_over {
                    log::warn!("检测到上次异常退出（存在接管占位符残留），正在恢复 Live 配置...");
                    if let Err(e) = state.proxy_service.recover_from_crash().await {
                        log::error!("恢复 Live 配置失败: {e}");
                    } else {
                        log::info!("Live 配置已恢复");
                    }
                }

                initialize_common_config_snippets(&state);

                // 旧版本把 Codex 的 Ofox key 写进 auth.json 并要求 OpenAI 认证；用
                // ChatGPT 登录的用户会把 ChatGPT 令牌发给 Ofox。迁成服务商自带 key。
                crate::services::ofox_bind::migrate_codex_on_startup(&state.db).await;

                // 注：曾经在这里调 `restore_proxy_state_on_startup`——读
                // `proxy_config.enabled` 然后无脑给所有标 true 的工具重跑
                // takeover。新 bind 流程是"直写真 sk-of- 到工具配置文件"，
                // 进程重启不会让磁盘失效，所以这层"事后修复"反而会把刚 bind
                // 好的真 sk-of- 覆盖回 PROXY_MANAGED 占位符。
                // 整段移除——启动后磁盘是什么就是什么。老 takeover 残留状态
                // 通过 unbind / 重置 DB 收尾。

                // Self-heal: a tool can have proxy_config.enabled=true while
                // its active provider is still the official seed
                // (`claude-official` / `codex-official`, settings_config
                // `{"env":{}}`). That combo crashes at request time with
                // "Claude Provider 缺少 base_url 配置". Two ways to land
                // here today: (a) user bound the tool *before* the
                // `ofox_bind_tool` flow existed; (b) some path swapped
                // current provider back to official. Either way, if OFox
                // auth is alive and we have a matching ofox-* seed, rebind
                // silently. Best-effort — if OFox isn't logged in we just
                // skip (the user will see the same 400 they were already
                // seeing, and can re-login).
                {
                    use commands::ofox_auth::OfoxAuthState;
                    use std::str::FromStr;
                    let ofox_state = app_handle.state::<OfoxAuthState>();
                    for app in ["claude", "codex"] {
                        let Ok(app_type) = crate::app_config::AppType::from_str(app) else {
                            continue;
                        };
                        // Only consider apps with takeover currently on.
                        let takeover_on = matches!(
                            state.db.get_proxy_config_for_app(app).await,
                            Ok(c) if c.enabled
                        );
                        if !takeover_on {
                            continue;
                        }
                        // And whose current provider is the offending official seed.
                        let current = crate::settings::get_effective_current_provider(
                            &state.db, &app_type,
                        )
                        .ok()
                        .flatten();
                        let needs_heal = matches!(
                            (app_type, current.as_deref()),
                            (crate::app_config::AppType::Claude, Some("claude-official"))
                                | (crate::app_config::AppType::Codex, Some("codex-official"))
                        );
                        if !needs_heal {
                            continue;
                        }
                        if !crate::services::ofox_bind::all_config_files_present(
                            crate::services::ofox_bind::Tool::from_app(&app_type),
                        ) {
                            log::info!("self-heal: skipped {app}; configuration is not confirmed present");
                            continue;
                        }
                        match commands::ofox_auth::bind_existing_tool_to_ofox_internal(
                            &state.db,
                            &ofox_state.0,
                            app,
                        )
                        .await
                        {
                            Ok(()) => log::info!(
                                "✓ self-heal: 已把 {app} 的 active provider 切到 ofox-{app}"
                            ),
                            Err(e) => log::warn!(
                                "self-heal: rebind {app} 失败 (will keep stale config): {e}"
                            ),
                        }
                    }
                }

                // Periodic backup check (on startup)
                if let Err(e) = state.db.periodic_backup_if_needed() {
                    log::warn!("Periodic backup failed on startup: {e}");
                }

                // Periodic maintenance timer: run once per day while the app is running
                let db_for_timer = state.db.clone();
                tauri::async_runtime::spawn(async move {
                    const PERIODIC_MAINTENANCE_INTERVAL_SECS: u64 = 24 * 60 * 60;
                    let mut interval = tokio::time::interval(std::time::Duration::from_secs(
                        PERIODIC_MAINTENANCE_INTERVAL_SECS,
                    ));
                    interval.tick().await; // skip immediate first tick (already checked above)
                    loop {
                        interval.tick().await;
                        if let Err(e) = db_for_timer.periodic_backup_if_needed() {
                            log::warn!("Periodic maintenance timer failed: {e}");
                        }
                        // Refresh Ofox pricing once a day. fail-open: stale prices
                        // beat zeros, never DELETE rows on network failure.
                        if let Err(e) = crate::services::pricing_sync::sync_pricing_if_needed(
                            &db_for_timer,
                        )
                        .await
                        {
                            log::warn!("Pricing sync periodic tick failed: {e}");
                        }
                    }
                });

                // Usage sync (Claude/Codex/Gemini/OpenCode session logs): once at
                // startup after the pricing sync, then every 10 minutes; each run
                // that happens emits `usage-synced`. See services/usage_sync.rs.
                crate::services::usage_sync::spawn_periodic(app_handle.clone(), state.db.clone());
            });

            // Linux: 禁用 WebKitGTK 硬件加速，防止 EGL 初始化失败导致白屏
            #[cfg(target_os = "linux")]
            {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.with_webview(|webview| {
                        use webkit2gtk::{WebViewExt, SettingsExt, HardwareAccelerationPolicy};
                        let wk_webview = webview.inner();
                        if let Some(settings) = WebViewExt::settings(&wk_webview) {
                            SettingsExt::set_hardware_acceleration_policy(&settings, HardwareAccelerationPolicy::Never);
                            log::info!("已禁用 WebKitGTK 硬件加速");
                        }
                    });
                }
            }

            // ─── OFox 后台循环：余额采样 + 低余额提醒 ──────────────────────
            //
            // 在 OFox auth 初始化后运行，与 token 静默刷新循环同节奏（30 min 桶）。
            // 设计要点见 services/low_balance.rs 的模块文档。
            //
            // 关闭主窗口（仅托盘）不影响这个循环，因为 close handler 走
            // window.hide() + api.prevent_close()，进程仍在运行。
            //
            // 工具健康检查循环已移除——延迟测试改为主面板"延迟测试"按钮按需触发，
            // 不再周期性探测（参考 ConsolePage::PingResultPill / runPingForTool）。
            {
                use commands::ofox_auth::OfoxAuthState;

                // ── 低余额循环（固定 30 分钟）──────────────────────────────
                let lb_app = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    // 与 token 静默刷新循环（同为 30 min 周期、同秒 spawn）错
                    // 峰 15 分钟：首 tick 在启动后 45 min，之后每 30 min 一次，
                    // 两个循环永不同秒触发。曾经的同秒 tick 会让两边并发进
                    // refresh_access_token，虽然现在有单飞锁兜底，错峰后连排
                    // 队都省了。首次评估从 30 min 推迟到 45 min，无感知差异
                    // （mount 时 UI 已经走 refresh_user_info）。
                    let mut ticker = tokio::time::interval_at(
                        tokio::time::Instant::now() + std::time::Duration::from_secs(2700),
                        std::time::Duration::from_secs(1800),
                    );
                    loop {
                        ticker.tick().await;
                        let ofox_state = lb_app.state::<OfoxAuthState>();
                        let db = lb_app.state::<AppState>().db.clone();
                        let now_ms = chrono::Utc::now().timestamp_millis();
                        let _ = crate::services::low_balance::run_tick(
                            &lb_app,
                            &ofox_state.0,
                            &db,
                            now_ms,
                        )
                        .await;
                    }
                });
            }

            // settings.json 读不出来（用 .bak 恢复了，或没有可用备份）时告诉前端；
            // 前端起得比这里晚时再用 get_settings_health 主动取一次。
            let health = crate::settings::settings_health();
            if health.state != crate::settings::SettingsHealthState::Ok {
                log::warn!("settings.json health at startup: {health:?}");
                if let Err(e) = app.emit(crate::settings::SETTINGS_HEALTH_EVENT, &health) {
                    log::warn!("emit {} failed: {e}", crate::settings::SETTINGS_HEALTH_EVENT);
                }
            }

            // 静默启动：根据设置决定是否显示主窗口
            let settings = crate::settings::get_settings();
            if let Some(window) = app.get_webview_window("main") {
                // 在窗口首次显示前同步装饰状态，避免前端加载后再切换导致标题栏闪烁
                // 仅 Linux 生效：解决 Wayland 下系统窗口按钮不可用的问题
                #[cfg(target_os = "linux")]
                let _ = window.set_decorations(!settings.use_app_window_controls);
                if settings.silent_startup {
                    // 静默启动模式：保持窗口隐藏
                    let _ = window.hide();
                    #[cfg(target_os = "windows")]
                    let _ = window.set_skip_taskbar(true);
                    #[cfg(target_os = "macos")]
                    tray::apply_tray_policy(app.handle(), false);
                    log::info!("静默启动模式：主窗口已隐藏");
                } else {
                    // 正常启动模式：显示窗口
                    let _ = window.show();
                    log::info!("正常启动模式：主窗口已显示");

                    // Linux: 解决首次启动 UI 无响应问题（Tauri #10746 + wry #637）。
                    // 启动时 webview 未获取焦点 + surface 尺寸协商失败，导致点击无效。
                    // 这里做 set_focus + 伪 resize，等价于无视觉版本的"最大化-还原"。
                    #[cfg(target_os = "linux")]
                    {
                        linux_fix::nudge_main_window(window.clone());
                    }
                }
            }


            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::model_selection_snapshot,
            commands::model_selection_save,
            commands::model_effort_save,
            commands::model_profiles_list,
            commands::model_profiles_save,
            commands::model_profiles_delete,
            commands::model_profiles_preview,
            commands::model_profiles_apply,
            commands::model_profiles_undo,
            commands::export_session_markdown,
            commands::resume_session,
            commands::trash_sessions,
            commands::list_session_trash,
            commands::restore_session_trash,
            commands::purge_session_trash,
            commands::get_providers,
            commands::get_current_provider,
            commands::add_provider,
            commands::update_provider,
            commands::delete_provider,
            commands::remove_provider_from_live_config,
            commands::switch_provider,
            commands::import_default_config,
            commands::get_claude_config_status,
            commands::get_config_status,
            commands::get_claude_code_config_path,
            commands::get_config_dir,
            commands::get_agent_dirs,
            commands::open_config_folder,
            commands::pick_directory,
            commands::open_external,
            // Tool installer (macOS only, delegates to scripts/installer/init.sh)
            commands::install_tool,
            commands::update_tool,
            commands::is_tool_app_running,
            // Uninstall a tool: unbind, revoke its key, remove the program
            commands::uninstall_tool_preview,
            commands::uninstall_tool,
            // 主页"打开"按钮：在系统终端里拉起工具 CLI，独立生命周期
            commands::launch_tool_cli,
            commands::launch_tool,
            commands::get_init_error,
            commands::get_migration_result,
            commands::get_skills_migration_result,
            commands::get_app_config_path,
            commands::open_app_config_folder,
            commands::get_claude_common_config_snippet,
            commands::set_claude_common_config_snippet,
            commands::get_common_config_snippet,
            commands::set_common_config_snippet,
            commands::extract_common_config_snippet,
            commands::read_live_provider_settings,
            commands::get_settings,
            commands::get_settings_health,
            commands::reset_unreadable_settings,
            commands::save_settings,
            commands::save_bound_tools,
            commands::get_rectifier_config,
            commands::set_rectifier_config,
            commands::get_optimizer_config,
            commands::set_optimizer_config,
            commands::get_copilot_optimizer_config,
            commands::set_copilot_optimizer_config,
            commands::get_log_config,
            commands::set_log_config,
            commands::restart_app,
            commands::check_for_updates,
            commands::download_desktop_update,
            commands::is_portable_mode,
            commands::copy_text_to_clipboard,
            commands::get_claude_plugin_status,
            commands::read_claude_plugin_config,
            commands::apply_claude_plugin_config,
            commands::is_claude_plugin_applied,
            commands::apply_claude_onboarding_skip,
            commands::clear_claude_onboarding_skip,
            // Claude MCP management
            commands::get_claude_mcp_status,
            commands::read_claude_mcp_config,
            commands::upsert_claude_mcp_server,
            commands::delete_claude_mcp_server,
            commands::validate_mcp_command,
            // usage query
            commands::queryProviderUsage,
            commands::testUsageScript,
            // subscription quota
            commands::get_subscription_quota,
            commands::get_codex_oauth_quota,
            commands::get_coding_plan_quota,
            commands::get_balance,
            // New MCP via config.json (SSOT)
            commands::get_mcp_config,
            commands::upsert_mcp_server_in_config,
            commands::delete_mcp_server_in_config,
            commands::set_mcp_enabled,
            // Unified MCP management
            commands::get_mcp_servers,
            commands::upsert_mcp_server,
            commands::delete_mcp_server,
            commands::toggle_mcp_app,
            commands::import_mcp_from_apps,
            // Prompt management
            commands::get_prompts,
            commands::get_library_instructions,
            commands::get_library_summary,
            commands::scan_library_inventory,
            commands::get_library_inventory_source,
            commands::reveal_library_inventory_source,
            commands::compare_library_mcp,
            commands::match_library_mcp_recipes,
            commands::match_library_builtin_recipes,
            commands::discard_library_inventory,
            commands::import_library_inventory,
            commands::remove_library_found_skill,
            commands::preview_library_skill_adoption,
            commands::preview_library_batch,
            commands::run_library_batch,
            commands::cancel_library_batch,
            commands::reconcile_library_batch,
            commands::list_library_batches,
            commands::pick_library_pack,
            commands::export_library_pack,
            commands::export_library_selection,
            commands::preview_library_pack,
            commands::restore_library_pack,
            commands::import_library_instruction,
            commands::delete_library_instruction,
            commands::get_library_skills,
            commands::library_assistant_skill_modes,
            commands::library_set_assistant_skill_mode,
            commands::preview_library_skill_distribution,
            commands::preview_library_skill_replacement,
            commands::keep_library_skill_native,
            commands::delete_library_skill,
            commands::preview_library_skills,
            commands::get_library_skill_detail,
            commands::prepare_library_mcp_check,
            commands::run_library_mcp_check,
            commands::cancel_library_mcp_check,
            commands::check_library_skill_update,
            commands::compare_library_skill_update,
            commands::confirm_library_skill_update,
            commands::discard_library_skill_update,
            commands::import_library_skill_directory,
            commands::get_library_mcp,
            commands::save_library_mcp,
            commands::duplicate_library_mcp,
            commands::preview_library_mcp_adoption,
            commands::preview_library_mcp,
            commands::delete_library_mcp,
            commands::import_library_mcp,
            commands::save_library_instruction,
            commands::preview_library_instructions,
            commands::apply_library_operation,
            commands::recover_library_operation,
            commands::cancel_library_operation,
            commands::upsert_prompt,
            commands::delete_prompt,
            commands::enable_prompt,
            commands::import_prompt_from_file,
            commands::get_current_prompt_file_content,
            // model list fetch (OpenAI-compatible /v1/models)
            commands::fetch_models_for_config,
            commands::fetch_ofox_models,
            // ours: endpoint speed test + custom endpoint management
            commands::test_api_endpoints,
            commands::get_custom_endpoints,
            commands::add_custom_endpoint,
            commands::remove_custom_endpoint,
            commands::update_endpoint_last_used,
            // app_config_dir override via Store
            commands::get_app_config_dir_override,
            commands::set_app_config_dir_override,
            // provider sort order management
            commands::update_providers_sort_order,
            // theirs: config import/export and dialogs
            commands::export_config_to_file,
            commands::import_config_from_file,
            commands::webdav_test_connection,
            commands::webdav_sync_upload,
            commands::webdav_sync_download,
            commands::webdav_sync_save_settings,
            commands::webdav_sync_fetch_remote_info,
            commands::save_file_dialog,
            commands::open_file_dialog,
            commands::open_zip_file_dialog,
            commands::create_db_backup,
            commands::list_db_backups,
            commands::restore_db_backup,
            commands::rename_db_backup,
            commands::delete_db_backup,
            commands::sync_current_providers_live,
            // Deep link import
            commands::parse_deeplink,
            commands::merge_deeplink_config,
            commands::import_from_deeplink,
            commands::import_from_deeplink_unified,
            update_tray_menu,
            // Environment variable management
            commands::check_env_conflicts,
            commands::delete_env_vars,
            commands::restore_env_backup,
            // Skill management (v3.10.0+ unified)
            commands::get_installed_skills,
            commands::get_skill_backups,
            commands::delete_skill_backup,
            commands::install_skill_unified,
            commands::collect_library_skill,
            commands::collect_library_skill_zip,
            commands::discover_skill_repository,
            commands::uninstall_skill_unified,
            commands::restore_skill_backup,
            commands::toggle_skill_app,
            commands::scan_unmanaged_skills,
            commands::import_skills_from_apps,
            commands::discover_available_skills,
            commands::check_skill_updates,
            commands::update_skill,
            commands::migrate_skill_storage,
            commands::search_skills_sh,
            // Skill management (legacy API compatibility)
            commands::get_skills,
            commands::get_skills_for_app,
            commands::install_skill,
            commands::install_skill_for_app,
            commands::uninstall_skill,
            commands::uninstall_skill_for_app,
            commands::get_skill_repos,
            commands::add_skill_repo,
            commands::remove_skill_repo,
            commands::install_skills_from_zip,
            // Auto launch
            commands::set_auto_launch,
            commands::get_auto_launch_status,
            // Proxy server management
            commands::start_proxy_server,
            commands::stop_proxy_with_restore,
            commands::get_proxy_takeover_status,
            commands::set_proxy_takeover_for_app,
            commands::get_proxy_status,
            commands::get_proxy_config,
            commands::update_proxy_config,
            // Global & Per-App Config
            commands::get_global_proxy_config,
            commands::update_global_proxy_config,
            commands::get_proxy_config_for_app,
            commands::update_proxy_config_for_app,
            commands::get_default_cost_multiplier,
            commands::set_default_cost_multiplier,
            commands::get_pricing_model_source,
            commands::set_pricing_model_source,
            commands::is_proxy_running,
            commands::is_live_takeover_active,
            commands::switch_proxy_provider,
            // Proxy failover commands
            commands::get_provider_health,
            commands::reset_circuit_breaker,
            commands::get_circuit_breaker_config,
            commands::update_circuit_breaker_config,
            commands::get_circuit_breaker_stats,
            // Failover queue management
            commands::get_failover_queue,
            commands::get_available_providers_for_failover,
            commands::add_to_failover_queue,
            commands::remove_from_failover_queue,
            commands::get_auto_failover_enabled,
            commands::set_auto_failover_enabled,
            // Usage statistics
            commands::get_usage_overview,
            commands::get_session_usage_analytics,
            commands::get_session_analytics_page,
            commands::get_usage_summary,
            commands::get_usage_trends,
            commands::get_provider_stats,
            commands::get_model_stats,
            commands::get_request_logs,
            commands::get_request_detail,
            commands::get_usage_capabilities,
            commands::export_request_logs_csv,
            commands::get_model_pricing,
            commands::update_model_pricing,
            commands::delete_model_pricing,
            commands::check_provider_limits,
            // Session usage sync
            commands::sync_session_usage,
            commands::refresh_local_usage,
            commands::get_usage_rebuild_progress,
            commands::cancel_usage_rebuild,
            commands::get_usage_data_sources,
            // Stream health check
            commands::stream_check_provider,
            commands::stream_check_all_providers,
            commands::get_stream_check_config,
            commands::save_stream_check_config,
            // Session manager
            commands::list_sessions,
            commands::refresh_session_index,
            commands::get_session_messages,
            commands::get_subagent_transcript,
            commands::get_session_transcript,
            commands::prepare_session_search,
            commands::run_session_search,
            commands::cancel_session_search,
            commands::delete_session,
            commands::delete_sessions,
            commands::launch_session_terminal,
            commands::get_tool_versions,
            commands::discover_tool_picker,
            commands::get_install_catalog_inventory,
            commands::get_catalog_copy_state,
            commands::prepare_catalog_operation,
            commands::run_catalog_operation,
            commands::cancel_catalog_operation,
            // Provider terminal
            commands::open_provider_terminal,
            // Universal Provider management
            commands::get_universal_providers,
            commands::get_universal_provider,
            commands::upsert_universal_provider,
            commands::delete_universal_provider,
            commands::sync_universal_provider,
            // OpenCode specific
            commands::import_opencode_providers_from_live,
            commands::get_opencode_live_provider_ids,
            // OpenClaw specific
            commands::import_openclaw_providers_from_live,
            commands::get_openclaw_live_provider_ids,
            commands::get_openclaw_live_provider,
            commands::scan_openclaw_config_health,
            commands::get_openclaw_default_model,
            commands::set_openclaw_default_model,
            commands::get_openclaw_model_catalog,
            commands::set_openclaw_model_catalog,
            commands::get_openclaw_agents_defaults,
            commands::set_openclaw_agents_defaults,
            commands::get_openclaw_env,
            commands::set_openclaw_env,
            commands::get_openclaw_tools,
            commands::set_openclaw_tools,
            // Hermes specific
            commands::import_hermes_providers_from_live,
            commands::get_hermes_live_provider_ids,
            commands::get_hermes_live_provider,
            commands::get_hermes_model_config,
            commands::open_hermes_web_ui,
            commands::launch_hermes_dashboard,
            commands::get_hermes_memory,
            commands::set_hermes_memory,
            commands::get_hermes_memory_limits,
            commands::set_hermes_memory_enabled,
            // Global upstream proxy
            commands::get_global_proxy_url,
            commands::set_global_proxy_url,
            commands::test_proxy_url,
            commands::get_upstream_proxy_status,
            commands::scan_local_proxies,
            // Window theme control
            commands::set_window_theme,
            // Generic managed auth commands
            commands::auth_start_login,
            commands::auth_poll_for_account,
            commands::auth_list_accounts,
            commands::auth_get_status,
            commands::auth_remove_account,
            commands::auth_set_default_account,
            commands::auth_logout,
            // Copilot OAuth commands (multi-account support)
            commands::copilot_start_device_flow,
            commands::copilot_poll_for_auth,
            commands::copilot_poll_for_account,
            commands::copilot_list_accounts,
            commands::copilot_remove_account,
            commands::copilot_set_default_account,
            commands::copilot_get_auth_status,
            commands::copilot_logout,
            commands::copilot_is_authenticated,
            commands::copilot_get_token,
            commands::copilot_get_token_for_account,
            commands::copilot_get_models,
            commands::copilot_get_models_for_account,
            commands::copilot_get_usage,
            commands::copilot_get_usage_for_account,
            // OMO commands
            commands::read_omo_local_file,
            commands::get_current_omo_provider_id,
            commands::disable_current_omo,
            commands::read_omo_slim_local_file,
            commands::get_current_omo_slim_provider_id,
            commands::disable_current_omo_slim,
            // Workspace files (OpenClaw)
            commands::read_workspace_file,
            commands::write_workspace_file,
            // Daily memory files (OpenClaw workspace)
            commands::list_daily_memory_files,
            commands::read_daily_memory_file,
            commands::write_daily_memory_file,
            commands::delete_daily_memory_file,
            commands::search_daily_memory_files,
            commands::open_workspace_directory,
            // lightweight mode (for testing or low-resource environments)
            commands::enter_lightweight_mode,
            commands::exit_lightweight_mode,
            commands::is_lightweight_mode,
            // Ofox OAuth
            commands::ofox_auth::ofox_start_login,
            commands::ofox_auth::ofox_poll_for_token,
            commands::ofox_auth::ofox_get_user_info,
            commands::ofox_auth::ofox_refresh_user_info,
            commands::ofox_auth::ofox_get_balance_trend,
            commands::ofox_auth::ofox_get_spending,
            commands::ofox_auth::ofox_get_auth_status,
            commands::ofox_auth::ofox_retry_keychain,
            commands::ofox_auth::ofox_is_authenticated,
            commands::ofox_auth::ofox_logout,
            commands::ofox_auth::ofox_reconcile_tool_keys,
            commands::ofox_auth::ofox_request_reauth,
            commands::ofox_auth::ofox_bind_tool,
            commands::ofox_auth::ofox_restore_tool_binding,
            commands::ofox_auth::ofox_unbind_tool,
            commands::ofox_auth::ofox_unbind_preview,
            // Ofox apex (region) switching
            commands::ofox_apex::ofox_get_apex,
            commands::ofox_apex::ofox_get_apex_state,
            commands::ofox_apex::ofox_set_apex,
            commands::ofox_apex::ofox_set_apex_auto,
            commands::ofox_api_keys::ofox_list_api_keys,
            commands::ofox_api_keys::ofox_create_api_key_for_tool,
            commands::ofox_api_keys::ofox_refresh_api_key_for_tool,
            commands::ofox_api_keys::ofox_revoke_api_key_for_tool,
            commands::manage_tool::get_tool_config_file_path,
            commands::manage_tool::get_tool_binding_status,
            commands::get_tool_install_capabilities,
            commands::node_requirement::check_tool_node_requirement,
            commands::manage_tool::get_active_ofox_model,
            commands::manage_tool::get_active_ofox_models,
            commands::manage_tool::get_chatgpt_active_model,
            commands::manage_tool::set_active_ofox_models,
            commands::manage_tool::get_opencode_protocol_hints,
            commands::manage_tool::set_active_ofox_model,
            commands::manage_tool::get_workbuddy_managed_models,
            commands::manage_tool::set_workbuddy_managed_models,
            commands::manage_tool::get_workbuddy_endpoint_status,
            commands::manage_tool::ofox_ping_model,
            commands::manage_tool::check_ofox_model_compatibility,
            commands::show_main_window,
            tray_popover::fit_tray_popover,
            commands::assistant_backup,
            commands::assistant_restore,
            commands::assistant_bootstrap,
            commands::assistant_list_skills,
            commands::assistant_list_sessions,
            commands::assistant_list_video_projects,
            commands::assistant_create_session,
            commands::assistant_create_local_diagnostic,
            commands::assistant_get_session,
            commands::assistant_update_session,
            commands::assistant_usage_summary,
            commands::assistant_video_revision,
            commands::assistant_video_budget,
            commands::assistant_video_frame_quote,
            commands::assistant_video_platforms,
            commands::assistant_video_quality,
            commands::assistant_video_retake,
            commands::assistant_get_preferences,
            commands::assistant_set_preferences,
            commands::assistant_set_search_provider,
            commands::assistant_delete_session,
            commands::assistant_empty_trash,
            commands::assistant_export_markdown,
            commands::assistant_save_media,
            commands::assistant_video_cut,
            commands::assistant_quote_media,
            commands::assistant_regenerate_media,
            commands::assistant_cancel_video,
            commands::assistant_resume_video,
            commands::assistant_send,
            commands::assistant_stop,
            commands::assistant_steer,
            commands::assistant_respond_approval,
            commands::assistant_set_permission,
            commands::assistant_local_changes,
            commands::assistant_restore_local_changes,
            commands::assistant_switch_version,
            commands::assistant_file_preview,
            commands::assistant_file_preview_html,
            commands::assistant_file_preview_page,
            commands::assistant_fork,
            commands::assistant_compact,
            commands::assistant_pick_attachments,
            commands::assistant_pick_audio,
            commands::assistant_transcribe_audio,
            commands::assistant_synthesize_audio,
            commands::assistant_import_audio,
            commands::assistant_discard_audio,
            commands::assistant_import_drop,
            commands::assistant_import_pasted,
        ]);

    let app = builder
        .build(app_context())
        .expect("error while running tauri application");

    app.run(|app_handle, event| {
        // macOS 的「退出」可能不经 ExitRequested 直接到 Exit：在这个同步回调里
        // 收尾助手的运行（取消、等保存、结束子进程），之后事件循环就没了。
        if let Some(host) = app_handle.try_state::<Arc<services::assistant::AssistantHost>>() {
            if host.handle_terminal_exit(&event) {
                return;
            }
        }

        // 处理退出请求（所有平台）
        if let RunEvent::ExitRequested { api, code, .. } = &event {
            // code 为 None 表示运行时自动触发（如隐藏窗口的 WebView 被回收导致无存活窗口），
            // 此时应仅阻止退出、保持托盘后台运行；
            // code 为 Some(_) 表示用户主动调用 app.exit() 退出（如托盘菜单"退出"），
            // 此时执行清理后退出。
            if code.is_none() {
                log::info!("运行时触发退出请求（无存活窗口），阻止退出以保持托盘后台运行");
                api.prevent_exit();
                return;
            }

            log::info!("收到用户主动退出请求 (code={code:?})，开始清理...");
            api.prevent_exit();
            if let Some(host) = app_handle.try_state::<Arc<services::assistant::AssistantHost>>() {
                host.begin_shutdown();
            }

            let app_handle = app_handle.clone();
            tauri::async_runtime::spawn(async move {
                cleanup_before_exit(&app_handle).await;
                log::info!("清理完成，退出应用");

                // 短暂等待确保所有 I/O 操作（如数据库写入）刷新到磁盘
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;

                // 使用 std::process::exit 避免再次触发 ExitRequested
                std::process::exit(0);
            });
            return;
        }

        #[cfg(target_os = "macos")]
        {
            match event {
                // macOS 在 Dock 图标被点击并重新激活应用时会触发 Reopen 事件，这里手动恢复主窗口
                RunEvent::Reopen { .. } => {
                    if let Some(window) = app_handle.get_webview_window("main") {
                        #[cfg(target_os = "windows")]
                        {
                            let _ = window.set_skip_taskbar(false);
                        }
                        let _ = window.unminimize();
                        let _ = window.show();
                        let _ = window.set_focus();
                        tray::apply_tray_policy(app_handle, true);
                    } else if crate::lightweight::is_lightweight_mode() {
                        if let Err(e) = crate::lightweight::exit_lightweight_mode(app_handle) {
                            log::error!("退出轻量模式重建窗口失败: {e}");
                        }
                    }
                }
                // 处理通过自定义 URL 协议触发的打开事件（例如 ccswitch://... 或 ofoxswitch://...）
                RunEvent::Opened { urls } => {
                    if let Some(url) = urls.first() {
                        let url_str = url.to_string();
                        log::info!("RunEvent::Opened received a URL");

                        if url_str.starts_with("ccswitch://")
                            || url_str.starts_with("ofoxswitch://")
                        {
                            if crate::lightweight::is_lightweight_mode() {
                                if let Err(e) =
                                    crate::lightweight::exit_lightweight_mode(app_handle)
                                {
                                    log::error!("退出轻量模式重建窗口失败: {e}");
                                }
                            }

                            // 复用 handle_deeplink_url 统一处理（含 Ofox OAuth 回调）
                            handle_deeplink_url(app_handle, &url_str, true, "RunEvent::Opened");
                        }
                    }
                }
                _ => {}
            }
        }

        #[cfg(not(target_os = "macos"))]
        {
            let _ = (app_handle, event);
        }
    });
}

// ============================================================
// 应用退出清理
// ============================================================

/// 应用退出前的清理工作
///
/// 在应用退出前检查代理服务器状态，如果正在运行则停止代理并恢复 Live 配置。
/// 确保 Claude Code/Codex/Gemini 的配置不会处于损坏状态。
/// 使用 stop_with_restore_keep_state 保留 settings 表中的代理状态，下次启动时自动恢复。
pub async fn cleanup_before_exit(app_handle: &tauri::AppHandle) {
    if let Some(host) = app_handle.try_state::<Arc<services::assistant::AssistantHost>>() {
        host.shutdown().await;
    }
    if let Some(state) = app_handle.try_state::<store::AppState>() {
        let proxy_service = &state.proxy_service;

        // 退出时也需要兜底：代理可能已崩溃/未运行，但 Live 接管残留仍在（占位符/备份）。
        let has_backups = match state.db.has_any_live_backup().await {
            Ok(v) => v,
            Err(e) => {
                log::error!("退出时检查 Live 备份失败: {e}");
                false
            }
        };
        let live_taken_over = proxy_service.detect_takeover_in_live_configs();
        let needs_restore = has_backups || live_taken_over;

        if needs_restore {
            log::info!("检测到接管残留，开始恢复 Live 配置（保留代理状态）...");
            // 使用 keep_state 版本，保留 settings 表中的代理状态
            if let Err(e) = proxy_service.stop_with_restore_keep_state().await {
                log::error!("退出时恢复 Live 配置失败: {e}");
            } else {
                log::info!("已恢复 Live 配置（代理状态已保留，下次启动将自动恢复）");
            }
            return;
        }

        // 非接管模式：代理在运行则仅停止代理
        if proxy_service.is_running().await {
            log::info!("检测到代理服务器正在运行，开始停止...");
            if let Err(e) = proxy_service.stop().await {
                log::error!("退出时停止代理失败: {e}");
            }
            log::info!("代理服务器清理完成");
        }
    }
}

// 注：旧 `restore_proxy_state_on_startup` 已在 bind 直写改造后整段移除。
// 当时是为 takeover 时代设计的——bind 时把工具配置改成 `127.0.0.1:15721`
// 占位符，进程退出再起就得重新启 proxy server 并重新走 takeover 才能让占位
// 符变得"会用"。新 bind 改成"直接把真 sk-of- 写工具配置"后，工具配置文件本
// 身就是稳态、不依赖任何进程在跑，无需事后修复。
//
// 反过来，如果留着这段自愈，它会无脑把老 takeover 残留的
// `proxy_config.enabled=true` 当真，启动时把刚 bind 好的真 sk-of- 重新盖回
// `PROXY_MANAGED`。

fn initialize_common_config_snippets(state: &store::AppState) {
    // Auto-extract common config snippets from clean live files when snippet is missing.
    // This must run before proxy takeover is restored on startup, otherwise we'd read
    // proxy-placeholder configs instead of the user's actual live settings.
    for app_type in crate::app_config::AppType::all() {
        if !state
            .db
            .should_auto_extract_config_snippet(app_type.as_str())
            .unwrap_or(false)
        {
            continue;
        }

        let settings =
            match crate::services::provider::ProviderService::read_live_settings(app_type) {
                Ok(s) => s,
                Err(_) => continue,
            };

        match crate::services::provider::ProviderService::extract_common_config_snippet_from_settings(
            app_type,
            &settings,
        ) {
            Ok(snippet) if !snippet.is_empty() && snippet != "{}" => {
                match state.db.set_config_snippet(app_type.as_str(), Some(snippet)) {
                    Ok(()) => {
                        let _ = state.db.set_config_snippet_cleared(app_type.as_str(), false);
                        log::info!(
                            "✓ Auto-extracted common config snippet for {}",
                            app_type.as_str()
                        );
                    }
                    Err(e) => log::warn!(
                        "✗ Failed to save config snippet for {}: {e}",
                        app_type.as_str()
                    ),
                }
            }
            Ok(_) => log::debug!(
                "○ Live config for {} has no extractable common fields",
                app_type.as_str()
            ),
            Err(e) => log::warn!(
                "✗ Failed to extract config snippet for {}: {e}",
                app_type.as_str()
            ),
        }
    }

    let should_run_legacy_migration = state
        .db
        .is_legacy_common_config_migrated()
        .map(|done| !done)
        .unwrap_or(true);

    if should_run_legacy_migration {
        for app_type in [
            crate::app_config::AppType::Claude,
            crate::app_config::AppType::Codex,
            crate::app_config::AppType::Gemini,
        ] {
            if let Err(e) = crate::services::provider::ProviderService::migrate_legacy_common_config_usage_if_needed(
                state,
                app_type,
            ) {
                log::warn!(
                    "✗ Failed to migrate legacy common-config usage for {}: {e}",
                    app_type.as_str()
                );
            }
        }

        if let Err(e) = state.db.set_legacy_common_config_migrated(true) {
            log::warn!("✗ Failed to persist legacy common-config migration flag: {e}");
        }
    }
}

// ============================================================
// 迁移错误对话框辅助函数
// ============================================================

/// 检测是否为中文环境
fn is_chinese_locale() -> bool {
    std::env::var("LANG")
        .or_else(|_| std::env::var("LC_ALL"))
        .or_else(|_| std::env::var("LC_MESSAGES"))
        .map(|lang| lang.starts_with("zh"))
        .unwrap_or(false)
}

/// 显示迁移错误对话框
/// 返回 true 表示用户选择重试，false 表示用户选择退出
fn show_migration_error_dialog(app: &tauri::AppHandle, error: &str) -> bool {
    let title = if is_chinese_locale() {
        "配置迁移失败"
    } else {
        "Migration Failed"
    };

    let message = if is_chinese_locale() {
        format!(
            "从旧版本迁移配置时发生错误：\n\n{error}\n\n\
            您的数据尚未丢失，旧配置文件仍然保留。\n\
            建议回退到旧版本 Ofox Switch 以保护数据。\n\n\
            点击「重试」重新尝试迁移\n\
            点击「退出」关闭程序（可回退版本后重新打开）"
        )
    } else {
        format!(
            "An error occurred while migrating configuration:\n\n{error}\n\n\
            Your data is NOT lost - the old config file is still preserved.\n\
            Consider rolling back to an older Ofox Switch version.\n\n\
            Click 'Retry' to attempt migration again\n\
            Click 'Exit' to close the program"
        )
    };

    let retry_text = if is_chinese_locale() {
        "重试"
    } else {
        "Retry"
    };
    let exit_text = if is_chinese_locale() {
        "退出"
    } else {
        "Exit"
    };

    // 使用 blocking_show 同步等待用户响应
    // OkCancelCustom: 第一个按钮（重试）返回 true，第二个按钮（退出）返回 false
    app.dialog()
        .message(&message)
        .title(title)
        .kind(MessageDialogKind::Error)
        .buttons(MessageDialogButtons::OkCancelCustom(
            retry_text.to_string(),
            exit_text.to_string(),
        ))
        .blocking_show()
}

/// 显示数据库初始化/Schema 迁移失败对话框
/// 返回 true 表示用户选择重试，false 表示用户选择退出
fn show_database_init_error_dialog(
    app: &tauri::AppHandle,
    db_path: &std::path::Path,
    error: &str,
) -> bool {
    let title = if is_chinese_locale() {
        "数据库初始化失败"
    } else {
        "Database Initialization Failed"
    };

    let message = if is_chinese_locale() {
        format!(
            "初始化数据库或迁移数据库结构时发生错误：\n\n{error}\n\n\
            数据库文件路径：\n{db}\n\n\
            您的数据尚未丢失，应用不会自动删除数据库文件。\n\
            常见原因包括：数据库版本过新、文件损坏、权限不足、磁盘空间不足等。\n\n\
            建议：\n\
            1) 先备份整个配置目录（包含 ofox-desktop.db）\n\
            2) 如果提示“数据库版本过新”，请升级到更新版本\n\
            3) 如果刚升级出现异常，可回退旧版本导出/备份后再升级\n\n\
            点击「重试」重新尝试初始化\n\
            点击「退出」关闭程序",
            db = db_path.display()
        )
    } else {
        format!(
            "An error occurred while initializing or migrating the database:\n\n{error}\n\n\
            Database file path:\n{db}\n\n\
            Your data is NOT lost - the app will not delete the database automatically.\n\
            Common causes include: newer database version, corrupted file, permission issues, or low disk space.\n\n\
            Suggestions:\n\
            1) Back up the entire config directory (including ofox-desktop.db)\n\
            2) If you see “database version is newer”, please upgrade Ofox Desktop\n\
            3) If this happened right after upgrading, consider rolling back to export/backup then upgrade again\n\n\
            Click 'Retry' to attempt initialization again\n\
            Click 'Exit' to close the program",
            db = db_path.display()
        )
    };

    let retry_text = if is_chinese_locale() {
        "重试"
    } else {
        "Retry"
    };
    let exit_text = if is_chinese_locale() {
        "退出"
    } else {
        "Exit"
    };

    app.dialog()
        .message(&message)
        .title(title)
        .kind(MessageDialogKind::Error)
        .buttons(MessageDialogButtons::OkCancelCustom(
            retry_text.to_string(),
            exit_text.to_string(),
        ))
        .blocking_show()
}

/// Shared context construction keeps macOS embedded Info.plist emitted once,
/// including when the debug-only preview evaluation window is built.
pub(crate) fn app_context() -> tauri::Context<tauri::Wry> {
    tauri::generate_context!()
}
