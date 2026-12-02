//! "打开" 按钮的后端：在系统终端里拉起工具的 CLI（`codex` / `claude` /
//! `gemini` / `opencode`），进程归属新开的 Terminal.app（或用户首选终端）
//! 窗口，独立于 Ofox 主进程——即使用户 quit 掉 Ofox，那个终端窗口和 CLI
//! 仍在运行，直到用户主动关闭。
//!
//! 实现走 [`crate::commands::misc::launch_terminal_running_with_env`]。这里的关键
//! 是"用户环境续接"：GUI 起的 Ofox 继承的是精简 PATH（`/usr/bin`、
//! `/bin`…），nvm / asdf / homebrew 装的 `codex` 通常不在里面。
//!
//! 直觉方案是"在 bash 脚本里 source ~/.zshrc"——但会引入 shell 语法冲突：
//! 用户的 zshrc 里常常有 zsh-only 语法（`~/.bun/_bun` 的 `(N)` glob
//! qualifier、`${(%):-%x}` prompt 展开等），被 bash 解析就炸。所以这里
//! 反过来：`launch_terminal_running` 的外壳是 bash（临时脚本用 `#!/bin/bash`
//! 和 `read -n`），但**真正跑 CLI 交给用户的 login shell**
//! （macOS 一般是 zsh，通过 `$SHELL` 检出），让它自己读自己的 rc、拿到
//! 用户平时手敲 `codex` 时那一整套 PATH / alias / completion 环境。

use tauri::{AppHandle, Manager};

use crate::app_config::AppType;
use crate::commands::misc::launch_terminal_running_with_env;

#[derive(Default)]
struct CliSystemProxy {
    http: Option<String>,
    https: Option<String>,
    no_proxy: Option<String>,
}

fn normalized_proxy_url(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() || value.chars().any(char::is_control) {
        return None;
    }
    let url = if value.contains("://") {
        value.to_string()
    } else {
        format!("http://{value}")
    };
    let parsed = url::Url::parse(&url).ok()?;
    if !["http", "https", "socks5", "socks5h"].contains(&parsed.scheme())
        || parsed.host_str().is_none()
        || parsed.fragment().is_some()
    {
        return None;
    }
    Some(url)
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn parse_macos_system_proxy(output: &str) -> CliSystemProxy {
    let mut values = std::collections::HashMap::new();
    let mut exceptions = Vec::new();
    let mut in_exceptions = false;
    for line in output.lines().map(str::trim) {
        if line.starts_with("ExceptionsList : <array> {") {
            in_exceptions = true;
            continue;
        }
        if in_exceptions {
            if line == "}" {
                in_exceptions = false;
            } else if let Some((index, value)) = line.split_once(" : ") {
                if index.parse::<usize>().is_ok() {
                    exceptions.push(value.to_string());
                }
            }
            continue;
        }
        if let Some((key, value)) = line.split_once(" : ") {
            values.insert(key, value);
        }
    }
    let endpoint = |kind: &str| {
        let enabled_key = format!("{kind}Enable");
        if values.get(enabled_key.as_str()) != Some(&"1") {
            return None;
        }
        let host_key = format!("{kind}Proxy");
        let port_key = format!("{kind}Port");
        let host = values.get(host_key.as_str())?;
        let port = values.get(port_key.as_str())?;
        normalized_proxy_url(&format!("{host}:{port}"))
    };
    CliSystemProxy {
        http: endpoint("HTTP"),
        https: endpoint("HTTPS"),
        no_proxy: (!exceptions.is_empty()).then(|| exceptions.join(",")),
    }
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn parse_windows_system_proxy(server: &str, bypass: Option<&str>) -> CliSystemProxy {
    let mut http = None;
    let mut https = None;
    if server.contains('=') {
        for entry in server.split(';') {
            if let Some((kind, address)) = entry.split_once('=') {
                match kind.trim().to_ascii_lowercase().as_str() {
                    "http" => http = normalized_proxy_url(address),
                    "https" => https = normalized_proxy_url(address),
                    _ => {}
                }
            }
        }
    } else {
        http = normalized_proxy_url(server);
        https = http.clone();
    }
    CliSystemProxy {
        http,
        https,
        no_proxy: bypass
            .map(|value| {
                value
                    .split(';')
                    .map(str::trim)
                    .filter(|part| !part.is_empty() && *part != "<local>")
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .filter(|value| !value.is_empty()),
    }
}

#[cfg(target_os = "macos")]
fn system_proxy() -> CliSystemProxy {
    std::process::Command::new("/usr/sbin/scutil")
        .arg("--proxy")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| parse_macos_system_proxy(&String::from_utf8_lossy(&output.stdout)))
        .unwrap_or_default()
}

#[cfg(target_os = "windows")]
fn system_proxy() -> CliSystemProxy {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};

    let Ok(settings) = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings")
    else {
        return CliSystemProxy::default();
    };
    if settings.get_value::<u32, _>("ProxyEnable").ok() != Some(1) {
        return CliSystemProxy::default();
    }
    let Ok(server) = settings.get_value::<String, _>("ProxyServer") else {
        return CliSystemProxy::default();
    };
    let bypass = settings.get_value::<String, _>("ProxyOverride").ok();
    parse_windows_system_proxy(&server, bypass.as_deref())
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn system_proxy() -> CliSystemProxy {
    CliSystemProxy::default()
}

fn launch_proxy_env(
    configured: Option<&str>,
    system: CliSystemProxy,
    mut getenv: impl FnMut(&str) -> Option<String>,
) -> Vec<(String, String)> {
    let configured = configured.and_then(normalized_proxy_url);
    let inherited = |upper: &str, lower: &str, getenv: &mut dyn FnMut(&str) -> Option<String>| {
        getenv(upper)
            .or_else(|| getenv(lower))
            .and_then(|value| normalized_proxy_url(&value))
    };
    let http = configured
        .clone()
        .or_else(|| inherited("HTTP_PROXY", "http_proxy", &mut getenv))
        .or(system.http);
    let https = configured
        .clone()
        .or_else(|| inherited("HTTPS_PROXY", "https_proxy", &mut getenv))
        .or(system.https);
    let all = configured
        .clone()
        .or_else(|| inherited("ALL_PROXY", "all_proxy", &mut getenv));
    let no_proxy = getenv("NO_PROXY")
        .or_else(|| getenv("no_proxy"))
        .or(system.no_proxy)
        .unwrap_or_default();
    let no_proxy = if http.is_some() || https.is_some() || all.is_some() {
        Some(
            [no_proxy.as_str(), "localhost,127.0.0.1,::1"]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(","),
        )
    } else {
        None
    };

    let mut result = Vec::new();
    for (key, value) in [
        ("HTTP_PROXY", http),
        ("HTTPS_PROXY", https),
        ("ALL_PROXY", all),
        ("NO_PROXY", no_proxy),
    ] {
        if let Some(value) = value {
            result.push((key.to_string(), value));
        }
    }
    result
}

/// Check only local proxy listeners. Remote proxies are left alone: a short
/// TCP probe is not a reliable health check for them.
fn unavailable_local_proxy(env_vars: &[(String, String)]) -> Option<String> {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
    use std::time::Duration;

    let mut checked = std::collections::HashSet::new();
    for (name, value) in env_vars {
        if !matches!(name.as_str(), "HTTPS_PROXY" | "HTTP_PROXY" | "ALL_PROXY") {
            continue;
        }
        let Ok(url) = url::Url::parse(value) else {
            continue;
        };
        let Some(host) = url.host_str() else {
            continue;
        };
        let host = host.trim_matches(['[', ']']);
        let Some(port) = url.port_or_known_default() else {
            continue;
        };
        let addresses = if host == "localhost" {
            vec![
                SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
                SocketAddr::from((Ipv6Addr::LOCALHOST, port)),
            ]
        } else if let Ok(ip) = host.parse::<IpAddr>() {
            if !ip.is_loopback() {
                continue;
            }
            vec![SocketAddr::from((ip, port))]
        } else {
            continue;
        };
        if !checked.insert((host.to_string(), addresses[0].port())) {
            continue;
        }
        if addresses
            .iter()
            .any(|address| TcpStream::connect_timeout(address, Duration::from_millis(200)).is_ok())
        {
            continue;
        }
        return Some(format!("{host}:{}", addresses[0].port()));
    }
    None
}

/// An explicitly configured app proxy should surface a broken local listener.
/// Automatically discovered process/OS proxies may be stale (especially in a
/// VM), so omit those endpoints and let the CLI connect directly. Always pass
/// both cases of each variable to the terminal: its login shell may otherwise
/// restore an old lowercase proxy after the outer launcher has selected direct.
fn resolved_launch_proxy_env(
    configured: Option<&str>,
    system: CliSystemProxy,
    getenv: impl FnMut(&str) -> Option<String>,
) -> Result<Vec<(String, String)>, String> {
    let explicitly_configured = configured.and_then(normalized_proxy_url).is_some();
    let mut selected = launch_proxy_env(configured, system, getenv);
    let mut skipped_local_proxy = false;

    for (name, value) in &mut selected {
        if !matches!(name.as_str(), "HTTP_PROXY" | "HTTPS_PROXY" | "ALL_PROXY") {
            continue;
        }
        if let Some(endpoint) = unavailable_local_proxy(&[(name.clone(), value.clone())]) {
            if explicitly_configured {
                return Err(format!("LOCAL_PROXY_UNAVAILABLE|{endpoint}"));
            }
            log::info!(
                "CLI auto proxy {endpoint} is unavailable; using direct connection for {name}"
            );
            value.clear();
            skipped_local_proxy = true;
        }
    }

    let has_proxy = selected.iter().any(|(name, value)| {
        matches!(name.as_str(), "HTTP_PROXY" | "HTTPS_PROXY" | "ALL_PROXY") && !value.is_empty()
    });
    if skipped_local_proxy && !has_proxy {
        if let Some((_, value)) = selected.iter_mut().find(|(name, _)| name == "NO_PROXY") {
            *value = "*".to_string();
        } else {
            selected.push(("NO_PROXY".to_string(), "*".to_string()));
        }
    }

    let mut result = Vec::with_capacity(8);
    for (upper, lower) in [
        ("HTTP_PROXY", "http_proxy"),
        ("HTTPS_PROXY", "https_proxy"),
        ("ALL_PROXY", "all_proxy"),
        ("NO_PROXY", "no_proxy"),
    ] {
        let value = selected
            .iter()
            .find(|(name, _)| name == upper)
            .map(|(_, value)| value.as_str())
            .unwrap_or_default()
            .to_string();
        result.push((upper.to_string(), value.clone()));
        result.push((lower.to_string(), value));
    }
    Ok(result)
}

/// The proxy for the assistant runtime's model requests, chosen as for a CLI
/// Ofox launches: the app's proxy, else a reachable process or OS proxy for
/// HTTPS. An app proxy whose local listener is down is still used (requests
/// fail through it, never around it). Returns the URL, which may hold
/// credentials and must never be logged, and the hosts that bypass it.
fn assistant_proxy_from(
    configured: Option<&str>,
    system: CliSystemProxy,
    mut getenv: impl FnMut(&str) -> Option<String>,
) -> Option<(String, String)> {
    let selected = match resolved_launch_proxy_env(configured, system, &mut getenv) {
        Ok(selected) => selected,
        Err(_) => launch_proxy_env(configured, CliSystemProxy::default(), |_| None),
    };
    let value = |name: &str| {
        selected
            .iter()
            .find(|(key, value)| key == name && !value.is_empty())
            .map(|(_, value)| value.clone())
    };
    let url = value("HTTPS_PROXY").or_else(|| value("ALL_PROXY"))?;
    Some((url, value("NO_PROXY").unwrap_or_default()))
}

/// [`assistant_proxy_from`] for this process and OS. Blocking: it asks the
/// OS and probes a local proxy listener.
pub(crate) fn assistant_proxy(configured: Option<&str>) -> Option<(String, String)> {
    assistant_proxy_from(configured, system_proxy(), |key| std::env::var(key).ok())
}

/// The shared HTTP client also follows OS proxy settings when no in-app
/// proxy is configured. Reuse the CLI's platform-aware detection so a dead
/// loopback proxy cannot break the model catalog or account requests.
pub(crate) fn unavailable_system_proxy() -> Option<String> {
    let env_vars = launch_proxy_env(None, system_proxy(), |key| std::env::var(key).ok());
    unavailable_local_proxy(&env_vars)
}

#[cfg(target_os = "macos")]
fn workbuddy_macos_launch_command(path: &std::path::Path) -> std::process::Command {
    let mut command = std::process::Command::new("open");
    command.arg(path);
    command
}

/// 与 `TOOL_META` 的 `cliBin` 字段保持一致。openclaw/hermes 不在此列——
/// openclaw 走 gateway 不需要交互式 CLI，hermes 是 dashboard 服务，另有
/// `launch_hermes_dashboard` 命令。
fn resolve_cli_bin(tool_id: &str) -> Option<&'static str> {
    match tool_id {
        "claude" => Some("claude"),
        "codex" => Some("codex"),
        "gemini" => Some("gemini"),
        "opencode" => Some("opencode"),
        "dsh" => Some("dsh"),
        "pi" => Some("pi"),
        "grok" => Some("grok"),
        "mcode" => Some("mcode"),
        "kimi" => Some("kimi"),
        "omp" => Some("omp"),
        "copilot" => Some("copilot"),
        _ => None,
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn shell_single_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// OpenCode 的当前模型记在它自己的状态里（`recent` 第一项），配置里写了 `model` 时它会
/// 盖住 TUI 的选择，所以用 `--model` 把用户最近的选择带上：选的是 Ofox 的条目（桌面端
/// 管的，或用户自己配的、同样指向 Ofox 网关的）就带上；选了别家的不覆盖。没选过才用
/// 桌面端保存的。返回完整的 `<服务商>/<模型>`。
fn opencode_launch_selection(
    live: Option<(String, String)>,
    live_is_ofox: bool,
    saved: Option<(String, String)>,
) -> Option<String> {
    match live {
        Some((provider, model)) if live_is_ofox => Some(format!("{provider}/{model}")),
        Some(_) => None,
        None => saved
            .filter(|(provider, model)| {
                provider.trim().starts_with("ofox-") && !model.trim().is_empty()
            })
            .map(|(provider, model)| format!("{}/{}", provider.trim(), model.trim())),
    }
}

fn cli_args(tool_id: &str, bin: &str, model: Option<&str>) -> Vec<String> {
    let mut args = vec![bin.to_string()];

    // dsh 0.2 起必须指定 profile，单写 `dsh` 只报「--profile <name> is required」。
    // 打开 Web 界面，和旧版不带参数时一样。
    if tool_id == "dsh" {
        args.push("web".to_string());
    }

    if tool_id == "opencode" {
        if let Some(model) = model {
            args.push("--model".to_string());
            args.push(model.to_string());
        }
    }

    args
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn build_unix_command(args: &[String]) -> String {
    let quoted_args = args
        .iter()
        .map(|arg| shell_single_quote(arg))
        .collect::<Vec<_>>()
        .join(" ");
    let restore_proxy = [
        "HTTP_PROXY",
        "http_proxy",
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
        "NO_PROXY",
        "no_proxy",
        "PI_CODING_AGENT_DIR",
        "DSH_HOME",
    ]
        .iter()
        .map(|name| {
            format!(
                "if [ \"${{OFOX_LAUNCH_{name}+x}}\" ]; then if [ -n \"$OFOX_LAUNCH_{name}\" ]; then export {name}=\"$OFOX_LAUNCH_{name}\"; else unset {name}; fi; unset OFOX_LAUNCH_{name}; fi;"
            )
        })
        .collect::<Vec<_>>()
        .join(" ");

    format!(
        r#""${{SHELL:-/bin/zsh}}" -l -i -c '{restore_proxy} command -v "$1" >/dev/null 2>&1 || {{ echo "[ofox-switch] $1 未安装或不在 PATH 中"; exit 127; }}; exec "$@"' ofox-launch {quoted_args}"#,
    )
}

#[tauri::command]
pub async fn launch_tool_cli(app: AppHandle, tool_id: String) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    if tool_id == "codex" && super::misc::cli_is_missing("codex").await? {
        if let Some(installation) = super::tool_update::codex_desktop_version().await? {
            let status = tokio::process::Command::new("/usr/bin/open")
                .arg(installation.path)
                .status()
                .await
                .map_err(|e| e.to_string())?;
            return if status.success() {
                Ok(())
            } else {
                Err("Could not open Codex desktop app".into())
            };
        }
    }
    let bin = resolve_cli_bin(&tool_id).ok_or_else(|| format!("工具 {tool_id} 不支持一键打开"))?;

    // Codex and Claude may live in CODEX_HOME / CLAUDE_CONFIG_DIR.
    crate::agent_env::ready().await;

    if tool_id == "grok" {
        let state = app.state::<crate::store::AppState>();
        if crate::native_tools::repair_grok_backend(&state.db)
            .await
            .is_err()
        {
            log::warn!("Could not refresh the Grok model backend before launch");
        }
    }

    // Self-heal bindings created by older Ofox versions. Gemini CLI otherwise
    // stops at its first-run auth chooser despite GEMINI_API_KEY being present.
    if tool_id == "gemini" {
        crate::gemini_config::ensure_api_key_auth_selected()
            .map_err(|e| format!("同步 Gemini 认证方式失败: {e}"))?;
    }

    if matches!(tool_id.as_str(), "claude" | "gemini") {
        let state = app.state::<crate::store::AppState>();
        crate::commands::manage_tool::follow_live_model(&state, &tool_id).await;
    }

    // Only model compatibility metadata is managed at launch; MCP changes require a library preview.
    if tool_id == "codex" {
        // Warm the process-based probe before taking the configuration write lock.
        match tokio::task::spawn_blocking(crate::services::ofox_bind::codex_probe::flag_support)
            .await
        {
            Ok(_) => {}
            Err(e) => log::warn!("Codex compatibility probe failed: {e}"),
        }
        let _guard = crate::services::ofox_bind::BIND_LOCK.lock().await;
        let state = app.state::<crate::store::AppState>();
        if let Err(e) = crate::services::ofox_bind::strip_codex_flag_ignored(&state.db) {
            log::warn!("清理 Codex 配置里被忽略的设置失败: {e}");
        }
    }

    let selection = if tool_id == "opencode" {
        let state = app.state::<crate::store::AppState>();
        let saved = crate::commands::manage_tool::read_active_provider_and_model_for(
            &state,
            &AppType::OpenCode,
        )
        .ok();
        let live = crate::services::ofox_bind::opencode_state::live_selection().unwrap_or(None);
        let live_is_ofox = live.as_ref().is_some_and(|selection| {
            selection.provider == crate::services::ofox_bind::opencode_state::PROVIDER_ID
                || crate::services::ofox_bind::opencode_state::is_gateway(&selection.provider)
        });
        opencode_launch_selection(
            live.map(|selection| (selection.provider, selection.model)),
            live_is_ofox,
            saved,
        )
    } else {
        None
    };

    #[cfg(target_os = "macos")]
    let resolved = match tool_id.as_str() {
        "copilot"
            if matches!(
                super::tool_update::probe_executable("copilot").await,
                Err(super::tool_update::ProbeError::NotFound)
            ) =>
        {
            super::misc::managed_copilot().map(|(path, _)| path)
        }
        "omp" => super::tool_update::probe_executable("omp")
            .await
            .ok()
            .map(|installation| installation.path.to_string_lossy().into_owned()),
        _ => None,
    };
    #[cfg(target_os = "macos")]
    let bin = resolved.as_deref().unwrap_or(bin);
    let args = cli_args(&tool_id, bin, selection.as_deref());

    // `$SHELL -l -i -c "…"`：交给用户的 login shell 处理 rc 加载，
    // 避开 bash 硬 source zshrc 会踩到 zsh 语法（`(N)` glob 修饰符、
    // `${(%):-%x}` prompt 展开）的坑。`-l` 触发 profile 系列，`-i` 触发
    // 交互 rc（zshrc/bashrc），跟用户手动打开终端敲命令时的环境一致。
    //
    // CLI 及其参数通过内层 shell 的位置参数传入，并由 `exec "$@"` 启动；
    // 不把 model 等值拼进 shell 程序文本，避免空格或特殊字符改变命令语义。
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    let command_line = build_unix_command(&args);

    #[cfg(target_os = "windows")]
    let command_line = match super::misc::wsl_distro_for_tool(&tool_id) {
        // A CLI bound to WSL is not on the Windows PATH; keep its old launch.
        Some(_) => args.join(" "),
        None => match super::windows_tools::find_tool(bin) {
            Some(program) => super::misc::windows_batch_line(&program, &args[1..])?,
            None => {
                if tool_id == "codex" && super::windows_chatgpt::launch_chatgpt_desktop_app()? {
                    return Ok(());
                }
                return Err(format!("TOOL_NOT_INSTALLED|{tool_id}"));
            }
        },
    };

    let mut proxy_env = terminal_proxy_env(&app)?;
    if let Some(config) = native_config_env(&tool_id)? {
        proxy_env.push(config);
    }
    launch_terminal_running_with_env(&command_line, &format!("launch_{tool_id}"), &proxy_env)
}

/// Launch with the same native config directory used by binding and sessions,
/// even when the login shell's profile changes an inherited override.
pub(crate) fn native_config_env(tool: &str) -> Result<Option<(String, String)>, String> {
    let Some(tool) = crate::app_config::BindableTool::native(tool).filter(|tool| {
        matches!(
            tool,
            crate::app_config::BindableTool::Pi | crate::app_config::BindableTool::Dsh
        )
    }) else {
        return Ok(None);
    };
    let directory = crate::native_tools::config_dir(tool)?;
    let directory = directory
        .to_str()
        .ok_or_else(|| "原生工具目录不是有效的 UTF-8 路径".to_string())?;
    Ok(Some((
        if tool == crate::app_config::BindableTool::Pi {
            "PI_CODING_AGENT_DIR"
        } else {
            "DSH_HOME"
        }
        .into(),
        directory.into(),
    )))
}

/// Proxy variables for a terminal Ofox opens (to launch or install a CLI):
/// Ofox's configured proxy, else a reachable system/process proxy.
pub(crate) fn terminal_proxy_env(app: &AppHandle) -> Result<Vec<(String, String)>, String> {
    let state = app.state::<crate::store::AppState>();
    let configured_proxy = state.db.get_global_proxy_url().ok().flatten();
    resolved_launch_proxy_env(configured_proxy.as_deref(), system_proxy(), |key| {
        std::env::var(key).ok()
    })
}

/// Unified launcher: CLI tools continue to open in a terminal, while
/// desktop-app tools are started natively without shelling through a CLI.
#[tauri::command]
pub async fn launch_tool(app: AppHandle, tool_id: String) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    if tool_id == "chatgpt" {
        return match super::chatgpt_app::launch_chatgpt_desktop_app() {
            Ok(true) => Ok(()),
            Ok(false) => Err("ChatGPT App 尚未安装".to_string()),
            Err(err) => Err(err),
        };
    }
    #[cfg(target_os = "windows")]
    if tool_id == "chatgpt" {
        return match super::windows_chatgpt::launch_chatgpt_desktop_app() {
            Ok(true) => Ok(()),
            Ok(false) => Err("ChatGPT App 尚未安装".to_string()),
            Err(err) => Err(err),
        };
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    if tool_id == "chatgpt" {
        return Err("ChatGPT App 目前仅支持 macOS / Windows".to_string());
    }

    if tool_id == "agy" {
        return launch_antigravity_cli(&app).await;
    }
    if tool_id == "claude-desktop" {
        return launch_claude_desktop().await;
    }

    if tool_id != "workbuddy" {
        return launch_tool_cli(app, tool_id).await;
    }

    let path = crate::commands::misc::find_workbuddy_app()
        .await?
        .ok_or("WorkBuddy is not installed")?
        .path;

    #[cfg(target_os = "macos")]
    {
        let status = workbuddy_macos_launch_command(&path)
            .status()
            .map_err(|error| format!("启动 WorkBuddy 失败：{error}"))?;
        if !status.success() {
            return Err(format!("启动 WorkBuddy 失败（{}）", path.display()));
        }
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        std::process::Command::new(&path)
            .spawn()
            .map_err(|error| format!("启动 WorkBuddy 失败：{error}"))?;
        Ok(())
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = path;
        Err("WorkBuddy 首版仅支持 macOS 和 Windows".to_string())
    }
}

/// Return the native launch target rather than inferring installation from config.
pub(crate) async fn claude_desktop_target(
) -> Result<Option<(std::path::PathBuf, Option<String>)>, String> {
    use std::path::PathBuf;
    #[cfg(target_os = "macos")]
    {
        let user = crate::config::get_home_dir().join("Applications/Claude.app");
        for path in [user, PathBuf::from("/Applications/Claude.app")] {
            if !path
                .join("Contents/MacOS/Claude")
                .try_exists()
                .map_err(|_| "Cannot inspect Claude Desktop")?
            {
                continue;
            }
            let output = tokio::process::Command::new("/usr/libexec/PlistBuddy")
                .args(["-c", "Print CFBundleShortVersionString"])
                .arg(path.join("Contents/Info.plist"))
                .output()
                .await
                .ok();
            let version = output
                .filter(|out| out.status.success())
                .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string());
            return Ok(Some((path, version)));
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let result = tokio::task::spawn_blocking(|| {
            let output = std::process::Command::new("powershell.exe")
                .args(["-NoProfile", "-NonInteractive", "-Command", r#"
                  $ErrorActionPreference = 'Stop'
                  $app = Get-StartApps | Where-Object { $_.Name -eq 'Claude' -and $_.AppID -like '*!*' } | Select-Object -First 1
                  if ($app) {
                      $family = ($app.AppID -split '!')[0]
                      $pkg = Get-AppxPackage | Where-Object PackageFamilyName -eq $family | Select-Object -First 1
                      Write-Output ('shell:AppsFolder\' + $app.AppID)
                      if ($pkg) { Write-Output $pkg.Version }
                  }
                "#])
                .creation_flags(0x08000000)
                .output()
                .map_err(|_| "Cannot inspect Windows Start apps")?;
            if !output.status.success() {
                return Err("Cannot inspect Windows Start apps");
            }
            let stdout = String::from_utf8_lossy(&output.stdout);
            let mut lines = stdout.lines().map(str::trim).filter(|line| !line.is_empty());
            Ok(lines.next().map(|target| (PathBuf::from(target), lines.next().map(str::to_string))))
        }).await.map_err(|_| "Cannot inspect Claude Desktop")??;
        if result.is_some() {
            return Ok(result);
        }
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| crate::config::get_home_dir().join("AppData/Local"));
        let install = base.join("AnthropicClaude");
        if let Ok(entries) = std::fs::read_dir(install) {
            let candidate = entries
                .filter_map(Result::ok)
                .filter_map(|entry| {
                    let name = entry.file_name().into_string().ok()?;
                    let version: Vec<u64> = name
                        .strip_prefix("app-")?
                        .split('.')
                        .map(str::parse)
                        .collect::<Result<_, _>>()
                        .ok()?;
                    let exe = entry.path().join("claude.exe");
                    exe.is_file().then_some((version, exe, name))
                })
                .max_by(|a, b| a.0.cmp(&b.0));
            if let Some((_, exe, version)) = candidate {
                return Ok(Some((exe, Some(version.trim_start_matches("app-").into()))));
            }
        }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = PathBuf::new();
    Ok(None)
}

async fn launch_claude_desktop() -> Result<(), String> {
    let (target, _) = claude_desktop_target()
        .await?
        .ok_or("TOOL_NOT_INSTALLED|claude-desktop")?;
    #[cfg(target_os = "macos")]
    let result = tokio::process::Command::new("/usr/bin/open")
        .arg(target)
        .status()
        .await;
    #[cfg(windows)]
    return if target.is_absolute() {
        std::process::Command::new(target).spawn()
    } else {
        std::process::Command::new("explorer.exe")
            .arg(target)
            .spawn()
    }
    .map(|_| ())
    .map_err(|_| "Could not open Claude Desktop".into());
    #[cfg(target_os = "macos")]
    return if result.is_ok_and(|status| status.success()) {
        Ok(())
    } else {
        Err("Could not open Claude Desktop".into())
    };
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = target;
        Err("Claude Desktop is available on macOS and Windows".into())
    }
}

async fn launch_antigravity_cli(app: &AppHandle) -> Result<(), String> {
    use crate::app_config::BindableTool::Agy;
    use crate::commands::ofox_auth::{acquire_bind_token, OfoxAuthState};

    let install =
        super::tool_update::probe_executable("agy")
            .await
            .map_err(|error| match error {
                super::tool_update::ProbeError::NotFound => "TOOL_NOT_INSTALLED|agy".into(),
                _ => "Could not detect Antigravity CLI".to_string(),
            })?;
    if install.error.is_some() {
        return Err("Could not detect Antigravity CLI".into());
    }
    let settings = crate::settings::get_settings();
    if !settings.ofox_apex_resolved.unwrap_or(false) && !settings.ofox_apex_pinned.unwrap_or(false)
    {
        crate::ofox_apex::probe_apex_on_startup(app, &crate::proxy::http_client::get()).await;
    }

    let auth = app.state::<OfoxAuthState>();
    let access = auth.0.read().await.get_valid_access_token().await.ok();
    let catalog =
        crate::services::model_fetch::fetch_ofox_catalog("gemini", access.as_deref(), false)
            .await?;
    let model = catalog
        .models
        .iter()
        .map(|m| crate::gemini_config::normalize_gemini_env_model(&m.id))
        .filter(|id| {
            id.starts_with("gemini-")
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        })
        .find(|id| id.contains("flash") && !id.contains("image"))
        .ok_or("No compatible OFox Gemini model is available")?;
    let base = crate::ofox_endpoints::gemini_base_url();
    let key = acquire_bind_token(Agy, &auth.0).await?;
    if key.is_empty()
        || !key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    {
        return Err("Invalid OFox key for Antigravity CLI".into());
    }

    let root = crate::config::get_app_config_dir().join("agy");
    let profile = root.join(crate::ofox_apex::current_apex());
    let config = profile.join("antigravity-cli/settings.json");
    let label = "OFox Gemini";
    let _guard = crate::config_io::lock();
    let mut doc = match std::fs::read(&config) {
        Ok(bytes) => serde_json::from_slice::<serde_json::Value>(&bytes)
            .ok()
            .filter(serde_json::Value::is_object)
            .ok_or("Cannot read the OFox Antigravity profile")?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
        Err(_) => return Err("Cannot read the OFox Antigravity profile".into()),
    };
    doc["modelProvider"] = serde_json::json!("gemini");
    doc["model"] = serde_json::json!(label);
    doc["customModelsConfig"] = serde_json::json!({"customModels":[{
        "modelName": format!("gemini-api://{base}/v1beta/models/{model}"), "label": label
    }]});
    crate::config::atomic_write(
        &config,
        &serde_json::to_vec_pretty(&doc)
            .map_err(|_| "Cannot encode the OFox Antigravity profile")?,
    )
    .map_err(|_| "Cannot save the OFox Antigravity profile")?;
    drop(_guard);

    let proxy = terminal_proxy_env(app)?;
    let (handoff, receiver) = agy_key_handoff(key).await?;
    let args = [format!("--gemini_dir={}", profile.display())];
    let launcher = match agy_launcher(&install, &args, &handoff, &base) {
        Ok(launcher) => launcher,
        Err(error) => {
            receiver.abort();
            return Err(error);
        }
    };
    if let Err(error) = launch_terminal_running_with_env(&launcher, "launch_agy", &proxy) {
        receiver.abort();
        return Err(error);
    }
    crate::ofox_api_keys::mark_key_used(Agy);
    Ok(())
}

/// The terminal loads the key exactly once from loopback. Only a random,
/// expiring capability appears in launch arguments and scripts.
async fn agy_key_handoff(key: String) -> Result<(String, tokio::task::JoinHandle<()>), String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::time::{timeout, Duration};
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .map_err(|_| "Cannot start the Antigravity credential handoff")?;
    let port = listener
        .local_addr()
        .map_err(|_| "Cannot start the Antigravity credential handoff")?
        .port();
    let nonce = uuid::Uuid::new_v4().simple().to_string();
    let expected = format!("GET /{nonce} HTTP/1.");
    let task = tokio::spawn(async move {
        let serve = async {
            for _ in 0..16 {
                let (mut conn, _) = listener.accept().await?;
                let matched = timeout(Duration::from_secs(2), async {
                    let mut request = Vec::new();
                    for _ in 0..4096 {
                        request.push(conn.read_u8().await?);
                        if request.ends_with(b"\r\n\r\n") {
                            break;
                        }
                    }
                    Ok::<bool, std::io::Error>(
                        request.starts_with(expected.as_bytes()) && request.ends_with(b"\r\n\r\n"),
                    )
                })
                .await;
                if matches!(matched, Ok(Ok(true))) {
                    let header = format!("HTTP/1.1 200 OK\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", key.len());
                    conn.write_all(header.as_bytes()).await?;
                    conn.write_all(key.as_bytes()).await?;
                    break;
                }
            }
            Ok::<(), std::io::Error>(())
        };
        let _ = timeout(Duration::from_secs(120), serve).await;
    });
    Ok((format!("http://127.0.0.1:{port}/{nonce}"), task))
}

fn agy_launcher(
    install: &super::tool_update::Installation,
    args: &[String],
    handoff: &str,
    base: &str,
) -> Result<String, String> {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        let script = format!(
            r#"#!/bin/bash
trap 'rm -f -- "$0"' EXIT
set +x
key="$(/usr/bin/curl -q --noproxy '*' -fsS --max-time 5 -- {})" || exit 1
[ -n "$key" ] || exit 1
PATH={} GEMINI_API_KEY="$key" GOOGLE_GEMINI_BASE_URL={} {} {}
"#,
            shell_single_quote(handoff),
            shell_single_quote(&install.search_path),
            shell_single_quote(base),
            shell_single_quote(&install.path.to_string_lossy()),
            args.iter()
                .map(|arg| shell_single_quote(arg))
                .collect::<Vec<_>>()
                .join(" ")
        );
        let script = super::misc::write_terminal_launcher("agy_session", ".sh", &script)?;
        Ok(format!(
            "/bin/bash {}",
            shell_single_quote(&script.to_string_lossy())
        ))
    }
    #[cfg(windows)]
    {
        use base64::Engine as _;
        let ps_literal = |s: &str| format!("'{}'", s.replace('\'', "''"));
        let exe = ps_literal(&install.path.to_string_lossy());
        let shell_path = ps_literal(&install.search_path);
        let url = ps_literal(handoff);
        let endpoint = ps_literal(base);
        let arguments = args
            .iter()
            .map(|arg| ps_literal(arg))
            .collect::<Vec<_>>()
            .join(", ");
        let script = format!(
            r#"
$ErrorActionPreference = 'Stop'
$key = & (Join-Path $env:SystemRoot 'System32/curl.exe') -q --noproxy '*' -fsS --max-time 5 {url}
if ($LASTEXITCODE -ne 0 -or [string]::IsNullOrEmpty($key)) {{
    Write-Error 'Could not receive the OFox credential. Reopen Antigravity CLI from OFox.'
}}
$env:PATH = {shell_path}
$env:GEMINI_API_KEY = $key
$env:GOOGLE_GEMINI_BASE_URL = {endpoint}
$agyArgs = @({arguments})
& {exe} @agyArgs
exit $LASTEXITCODE
"#
        );
        let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
        Ok(format!(
            "powershell.exe -NoLogo -NoProfile -EncodedCommand {encoded}"
        ))
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = (install, args, handoff, base);
        Err("Antigravity CLI launch is unavailable on this platform".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_system_proxy_parser_reads_https_and_bypass_hosts() {
        let proxy = parse_macos_system_proxy(
            "<dictionary> {\n  ExceptionsList : <array> {\n    0 : *.local\n  }\n  HTTPSEnable : 1\n  HTTPSPort : 7890\n  HTTPSProxy : 127.0.0.1\n}\n",
        );
        assert_eq!(proxy.https.as_deref(), Some("http://127.0.0.1:7890"));
        assert_eq!(proxy.no_proxy.as_deref(), Some("*.local"));
        assert!(proxy.http.is_none());
    }

    #[test]
    fn windows_system_proxy_parser_handles_per_protocol_endpoints() {
        let proxy = parse_windows_system_proxy(
            "http=127.0.0.1:8080;https=127.0.0.1:7890",
            Some("<local>;*.internal"),
        );
        assert_eq!(proxy.http.as_deref(), Some("http://127.0.0.1:8080"));
        assert_eq!(proxy.https.as_deref(), Some("http://127.0.0.1:7890"));
        assert_eq!(proxy.no_proxy.as_deref(), Some("*.internal"));
    }

    #[test]
    fn launch_proxy_uses_configured_proxy_then_inherited_then_system() {
        let system = CliSystemProxy {
            http: Some("http://system:8080".to_string()),
            https: Some("http://system:7890".to_string()),
            no_proxy: Some("*.local".to_string()),
        };
        let inherited =
            |key: &str| (key == "HTTPS_PROXY").then(|| "http://process:7890".to_string());
        let env = launch_proxy_env(None, system, inherited);
        assert!(env.contains(&("HTTPS_PROXY".to_string(), "http://process:7890".to_string())));
        assert!(env.contains(&("HTTP_PROXY".to_string(), "http://system:8080".to_string())));
        assert!(env.iter().any(|(key, value)| key == "NO_PROXY"
            && value.contains("*.local")
            && value.contains("127.0.0.1")));

        let configured = launch_proxy_env(
            Some("http://configured:9000"),
            CliSystemProxy::default(),
            inherited,
        );
        for key in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
            assert!(configured.contains(&(key.to_string(), "http://configured:9000".to_string())));
        }
    }

    #[test]
    fn local_proxy_preflight_reports_missing_listener_without_credentials() {
        use std::net::{Ipv4Addr, TcpListener};

        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let env = vec![(
            "HTTPS_PROXY".to_string(),
            format!("http://user:secret@127.0.0.1:{port}"),
        )];
        assert_eq!(unavailable_local_proxy(&env), None);
        drop(listener);
        assert_eq!(
            unavailable_local_proxy(&env),
            Some(format!("127.0.0.1:{port}"))
        );
    }

    #[test]
    fn stale_automatic_proxy_silently_selects_direct_for_both_env_cases() {
        use std::net::{Ipv4Addr, TcpListener};

        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let proxy = format!("http://127.0.0.1:{port}");
        let env = resolved_launch_proxy_env(
            None,
            CliSystemProxy {
                http: Some(proxy.clone()),
                https: Some(proxy),
                no_proxy: None,
            },
            |_| None,
        )
        .unwrap();

        for key in [
            "HTTP_PROXY",
            "http_proxy",
            "HTTPS_PROXY",
            "https_proxy",
            "ALL_PROXY",
            "all_proxy",
        ] {
            assert_eq!(env.iter().find(|(name, _)| name == key).unwrap().1, "");
        }
        for key in ["NO_PROXY", "no_proxy"] {
            assert_eq!(env.iter().find(|(name, _)| name == key).unwrap().1, "*");
        }
    }

    #[test]
    fn stale_explicit_proxy_still_reports_the_listener() {
        use std::net::{Ipv4Addr, TcpListener};

        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let error = resolved_launch_proxy_env(
            Some(&format!("http://127.0.0.1:{port}")),
            CliSystemProxy::default(),
            |_| None,
        )
        .unwrap_err();
        assert_eq!(error, format!("LOCAL_PROXY_UNAVAILABLE|127.0.0.1:{port}"));
    }

    #[test]
    fn live_automatic_proxy_is_preserved_and_lowercase_cannot_override_it() {
        use std::net::{Ipv4Addr, TcpListener};

        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let proxy = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let env = resolved_launch_proxy_env(None, CliSystemProxy::default(), |key| {
            (key == "HTTPS_PROXY").then(|| proxy.clone())
        })
        .unwrap();
        for key in ["HTTPS_PROXY", "https_proxy"] {
            assert_eq!(env.iter().find(|(name, _)| name == key).unwrap().1, proxy);
        }
        assert_eq!(
            env.iter().find(|(name, _)| name == "HTTP_PROXY").unwrap().1,
            ""
        );
    }

    #[test]
    fn the_assistant_takes_the_app_proxy_else_a_reachable_https_proxy() {
        use std::net::{Ipv4Addr, TcpListener};

        let dead = {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            listener.local_addr().unwrap().port()
        };
        let live = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let live = format!("http://127.0.0.1:{}", live.local_addr().unwrap().port());
        let remote = || CliSystemProxy {
            http: Some("http://system:8080".into()),
            https: Some("http://system:7890".into()),
            no_proxy: Some("*.corp".into()),
        };

        // The app's proxy wins, even with its local listener down, and the
        // local debug gateway bypasses it.
        let app = format!("http://user:secret@127.0.0.1:{dead}");
        let (url, bypass) = assistant_proxy_from(Some(&app), remote(), |_| None).unwrap();
        assert_eq!(url, app);
        assert!(bypass.contains("localhost") && bypass.contains("127.0.0.1"));

        // Else the process's HTTPS proxy, then the OS's.
        let inherited = assistant_proxy_from(None, remote(), |key| {
            (key == "HTTPS_PROXY").then(|| live.clone())
        });
        assert_eq!(inherited.map(|(url, _)| url), Some(live.clone()));
        let (url, bypass) = assistant_proxy_from(None, remote(), |_| None).unwrap();
        assert_eq!(url, "http://system:7890");
        assert!(bypass.contains("*.corp"));

        // An automatic proxy whose local listener is gone: direct.
        let stale = CliSystemProxy {
            https: Some(format!("http://127.0.0.1:{dead}")),
            ..CliSystemProxy::default()
        };
        assert!(assistant_proxy_from(None, stale, |_| None).is_none());
        assert!(assistant_proxy_from(None, CliSystemProxy::default(), |_| None).is_none());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn unix_login_shell_cannot_restore_a_stale_proxy_after_direct_selection() {
        let profile = tempfile::tempdir().unwrap();
        std::fs::write(
            profile.path().join(".zshrc"),
            "export HTTPS_PROXY=http://127.0.0.1:7890\nexport https_proxy=http://127.0.0.1:7890\n",
        )
        .unwrap();
        let command = build_unix_command(&["/usr/bin/env".to_string()]);
        let mut process = std::process::Command::new("/bin/bash");
        process
            .arg("-c")
            .arg(command)
            .env("SHELL", "/bin/zsh")
            .env("ZDOTDIR", profile.path());
        for (name, value) in
            resolved_launch_proxy_env(None, CliSystemProxy::default(), |_| None).unwrap()
        {
            process
                .env(&name, &value)
                .env(format!("OFOX_LAUNCH_{name}"), value);
        }
        let output = process.output().unwrap();
        assert!(output.status.success());
        let vars = String::from_utf8(output.stdout).unwrap();
        assert!(!vars.lines().any(|line| line.starts_with("HTTPS_PROXY=")));
        assert!(!vars.lines().any(|line| line.starts_with("https_proxy=")));
    }

    #[test]
    fn opencode_launch_passes_the_selected_model() {
        let args = cli_args(
            "opencode",
            "opencode",
            Some("ofox-opencode/openai/gpt-5.6-terra"),
        );
        assert_eq!(
            args,
            ["opencode", "--model", "ofox-opencode/openai/gpt-5.6-terra"]
        );
        assert_eq!(cli_args("opencode", "opencode", None), ["opencode"]);
        assert_eq!(cli_args("dsh", "dsh", None), ["dsh", "web"]);
    }

    fn pair(provider: &str, model: &str) -> Option<(String, String)> {
        Some((provider.to_string(), model.to_string()))
    }

    #[test]
    fn opencode_launch_uses_the_saved_ofox_model() {
        let chosen = opencode_launch_selection(None, false, pair("ofox-opencode", "openai/gpt-x"));
        assert_eq!(chosen.as_deref(), Some("ofox-opencode/openai/gpt-x"));
    }

    #[test]
    fn opencode_launch_does_not_override_when_the_saved_provider_is_not_ofox() {
        let chosen = opencode_launch_selection(None, false, pair("openai", "gpt-5.6-luna"));
        assert_eq!(chosen, None);
    }

    #[test]
    fn opencode_launch_follows_the_model_chosen_in_the_tui() {
        let chosen = opencode_launch_selection(
            pair("ofox-opencode", "anthropic/other"),
            true,
            pair("ofox-opencode", "openai/gpt-x"),
        );
        assert_eq!(chosen.as_deref(), Some("ofox-opencode/anthropic/other"));
    }

    #[test]
    fn opencode_launch_passes_a_tui_choice_of_the_users_own_ofox_entry() {
        let chosen = opencode_launch_selection(
            pair("ofox", "openai/gpt-6-luna"),
            true,
            pair("ofox-opencode", "openai/gpt-x"),
        );
        assert_eq!(chosen.as_deref(), Some("ofox/openai/gpt-6-luna"));
    }

    #[test]
    fn opencode_launch_does_not_override_a_tui_choice_of_another_provider() {
        let chosen = opencode_launch_selection(
            pair("anthropic", "claude"),
            false,
            pair("ofox-opencode", "openai/gpt-x"),
        );
        assert_eq!(chosen, None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn workbuddy_launch_uses_the_verified_app_path() {
        use std::ffi::OsStr;

        let path = std::path::Path::new("/Applications/WorkBuddy.app");
        let command = workbuddy_macos_launch_command(path);

        assert_eq!(command.get_program(), OsStr::new("open"));
        assert_eq!(command.get_args().collect::<Vec<_>>(), [path.as_os_str()]);
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn unix_command_passes_model_as_a_separate_argument() {
        let args = cli_args(
            "opencode",
            "opencode",
            Some("ofox-opencode/openai/gpt-5.6-terra"),
        );
        let command = build_unix_command(&args);
        assert!(command.contains("exec \"$@\""));
        assert!(command.contains("'--model' 'ofox-opencode/openai/gpt-5.6-terra'"));
        assert!(command.contains("export HTTPS_PROXY=\"$OFOX_LAUNCH_HTTPS_PROXY\""));
    }
}
