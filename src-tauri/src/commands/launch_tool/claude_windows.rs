use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

const APPS_FOLDER: &str = "shell:AppsFolder\\";
const PACKAGED_UNKNOWN: &str = "Cannot inspect Windows Start apps";
const UNPACKAGED_UNKNOWN: &str = "Cannot inspect the Claude Desktop EXE installation";

pub(super) type Target = (PathBuf, Option<String>);

#[cfg(windows)]
const PACKAGED_SCRIPT: &str = r#"
    $ErrorActionPreference = 'Stop'
    $app = Get-StartApps | Where-Object { $_.Name -eq 'Claude' -and $_.AppID -like '*!*' } | Select-Object -First 1
    if ($app) {
        $family = ($app.AppID -split '!')[0]
        $version = ''
        try {
            $pkg = Get-AppxPackage | Where-Object PackageFamilyName -eq $family | Select-Object -First 1
            if ($pkg) { $version = [string]$pkg.Version }
        } catch {
            # The Start entry still identifies an installed app if version lookup fails.
        }
        [Console]::Out.WriteLine(('{0}{1}{2}' -f $app.AppID,[char]9,$version))
    }
"#;

#[cfg(windows)]
fn powershell(script: &str) -> tokio::process::Command {
    let mut command = tokio::process::Command::new("powershell.exe");
    command
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(0x08000000);
    command
}

#[cfg(windows)]
pub(super) async fn target() -> Result<Option<Target>, String> {
    let packaged = packaged_target_from_output(
        crate::commands::tool_update::bounded_output(powershell(PACKAGED_SCRIPT)).await,
    );
    let local_app_data = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| crate::config::get_home_dir().join("AppData").join("Local"));
    tokio::task::spawn_blocking(move || resolve_target(packaged, &local_app_data))
        .await
        .map_err(|_| UNPACKAGED_UNKNOWN.to_owned())?
        .map_err(str::to_owned)
}

#[cfg(windows)]
fn packaged_target_from_output(
    output: Result<std::process::Output, String>,
) -> Result<Option<Target>, &'static str> {
    let output = output.map_err(|_| PACKAGED_UNKNOWN)?;
    if !output.status.success() {
        return Err(PACKAGED_UNKNOWN);
    }
    parse_packaged_target(&output.stdout)
}

fn parse_packaged_target(stdout: &[u8]) -> Result<Option<Target>, &'static str> {
    let row = std::str::from_utf8(stdout)
        .map_err(|_| PACKAGED_UNKNOWN)?
        .trim_end_matches(['\r', '\n']);
    if row.is_empty() {
        return Ok(None);
    }
    let (app_id, version) = row.split_once('\t').ok_or(PACKAGED_UNKNOWN)?;
    let (family, app) = app_id.split_once('!').ok_or(PACKAGED_UNKNOWN)?;
    if ![family, app].into_iter().all(|part| {
        !part.is_empty()
            && part
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
    }) || !version.bytes().all(|c| c.is_ascii_digit() || c == b'.')
    {
        return Err(PACKAGED_UNKNOWN);
    }
    Ok(Some((
        PathBuf::from(format!("{APPS_FOLDER}{app_id}")),
        (!version.is_empty()).then(|| version.to_owned()),
    )))
}

pub(super) fn resolve_target(
    packaged: Result<Option<Target>, &'static str>,
    local_app_data: &Path,
) -> Result<Option<Target>, &'static str> {
    if matches!(packaged, Ok(Some(_))) {
        return packaged;
    }
    match unpackaged_target(local_app_data) {
        Ok(None) => packaged,
        found_or_error => found_or_error,
    }
}

fn unpackaged_target(local_app_data: &Path) -> Result<Option<Target>, &'static str> {
    let install = local_app_data.join("AnthropicClaude");
    match install.metadata() {
        Ok(metadata) if metadata.is_dir() => {}
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        _ => return Err(UNPACKAGED_UNKNOWN),
    }
    let entries = fs::read_dir(install).map_err(|_| UNPACKAGED_UNKNOWN)?;
    let mut latest: Option<(Vec<u64>, PathBuf, String)> = None;
    let mut incomplete = false;
    for entry in entries {
        let Ok(entry) = entry else {
            incomplete = true;
            continue;
        };
        let name = entry.file_name();
        let Some(version_label) = name.to_str().and_then(|name| name.strip_prefix("app-")) else {
            continue;
        };
        let Ok(version) = version_label
            .split('.')
            .map(str::parse)
            .collect::<Result<Vec<u64>, _>>()
        else {
            continue;
        };
        let exe = entry.path().join("claude.exe");
        match exe.metadata() {
            Ok(metadata)
                if metadata.is_file()
                    && latest
                        .as_ref()
                        .is_none_or(|(current, _, _)| &version > current) =>
            {
                latest = Some((version, exe, version_label.to_owned()));
            }
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(_) => incomplete = true,
        }
    }
    match latest {
        Some((_, exe, version)) => Ok(Some((exe, Some(version)))),
        None if incomplete => Err(UNPACKAGED_UNKNOWN),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP_ID: &str = "Anthropic.Claude_fixture!Claude";

    #[test]
    fn claude_windows_falls_back_to_the_newest_exe_when_msix_query_fails() {
        let local = tempfile::Builder::new()
            .prefix("ofox 应用数据 ")
            .tempdir()
            .unwrap();
        let install = local.path().join("AnthropicClaude");
        for version in ["1.9.2", "1.10.0"] {
            let dir = install.join(format!("app-{version}"));
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("claude.exe"), b"fixture, never executed").unwrap();
        }
        fs::create_dir_all(install.join("app-2.0.0").join("claude.exe")).unwrap();
        let newest = install.join("app-1.10.0").join("claude.exe");
        for packaged in [Ok(None), Err(PACKAGED_UNKNOWN)] {
            assert_eq!(
                resolve_target(packaged, local.path()),
                Ok(Some((newest.clone(), Some("1.10.0".into()))))
            );
        }
        let packaged = parse_packaged_target(format!("{APP_ID}\t3.0.0.0\r\n").as_bytes());
        assert_eq!(
            resolve_target(packaged, local.path()).unwrap(),
            Some((
                PathBuf::from(format!("{APPS_FOLDER}{APP_ID}")),
                Some("3.0.0.0".into())
            ))
        );
    }

    #[test]
    fn claude_windows_preserves_absence_vs_unknown() {
        let local = tempfile::tempdir().unwrap();
        assert_eq!(resolve_target(Ok(None), local.path()), Ok(None));
        assert_eq!(
            resolve_target(Err(PACKAGED_UNKNOWN), local.path()),
            Err(PACKAGED_UNKNOWN)
        );
        fs::write(
            local.path().join("AnthropicClaude"),
            b"not an install directory",
        )
        .unwrap();
        assert_eq!(
            resolve_target(Ok(None), local.path()),
            Err(UNPACKAGED_UNKNOWN)
        );
    }

    #[test]
    fn claude_windows_parses_a_single_packaged_record_with_optional_version() {
        assert_eq!(parse_packaged_target(b""), Ok(None));
        assert_eq!(
            parse_packaged_target(format!("{APP_ID}\t\r\n").as_bytes()),
            Ok(Some((
                PathBuf::from(format!("{APPS_FOLDER}{APP_ID}")),
                None
            )))
        );
        for malformed in [
            "powershell warning",
            "Claude!app\tMajor Minor Build",
            "Claude!app\t1.0\nsecond row",
        ] {
            assert_eq!(
                parse_packaged_target(malformed.as_bytes()),
                Err(PACKAGED_UNKNOWN)
            );
        }
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn claude_windows_powershell_writes_scalar_version_or_keeps_start_entry() {
        const START: &str = r#"function Get-StartApps {
            [pscustomobject]@{Name='Claude';AppID='Anthropic.Claude_fixture!Claude'}
        }"#;
        for (appx_body, expected_version) in [
            ("[pscustomobject]@{PackageFamilyName='Anthropic.Claude_fixture';Version=[version]'1.2.3.4'}", Some("1.2.3.4".to_owned())),
            ("throw 'fixture package inventory failure'", None),
        ] {
            let script = format!("{START}\nfunction Get-AppxPackage {{ {appx_body} }}\n{PACKAGED_SCRIPT}");
            let output = crate::commands::tool_update::bounded_output(powershell(&script)).await;
            assert_eq!(
                packaged_target_from_output(output),
                Ok(Some((PathBuf::from(format!("{APPS_FOLDER}{APP_ID}")), expected_version)))
            );
        }
    }
}
