//! Antigravity App's startup-scoped Enterprise Gateway, isolated from the CLI.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tauri::{AppHandle, Manager};
use tokio::process::Command;

use crate::app_config::BindableTool;

mod gateway;

const UPDATE_REQUIRED: &str = "ANTIGRAVITY_APP_UPDATE_REQUIRED";
const REOPEN_REQUIRED: &str = "ANTIGRAVITY_APP_REOPEN_REQUIRED";
const PROFILE_CONFLICT: &str = "ANTIGRAVITY_APP_PROFILE_CONFLICT";
#[cfg(any(target_os = "macos", windows, test))]
const MANAGED_GATEWAY: &str = "ANTIGRAVITY_APP_MANAGED_GATEWAY";
const UNVERIFIED_APP: &str = "ANTIGRAVITY_APP_UNVERIFIED";

fn check_version(version: &str) -> Result<(), String> {
    // Windows file metadata can include a fourth version component.
    let semver = version.split('.').take(3).collect::<Vec<_>>().join(".");
    if semver::Version::parse(&semver).is_ok_and(|v| v >= semver::Version::new(2, 15, 0)) {
        Ok(())
    } else {
        Err(UPDATE_REQUIRED.into())
    }
}

#[cfg(target_os = "macos")]
pub(crate) async fn target() -> Result<Option<(PathBuf, Option<String>)>, String> {
    let candidates = [
        PathBuf::from("/Applications/Antigravity.app"),
        crate::config::get_home_dir().join("Applications/Antigravity.app"),
    ];
    let Some(app) =
        super::tool_update::detect_macos_apps(&candidates, "com.google.antigravity").await?
    else {
        return Ok(None);
    };
    let executable = app.path.join("Contents/MacOS/Antigravity");
    if !executable.is_file() {
        return Err("Cannot locate the Antigravity App executable".into());
    }
    Ok(Some((executable, app.version)))
}

#[cfg(windows)]
pub(crate) async fn target() -> Result<Option<(PathBuf, Option<String>)>, String> {
    let candidates = [
        ("LOCALAPPDATA", "Programs/Antigravity/Antigravity.exe"),
        ("ProgramFiles", "Antigravity/Antigravity.exe"),
    ];
    for (variable, relative) in candidates {
        let Some(base) = std::env::var_os(variable) else {
            continue;
        };
        let root = PathBuf::from(base);
        if !root.is_absolute() {
            continue;
        }
        let executable = root.join(relative);
        if !super::tool_update::candidate_exists(&executable)? || !executable.is_file() {
            continue;
        }
        let mut probe = Command::new("powershell.exe");
        probe
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "(Get-Item -LiteralPath $env:OFOX_APP_EXE).VersionInfo.ProductVersion",
            ])
            .env("OFOX_APP_EXE", &executable)
            .creation_flags(0x0800_0000);
        let output = super::tool_update::bounded_output(probe).await?;
        if !output.status.success() {
            return Err("Cannot read Antigravity App version metadata".into());
        }
        let version = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        return Ok(Some((executable, (!version.is_empty()).then_some(version))));
    }
    Ok(None)
}

#[cfg(not(any(target_os = "macos", windows)))]
pub(crate) async fn target() -> Result<Option<(PathBuf, Option<String>)>, String> {
    Ok(None)
}

async fn verify_publisher(executable: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let command = {
        let bundle = executable.ancestors().nth(3).ok_or(UNVERIFIED_APP)?;
        let mut command = Command::new("/usr/bin/codesign");
        command.args([
            "--verify",
            "--deep",
            "--strict",
            "-R=identifier \"com.google.antigravity\" and anchor apple generic and certificate leaf[subject.OU] = \"EQHXZ8M8AV\"",
        ]).arg(bundle);
        command
    };
    #[cfg(windows)]
    let command = {
        let mut command = Command::new("powershell.exe");
        command.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "$s = Get-AuthenticodeSignature -LiteralPath $env:OFOX_APP_EXE; if ($s.Status -ne 'Valid' -or $s.SignerCertificate.GetNameInfo('SimpleName', $false) -ne 'Google LLC') { exit 1 }; exit 0",
        ]).env("OFOX_APP_EXE", executable).creation_flags(0x0800_0000);
        command
    };
    #[cfg(any(target_os = "macos", windows))]
    {
        let output =
            super::tool_update::bounded_output_with_timeout(command, Duration::from_secs(10))
                .await
                .map_err(|_| UNVERIFIED_APP)?;
        if output.status.success() {
            return Ok(());
        }
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    let _ = executable;
    Err(UNVERIFIED_APP.into())
}

fn check_gateway_settings(path: &Path, conflict: &str) -> Result<(), String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err(conflict.into()),
    };
    let config: serde_json::Value = serde_json::from_str(&text).map_err(|_| conflict)?;
    if !config.is_object()
        || ["gateway", "models", "caCertPath"]
            .iter()
            .any(|field| config.get(field).is_some())
    {
        return Err(conflict.into());
    }
    Ok(())
}

fn check_managed_gateway() -> Result<(), String> {
    // Admin settings merge field by field and take precedence over env. A
    // managed URL could otherwise receive the Ofox key supplied by this app.
    #[cfg(target_os = "macos")]
    let policy_dir = PathBuf::from("/Library/Application Support");
    #[cfg(windows)]
    let policy_dir = std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    #[cfg(any(target_os = "macos", windows))]
    for relative in [
        "Antigravity/admin_settings.json",
        "Google/Antigravity/admin_settings.json",
    ] {
        check_gateway_settings(&policy_dir.join(relative), MANAGED_GATEWAY)?;
    }
    Ok(())
}

/// Electron and the language server have different data roots. Isolate both
/// so the running Google-account App and its automations are kept separate.
fn launch_command(
    executable: &Path,
    directory: &Path,
    endpoint: &str,
    key: &str,
    model: &str,
    proxy: &[(String, String)],
) -> Result<Command, String> {
    let profile_home = directory.join("profile-home");
    let electron = directory.join("electron");
    std::fs::create_dir_all(&profile_home)
        .map_err(|_| "Cannot prepare the Antigravity App profile")?;
    for relative in [".gemini/config/config.json", ".antigravity/settings.json"] {
        check_gateway_settings(&profile_home.join(relative), PROFILE_CONFLICT)?;
    }
    let mut data_arg = std::ffi::OsString::from("--user-data-dir=");
    data_arg.push(electron);
    let mut command = Command::new(executable);
    command
        .arg(data_arg)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .env_clear();
    // The App launches its language server and reads a login shell's env.
    // Supply OS context without inheriting gateway, runtime, or shell overrides.
    for name in ["PATH", "LANG", "LC_ALL", "USER", "LOGNAME", "TMPDIR"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    command
        .envs(proxy.iter().map(|(name, value)| (name, value)))
        .env("HOME", &profile_home)
        .env("AGY_LLM_GATEWAY_URL", endpoint)
        .env("AGY_LLM_GATEWAY_API_KEY", key)
        .env("AGY_LLM_GATEWAY_WIRE_PROTOCOL", "genai")
        .env("AGY_LLM_GATEWAY_MODELS", model)
        .env("AGY_LLM_GATEWAY_HEADERS", format!("x-goog-api-key: {key}"));
    #[cfg(target_os = "macos")]
    command
        .env("SHELL", "/bin/zsh")
        .env("ZDOTDIR", &profile_home);
    #[cfg(windows)]
    {
        for name in [
            "APPDATA",
            "LOCALAPPDATA",
            "ProgramData",
            "ProgramFiles",
            "SystemRoot",
            "SystemDrive",
            "COMSPEC",
            "TEMP",
            "TMP",
            "USERNAME",
            "windir",
        ] {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        command
            .arg("--wsl-distro=")
            .env("USERPROFILE", &profile_home);
    }
    Ok(command)
}

pub(crate) async fn supported_target() -> Result<PathBuf, String> {
    let (executable, version) = target()
        .await?
        .ok_or("TOOL_NOT_INSTALLED|antigravity-app")?;
    check_version(version.as_deref().unwrap_or_default())?;
    check_managed_gateway()?;
    verify_publisher(&executable).await?;
    Ok(executable)
}

pub(crate) async fn launch(app: &AppHandle) -> Result<(), String> {
    let tool = BindableTool::AntigravityApp;
    let executable = supported_target().await?;
    let settings = crate::settings::get_settings();
    if !settings.ofox_apex_resolved.unwrap_or(false) && !settings.ofox_apex_pinned.unwrap_or(false)
    {
        crate::ofox_apex::probe_apex_on_startup(app, &crate::proxy::http_client::get()).await;
    }
    let auth = app.state::<super::ofox_auth::OfoxAuthState>();
    let state = app.state::<crate::AppState>();
    let apex = crate::ofox_apex::current_apex();
    {
        let _guard = crate::services::ofox_bind::BIND_LOCK.lock().await;
        crate::native_tools::antigravity_app_profile(&state.db)?;
    }
    let endpoint = crate::ofox_endpoints::gemini_base_url_for(apex)
        .ok_or("Cannot resolve the Antigravity App gateway")?;
    let key = super::ofox_auth::acquire_bind_token(tool, &auth.0).await?;
    if key.is_empty()
        || !key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
    {
        return Err("Invalid OFox key for Antigravity App".into());
    }
    let issued_key = crate::settings::get_api_key_meta(tool)
        .filter(|meta| !meta.revoked)
        .ok_or("Antigravity App requires an active OFox tool key")?;
    let proxy = super::launch_tool::terminal_proxy_env(app)?;
    let client = crate::proxy::http_client::assistant_media_client()?;
    let (mut child, gateway) = {
        let _guard = crate::services::ofox_bind::BIND_LOCK.lock().await;
        if crate::ofox_apex::current_apex() != apex {
            return Err("Ofox region changed. Please reopen Antigravity App".into());
        }
        check_managed_gateway()?;
        let (directory, model) = crate::native_tools::antigravity_app_profile(&state.db)?;
        let db = state.db.clone();
        let binding = db
            .get_bind_record(tool.as_str())
            .map_err(|_| "Could not read the Antigravity App binding")?
            .ok_or("Antigravity App must be bound in Ofox")?;
        let gateway = gateway::start(client, endpoint, key, model.clone(), move || {
            crate::ofox_apex::current_apex() == apex
                && crate::settings::get_api_key_meta(tool)
                    .is_some_and(|meta| !meta.revoked && meta.key_id == issued_key.key_id)
                && db
                    .get_bind_record(tool.as_str())
                    .ok()
                    .flatten()
                    .is_some_and(|current| current.record == binding.record)
        })
        .await?;
        let child = launch_command(
            &executable,
            &directory,
            &gateway.endpoint,
            &gateway.token,
            &model,
            &proxy,
        )?
        .spawn()
        .map_err(|_| "Could not start Antigravity App")?;
        (child, gateway)
    };
    // Electron's profile lock forwards a second launch to the existing window.
    // That instance still holds its old gateway, so prompt the user to quit it.
    if let Ok(result) = tokio::time::timeout(Duration::from_secs(2), child.wait()).await {
        return match result {
            Ok(status) if status.success() => Err(REOPEN_REQUIRED.into()),
            _ => Err("Could not start Antigravity App".into()),
        };
    }
    tokio::spawn(async move {
        let _ = child.wait().await;
        drop(gateway);
    });
    crate::ofox_api_keys::mark_key_used(tool);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn desktop_gateway_uses_a_separate_profile_and_process_only_key() {
        let dir = tempfile::tempdir().unwrap();
        let key = "local-test-key";
        for apex in ["ofox.ai", "ofox.io"] {
            let base = crate::ofox_endpoints::gemini_base_url_for(apex).unwrap();
            let cmd = launch_command(
                Path::new("Antigravity"),
                dir.path(),
                &base,
                key,
                "gemini-2.5-flash-lite",
                &[],
            )
            .unwrap();
            let cmd = cmd.as_std();
            assert!(cmd
                .get_args()
                .all(|arg| !arg.to_string_lossy().contains(key)));
            let vars = cmd.get_envs().collect::<std::collections::HashMap<_, _>>();
            assert_eq!(
                vars[OsStr::new("AGY_LLM_GATEWAY_URL")],
                Some(OsStr::new(&base))
            );
            assert_eq!(
                vars[OsStr::new("AGY_LLM_GATEWAY_API_KEY")],
                Some(OsStr::new(key))
            );
            assert_eq!(
                vars[OsStr::new("AGY_LLM_GATEWAY_MODELS")],
                Some(OsStr::new("gemini-2.5-flash-lite"))
            );
            assert_eq!(
                vars[OsStr::new("HOME")],
                Some(dir.path().join("profile-home").as_os_str())
            );
            #[cfg(windows)]
            assert_eq!(vars[OsStr::new("USERPROFILE")], vars[OsStr::new("HOME")]);
        }
        let config = dir.path().join("profile-home/.gemini/config/config.json");
        std::fs::create_dir_all(config.parent().unwrap()).unwrap();
        let original = r#"{"gateway":{"customHeaders":{"X-Fixture":"original"}}}"#;
        std::fs::write(&config, original).unwrap();
        let error = launch_command(
            Path::new("Antigravity"),
            dir.path(),
            "https://example.test",
            key,
            "gemini-2.5-flash",
            &[],
        )
        .unwrap_err();
        assert_eq!(error, PROFILE_CONFLICT);
        assert_eq!(std::fs::read_to_string(config).unwrap(), original);
    }

    #[test]
    fn desktop_gateway_requires_the_verified_app_version_or_newer() {
        assert!(check_version("2.14.9").is_err());
        assert!(check_version("").is_err());
        assert!(check_version("2.15.0").is_ok());
        assert!(check_version("2.36.0").is_ok());
        assert!(check_version("2.36.0.0").is_ok());
        assert!(check_version("2.40.0").is_ok());
    }

    #[test]
    fn administrator_gateway_settings_block_the_ofox_key_handoff() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("admin_settings.json");
        assert!(check_gateway_settings(&path, MANAGED_GATEWAY).is_ok());
        std::fs::write(&path, r#"{"permissions":{"sandboxMode":"enabled"}}"#).unwrap();
        assert!(check_gateway_settings(&path, MANAGED_GATEWAY).is_ok());
        std::fs::write(&path, r#"{"gateway":{"url":"https://example.test"}}"#).unwrap();
        assert_eq!(
            check_gateway_settings(&path, MANAGED_GATEWAY).unwrap_err(),
            MANAGED_GATEWAY
        );
        std::fs::write(&path, "{").unwrap();
        assert!(check_gateway_settings(&path, MANAGED_GATEWAY).is_err());
    }
}
