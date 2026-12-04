use super::{files, scope::Scope};
use crate::{
    app_config::BindableTool, commands::tool_update, services::ofox_bind::status::BindingStatus,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::path::Path;

pub fn folder_metadata(scope: &Scope, folder: &Path, outside: bool) -> Value {
    let mut metadata = Map::new();
    for name in [
        ".nvmrc",
        ".node-version",
        "mise.toml",
        ".tool-versions",
        "package.json",
    ] {
        let path = folder.join(name);
        if !path.exists() {
            continue;
        }
        let value = match files::read(scope, &path, outside) {
            Ok(text) if name == "package.json" => match serde_json::from_str::<Value>(&text) {
                Ok(value) => {
                    json!({"engines":value.get("engines"),"volta":value.get("volta"),"packageManager":value.get("packageManager")})
                }
                Err(_) => json!({"error":"assistant_file_unreadable"}),
            },
            Ok(text) => json!(text),
            Err(code) => json!({"error":code}),
        };
        metadata.insert(name.into(), value);
    }
    Value::Object(metadata)
}

/// macOS asks before an app's child process may open Documents, Desktop,
/// Downloads or iCloud Drive; until the user answers, a probe there hangs.
fn permission_hint(folder: &Path, home: &Path, error: &str) -> Option<&'static str> {
    let protected = [
        "Documents",
        "Desktop",
        "Downloads",
        "Library/Mobile Documents",
    ]
    .iter()
    .any(|dir| folder.starts_with(home.join(dir)));
    (cfg!(target_os = "macos") && protected && error.contains("timed out")).then_some(
        "macOS may be asking whether Ofox Desktop can access this folder. Ask the user to click Allow in the system dialog, then check again; this is not a fault of the tool.",
    )
}

pub async fn probe(tool: BindableTool, folder: &Path, home: &Path) -> Value {
    let mut result = probe_once(tool, folder, home).await;
    if let Some(hint) = result["error"]
        .as_str()
        .and_then(|error| permission_hint(folder, home, error))
    {
        result["hint"] = json!(hint);
    }
    result
}

async fn probe_once(tool: BindableTool, folder: &Path, home: &Path) -> Value {
    let name = tool.as_str();
    let desktop = match tool {
        BindableTool::ClaudeDesktop => Some(crate::commands::claude_desktop_target().await),
        BindableTool::WorkBuddy => Some(
            crate::commands::find_workbuddy_app()
                .await
                .map(|app| app.map(|app| (app.path, app.version))),
        ),
        _ => None,
    };
    if let Some(desktop) = desktop {
        return match desktop {
            Ok(Some((path, version))) => {
                json!({"tool":name,"installed":true,"path":path,"version":version,"verified":version.is_some()})
            }
            Ok(None) => json!({"tool":name,"installed":false,"verified":false}),
            Err(_) => {
                json!({"tool":name,"installed":null,"verified":false,"error":"assistant_local_unavailable"})
            }
        };
    }
    match tool_update::probe_executable_in(name, folder).await {
        Ok(install) => {
            let node_manager =
                crate::commands::node_requirement::node_manager(&install.path, &install.real);
            #[cfg(unix)]
            let launcher = {
                let path = crate::commands::node_launcher::launcher_dir(home).join(name);
                let target = crate::commands::node_launcher::launcher_target(&path, home);
                json!({"path":path,"exists":path.exists(),"managed":target.is_some(),"stale":target.as_ref().is_some_and(|t|!t.exists())})
            };
            #[cfg(not(unix))]
            let launcher = {
                let _ = home;
                json!({"supported":false})
            };
            json!({"tool":name,"folder":folder,"installed":true,"path":install.path,"realPath":install.real,"version":install.version,"verified":install.error.is_none()&&!install.version.is_empty(),"error":install.error.map(crate::redact::scrub_error),"nodeManager":node_manager,"launcher":launcher})
        }
        Err(tool_update::ProbeError::NotFound) => {
            json!({"tool":name,"folder":folder,"installed":false,"verified":false})
        }
        Err(tool_update::ProbeError::Failed(error)) => {
            json!({"tool":name,"folder":folder,"installed":null,"verified":false,"error":crate::redact::scrub(&error)})
        }
    }
}

/// Persist only the diagnosis, without the live paths, file excerpts, or credentials.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalDiagnostic {
    pub tool: BindableTool,
    pub checked_at: i64,
    pub installed: Option<bool>,
    #[serde(default, deserialize_with = "read_diagnostic_version")]
    pub version: Option<String>,
    pub binding: BindingStatus,
    pub changed_count: usize,
    pub missing_count: usize,
    pub claude_profile: Option<ClaudeProfile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeProfile {
    pub mode: ClaudeMode,
    pub active_profile: ClaudeProfileSelection,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ClaudeMode {
    ThirdParty,
    Other,
    Unset,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ClaudeProfileSelection {
    Ofox,
    Other,
    Unset,
}

fn diagnostic_version(text: &str) -> Option<String> {
    for token in text.split_ascii_whitespace() {
        let token = token.trim_end_matches('.').trim_start_matches('v');
        let (core, qualifier) = token.split_once('-').unwrap_or((token, ""));
        let segments = core.split('.').collect::<Vec<_>>();
        if !(2..=4).contains(&segments.len())
            || !segments.iter().all(|part| {
                (1..=6).contains(&part.len()) && part.bytes().all(|c| c.is_ascii_digit())
            })
        {
            continue;
        }
        let valid_qualifier = ["rc", "beta", "alpha"].iter().any(|prefix| {
            qualifier.strip_prefix(prefix).is_some_and(|tail| {
                tail.is_empty()
                    || tail.strip_prefix('.').is_some_and(|number| {
                        (1..=4).contains(&number.len())
                            && number.bytes().all(|c| c.is_ascii_digit())
                    })
            })
        });
        return if valid_qualifier {
            Some(token.to_owned())
        } else {
            Some(core.to_owned())
        };
    }
    None
}

fn read_diagnostic_version<'de, D>(input: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<String>::deserialize(input)?
        .as_deref()
        .and_then(diagnostic_version))
}

impl LocalDiagnostic {
    pub(in crate::services::assistant) fn from_observations(
        tool: BindableTool,
        checked_at: i64,
        installation: &Value,
        binding: &Value,
    ) -> Self {
        let count = |key: &str| binding[key].as_array().map_or(0, Vec::len);
        let version = installation["version"]
            .as_str()
            .and_then(diagnostic_version);
        Self {
            tool,
            checked_at,
            installed: installation["installed"].as_bool(),
            version,
            binding: serde_json::from_value(binding["status"].clone())
                .unwrap_or(BindingStatus::Unknown),
            changed_count: count("modifiedFields"),
            missing_count: count("missingFiles"),
            claude_profile: serde_json::from_value(binding["claudeProfile"].clone()).ok(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn diagnostic_history_contains_status_and_counts_without_paths_or_credentials() {
        let report = LocalDiagnostic::from_observations(
            BindableTool::ClaudeDesktop,
            1,
            &json!({"installed":true,"version":"6.28899.6","path":"/private/local"}),
            &json!({
                "status":"credentialUnverified",
                "message":"test-opaque-secret",
                "modifiedFields":["/private/local · inferenceGatewayApiKey"],
                "missingFiles":[],
                "claudeProfile":{"mode":"thirdParty","activeProfile":"ofox"}
            }),
        );
        let value = serde_json::to_value(report).unwrap();
        assert_eq!(value["version"], "6.28899.6");
        assert_eq!(value["binding"], "credentialUnverified");
        assert_eq!(value["changedCount"], 1);
        assert!(!value.to_string().contains("/private"));
        assert!(!value.to_string().contains("test-opaque-secret"));
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn a_probe_timeout_in_a_protected_folder_points_at_the_macos_permission_prompt() {
        let home = Path::new("/Users/me");
        let timeout = "Active executable failed its version check: Version probe timed out";
        assert!(permission_hint(&home.join("Documents/奖学金"), home, timeout).is_some());
        assert!(permission_hint(&home.join("Library/Mobile Documents/x"), home, timeout).is_some());
        assert!(permission_hint(&home.join("code/app"), home, timeout).is_none());
        assert!(permission_hint(&home.join("Desktop"), home, "not found").is_none());
    }
    #[test]
    fn metadata_limits_package_fields_and_scrubs_credentials() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("project");
        std::fs::create_dir(&folder).unwrap();
        let scope = Scope::new(dir.path().into(), vec![folder.clone()], vec![]).unwrap();
        std::fs::write(folder.join(".nvmrc"), "18.20.0").unwrap();
        std::fs::write(folder.join("package.json"),r#"{"engines":{"node":">=22"},"volta":{"node":"22.16.0"},"scripts":{"evil":"never execute"}}"#).unwrap();
        let result = folder_metadata(&scope, &folder, false);
        assert_eq!(result[".nvmrc"], "18.20.0");
        assert_eq!(result["package.json"]["volta"]["node"], "22.16.0");
        assert!(result["package.json"].get("scripts").is_none());
        assert_eq!(
            folder_metadata(
                &Scope::new(dir.path().into(), vec![], vec![]).unwrap(),
                &folder,
                false
            )[".nvmrc"]["error"],
            "assistant_path_denied"
        );
    }
}
