//! Windows 一键安装 CLI：在一个可见的 PowerShell 窗口里跑厂商的安装器或 npm，
//! 对齐 macOS 在 Terminal 里跑安装脚本。
//!
//! Ported from magpie (https://github.com/yetone/magpie) internal/agent/install.go
//! — MIT License, Copyright (c) 2026 yetone.
//!
//! 有官方安装器的用官方的（Claude、Codex、Hermes，不需要 Node）；其余走 npm，
//! 没有 npm 时先用 winget 装 Node.js LTS，再从注册表重读 PATH（安装器写进注册表，
//! 当前窗口看不到），最后用 `npm.cmd`（`npm.ps1` 会被默认执行策略拦下）。
//! 中国大陆网络（区域 ofox.io）下官方安装器的下载源不稳定，Claude/Codex 也改走
//! npm，并对这条命令指定 npmmirror。

/// 国内 npm 镜像，只用于这一条安装命令，不写进用户的 `.npmrc`。
const NPM_MIRROR: &str = "https://registry.npmmirror.com";

/// winget 对"已经装过"返回的退出码（APPINSTALLER_CLI_ERROR_PACKAGE_ALREADY_INSTALLED）。
const WINGET_ALREADY_INSTALLED: i64 = -1978335189;

/// 安装前的环境：网络区域、有没有 npm、有没有 winget。
#[derive(Clone, Copy, Debug)]
pub(crate) struct InstallHost {
    pub mainland: bool,
    pub node_here: bool,
    pub winget_here: bool,
}

/// 各 CLI 在 npm 上的包。
fn npm_package(tool: &str) -> Option<&'static str> {
    super::tool_update::npm_package(tool)
}

/// `tool` 的安装脚本（在一个独立的 PowerShell 5.1 进程里运行）。
#[cfg(test)]
fn install_script(tool: &str, host: InstallHost) -> Result<String, String> {
    install_script_with(tool, host, None)
}

/// 同上；`upgrade` 时先把 Node.js 升级到工具要求的版本（用户在 Ofox 里同意过）。
pub(crate) fn install_script_with(
    tool: &str,
    host: InstallHost,
    upgrade: Option<&super::node_requirement::NodeUpgrade>,
) -> Result<String, String> {
    let body = match tool {
        "claude" if !host.mainland => verified_installer(
            "https://downloads.claude.ai/claude-code-releases/bootstrap.ps1",
            "cd17c6b555f761d60373659824bf805e1510538226e4c7028e19d7494937a333",
            "",
        ),
        "codex" if !host.mainland => {
            let script = verified_installer(
                "https://releases.openai.com/codex/install.ps1",
                "1a0fedbf69ff4dc63d8e34d688afc8b7de67c3003ed9ea9783495fc8c08835bd",
                "",
            );
            format!("$env:CODEX_NON_INTERACTIVE = '1'\n{script}")
        }
        "grok" => verified_installer(
            "https://x.ai/cli/install.ps1",
            "a0d2b28e1d7b2156177a78f913485728d56234585f620cf0f8c72c4dc39190a4",
            "",
        ),
        "mcode" => verified_installer(
            "https://filecdn.minimax.chat/public/install.ps1",
            "96508631f5874b0ab1519c8a6a463ebc0a80833698346a549c2e03f538680236",
            "",
        ),
        "omp" => verified_installer(
            "https://raw.githubusercontent.com/can1357/oh-my-pi/5ce928e04655d6f912bb479c0a612fe44bcd773a/scripts/install.ps1",
            "281b867223c71e2a572c3be40965f3d7f73a4f880bb5ea1ea33897bb70d89bd6",
            " -Binary",
        ),
        "hermes" => {
            let script = verified_installer(
                "https://hermes-agent.nousresearch.com/install.ps1",
                "37f27f41828ace2a52e586257adaa33975772bb5c89020ed700980e304327331",
                " -NonInteractive -SkipBrowser",
            );
            // In script-block mode Hermes reports failure via the global exit
            // code rather than exiting the caller's PowerShell process.
            format!("$global:LASTEXITCODE = 0\n{script}if ($global:LASTEXITCODE -ne 0) {{ exit $global:LASTEXITCODE }}\n")
        }
        other => {
            let package = npm_package(other).ok_or_else(|| format!("不支持的工具: {other}"))?;
            npm_install(package, host)?
        }
    };
    Ok(format!(
        concat!(
            "$ErrorActionPreference = 'Stop'\n",
            "$ProgressPreference = 'SilentlyContinue'\n",
            "[Net.ServicePointManager]::SecurityProtocol = ",
            "[Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12\n",
            "{upgrade}{body}",
        ),
        upgrade = upgrade.map(node_upgrade_prelude).unwrap_or_default(),
        body = body
    ))
}

// The URLs are final HTTPS destinations. Disable redirects on .NET Framework
// and verify the raw response before any decoding or PowerShell evaluation.
fn verified_installer(url: &str, digest: &str, flags: &str) -> String {
    format!(
        r#"Add-Type -AssemblyName System.Net.Http
$handler = [Net.Http.HttpClientHandler]::new()
$handler.AllowAutoRedirect = $false
$client = [Net.Http.HttpClient]::new($handler)
try {{
    $client.MaxResponseContentBufferSize = 2097152
    $bytes = $client.GetByteArrayAsync('{url}').GetAwaiter().GetResult()
}} finally {{
    $client.Dispose()
}}
$sha = [Security.Cryptography.SHA256]::Create()
try {{
    $actual = [BitConverter]::ToString($sha.ComputeHash($bytes)).Replace('-', '')
}} finally {{
    $sha.Dispose()
}}
if ($actual -ne '{digest}') {{
    throw 'INSTALLER_INTEGRITY_CHECK_FAILED'
}}
$source = [Text.UTF8Encoding]::new($false, $true).GetString($bytes).TrimStart([char]0xfeff)
& ([scriptblock]::Create($source)){flags}
"#
    )
}

/// 升级 Node.js，再确认版本真的够了；不够就带着原因停下，不去装注定失败的工具。
fn node_upgrade_prelude(upgrade: &super::node_requirement::NodeUpgrade) -> String {
    let below = upgrade
        .below
        .map(|major| format!(" -or $nodeVersion.Major -ge {major}"))
        .unwrap_or_default();
    format!(
        concat!(
            "{command}\n",
            "$nodeVersion = [version]((node.exe --version).Trim().TrimStart('v'))\n",
            "if ($nodeVersion -lt [version]'{minimum}'{below}) {{ ",
            "throw \"升级后 Node.js 是 $nodeVersion，仍不满足要求（至少 {minimum}）。可以手动处理：{manual}\" }}\n",
        ),
        command = upgrade.command,
        minimum = upgrade.minimum,
        below = below,
        manual = upgrade.manual.replace('"', "'"),
    )
}

/// `npm.cmd install -g <package>@latest`；没有 npm 时先用 winget 装 Node.js LTS。
fn npm_install(package: &str, host: InstallHost) -> Result<String, String> {
    let mut script = String::new();
    if !host.node_here {
        if !host.winget_here {
            return Err(
                "没有找到 Node.js（npm），这台电脑也没有 winget，无法自动安装。请先从 https://nodejs.org 安装 Node.js LTS，再重试。"
                    .into(),
            );
        }
        script.push_str(&format!(
            concat!(
                "winget install -e --id OpenJS.NodeJS.LTS --accept-source-agreements --accept-package-agreements\n",
                "if ($LASTEXITCODE -ne 0 -and $LASTEXITCODE -ne {already}) {{ throw \"winget 安装 Node.js 失败（退出码 $LASTEXITCODE）\" }}\n",
                "$env:Path = [Environment]::GetEnvironmentVariable('Path','Machine') + ';' + [Environment]::GetEnvironmentVariable('Path','User')\n",
            ),
            already = WINGET_ALREADY_INSTALLED
        ));
    }
    let registry = if host.mainland {
        format!(" --registry={NPM_MIRROR}")
    } else {
        String::new()
    };
    script.push_str(&format!(
        concat!(
            "npm.cmd install -g {package}@latest{registry}\n",
            "if ($LASTEXITCODE -ne 0) {{ throw \"npm 安装 {package} 失败（退出码 $LASTEXITCODE）\" }}\n",
        ),
        package = package,
        registry = registry
    ));
    Ok(script)
}

/// 安装脚本出错时把原因写进 `error_file`，退出码 1；正常结束退出码 0。
/// 安装窗口是独立进程，Ofox 读不到它的输出，失败原因只能这样带回来。
pub(crate) fn guarded_script(script: &str, error_file: &str) -> String {
    format!(
        concat!(
            "try {{\n{script}}} catch {{\n",
            "  $message = $_.Exception.Message\n",
            "  Set-Content -LiteralPath {error_file} -Value $message -Encoding UTF8\n",
            "  if ($message -eq 'INSTALLER_INTEGRITY_CHECK_FAILED') {{ $message = '安装脚本校验失败，已停止安装。请检查 Ofox Desktop 是否有更新。' }}\n",
            "  Write-Host \"错误: $message\" -ForegroundColor Red\n",
            "  exit 1\n",
            "}}\n",
            "exit 0\n",
        ),
        script = script,
        error_file = ps_quote(error_file),
    )
}

/// PowerShell 单引号字符串：`'` 写成 `''`。
pub(crate) fn ps_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// 外层脚本：在独立进程里跑安装脚本（厂商脚本里的 `exit` 只会结束那个进程），
/// 把退出码写进 `done` 文件（先写临时文件再改名，读的一方不会读到半截），
/// 成功几秒后自动关窗，失败等用户按回车再关。
pub(crate) fn wrapper_script(inner: &str, done: &str, label: &str) -> String {
    let title = ps_quote(&format!("Ofox Desktop - 安装 {label}"));
    let done_tmp = ps_quote(&format!("{done}.tmp"));
    format!(
        concat!(
            "$Host.UI.RawUI.WindowTitle = {title}\n",
            "Write-Host {starting}\n",
            "& \"$PSHOME\\powershell.exe\" -NoLogo -NoProfile -ExecutionPolicy Bypass -File {inner}\n",
            "$code = $LASTEXITCODE\n",
            "if ($null -eq $code) {{ $code = 1 }}\n",
            "Set-Content -LiteralPath {done_tmp} -Value $code -Encoding ASCII\n",
            "Move-Item -LiteralPath {done_tmp} -Destination {done} -Force\n",
            "if ($code -eq 0) {{\n",
            "  Write-Host {finished}\n",
            "  Start-Sleep -Seconds 5\n",
            "}} else {{\n",
            "  Write-Host \"[ofox] 安装失败（退出码 $code），按回车关闭窗口\" -ForegroundColor Red\n",
            "  [void](Read-Host)\n",
            "}}\n",
            "Remove-Item -LiteralPath (Split-Path -Parent $PSCommandPath) -Recurse -Force -ErrorAction SilentlyContinue\n",
        ),
        title = title,
        starting = ps_quote(&format!("[ofox] 正在安装 {label} …")),
        inner = ps_quote(inner),
        done_tmp = done_tmp,
        done = ps_quote(done),
        finished = ps_quote("[ofox] 安装完成，窗口 5 秒后关闭"),
    )
}

#[cfg(target_os = "windows")]
mod runner {
    use super::{guarded_script, install_script_with, wrapper_script, InstallHost};
    use crate::commands::node_requirement::NodeUpgrade;
    use crate::commands::windows_tools::{effective_path, find_tool};
    use serde_json::json;
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};
    use tauri::{AppHandle, Emitter};

    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
    const TIMEOUT: Duration = Duration::from_secs(15 * 60);
    const POLL: Duration = Duration::from_secs(2);
    const STEPS: u32 = 2;

    fn emit_line(app: &AppHandle, tool: &str, line: &str) {
        let _ = app.emit(
            "install-tool-log",
            json!({ "tool": tool, "stream": "stdout", "line": line }),
        );
    }

    /// 与 `useToolInstall` 解析的 `ofox-install-progress` 行同格式。
    fn emit_progress(app: &AppHandle, tool: &str, step: u32, name: &str, elapsed: Option<u64>) {
        let mut progress = json!({
            "type": "ofox-install-progress",
            "step": step,
            "total": STEPS,
            "name": name,
            "phase": if elapsed.is_some() { "waiting" } else { "start" },
        });
        if let Some(elapsed) = elapsed {
            progress["elapsed"] = json!(elapsed);
            progress["timeout"] = json!(TIMEOUT.as_secs());
        }
        emit_line(app, tool, &progress.to_string());
    }

    fn host() -> InstallHost {
        let program_files_npm = std::env::var_os("ProgramFiles")
            .map(|dir| PathBuf::from(dir).join("nodejs").join("npm.cmd"))
            .is_some_and(|npm| npm.is_file());
        InstallHost {
            mainland: crate::ofox_apex::current_apex() == "ofox.io",
            node_here: find_tool("npm").is_some() || program_files_npm,
            winget_here: find_tool("winget").is_some(),
        }
    }

    /// PowerShell 5.1 按系统代码页读没有 BOM 的脚本，中文会乱码。
    fn write_with_bom(path: &Path, text: &str) -> Result<(), String> {
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(text.as_bytes());
        std::fs::write(path, bytes).map_err(|e| format!("写入安装脚本失败: {e}"))
    }

    fn read_text(path: &Path) -> Option<String> {
        let text = std::fs::read_to_string(path).ok()?;
        let text = text.trim_start_matches('\u{feff}').trim();
        (!text.is_empty()).then(|| text.to_string())
    }

    /// 在可见的 PowerShell 窗口里安装 `tool`，返回退出码：0 表示装完后找得到 CLI。
    /// 失败原因以 `错误: …` 行发给前端（`useToolInstall` 据此展示）。
    pub(crate) async fn install_cli(
        app: &AppHandle,
        tool: &str,
        label: &str,
        proxy_env: Vec<(String, String)>,
        node_upgrade: Option<NodeUpgrade>,
    ) -> i32 {
        match run(app, tool, label, proxy_env, node_upgrade).await {
            Ok(()) => 0,
            Err(message) => {
                emit_line(app, tool, &format!("错误: {message}"));
                1
            }
        }
    }

    async fn run(
        app: &AppHandle,
        tool: &str,
        label: &str,
        proxy_env: Vec<(String, String)>,
        node_upgrade: Option<NodeUpgrade>,
    ) -> Result<(), String> {
        let script = install_script_with(tool, host(), node_upgrade.as_ref())?;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or_default();
        let dir = std::env::temp_dir().join(format!("ofox-install-{tool}-{stamp}"));
        std::fs::create_dir_all(&dir).map_err(|e| format!("创建安装目录失败: {e}"))?;
        let inner = dir.join("inner.ps1");
        let error_file = dir.join("error.txt");
        let done = dir.join("done");
        let wrapper = dir.join("wrapper.ps1");
        write_with_bom(
            &inner,
            &guarded_script(&script, &error_file.to_string_lossy()),
        )?;
        write_with_bom(
            &wrapper,
            &wrapper_script(&inner.to_string_lossy(), &done.to_string_lossy(), label),
        )?;

        let step = format!("安装 {label}");
        emit_progress(app, tool, 1, &step, None);
        let mut child = std::process::Command::new("powershell.exe")
            .args([
                "-NoLogo",
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(&wrapper)
            .env("PATH", effective_path())
            .envs(proxy_env)
            .creation_flags(CREATE_NEW_CONSOLE)
            .spawn()
            .map_err(|e| format!("打开安装窗口失败: {e}"))?;

        let started = Instant::now();
        let finished = loop {
            tokio::time::sleep(POLL).await;
            if let Some(code) = read_text(&done) {
                break Some(code);
            }
            match child.try_wait() {
                // Without a done file the window was closed before the installer finished.
                Ok(Some(_)) => break read_text(&done),
                Ok(None) => {}
                Err(e) => return Err(format!("安装窗口状态未知: {e}")),
            }
            if started.elapsed() > TIMEOUT {
                return Err("安装超过 15 分钟仍未结束，请查看安装窗口".into());
            }
            emit_progress(app, tool, 1, &step, Some(started.elapsed().as_secs()));
        };

        emit_progress(app, tool, 2, "检查安装结果", None);
        // A CLI left over from an earlier installation cannot prove that the
        // current bootstrap passed its integrity check or even finished.
        if finished.as_deref() != Some("0") {
            return Err(read_text(&error_file).unwrap_or_else(|| match finished {
                Some(code) => format!("安装器已结束（退出码 {code}）"),
                None => "安装窗口已关闭，安装没有完成".into(),
            }));
        }
        let additional =
            crate::commands::install_tool::ADDITIONAL_CLI_INSTALL_TOOLS.contains(&tool);
        let ready = if additional {
            crate::commands::install_tool::installed_cli_ready(tool).await
        } else {
            find_tool(tool).is_some()
        };
        if ready {
            return Ok(());
        }
        Err(if additional {
            crate::commands::install_tool::CLI_VERSION_CHECK_FAILED.into()
        } else {
            format!("安装器已结束，但没有找到 {label}")
        })
    }
}

#[cfg(target_os = "windows")]
pub(crate) use runner::install_cli;

#[cfg(test)]
mod tests {
    use super::*;

    const ABROAD: InstallHost = InstallHost {
        mainland: false,
        node_here: true,
        winget_here: true,
    };

    #[test]
    fn all_vendor_installers_require_their_pinned_bytes_before_execution() {
        for tool in ["claude", "codex", "hermes", "grok", "mcode", "omp"] {
            let script = install_script(tool, ABROAD).unwrap();
            assert!(
                !script.contains("irm ") && !script.contains("iex"),
                "{tool}"
            );
            assert!(script.contains("AllowAutoRedirect = $false"), "{tool}");
            assert!(script.contains("GetByteArrayAsync('https://"), "{tool}");
            let hash = script.find("ComputeHash($bytes)").unwrap();
            let guard = script.find("if ($actual -ne '").unwrap();
            let expected = &script[guard + "if ($actual -ne '".len()..];
            assert_eq!(expected.find('\''), Some(64), "{tool}");
            assert!(expected[..64].bytes().all(|b| b.is_ascii_hexdigit()));
            let decode = script
                .find("::new($false, $true).GetString($bytes)")
                .unwrap();
            let execute = script.find("[scriptblock]::Create($source)").unwrap();
            assert!(hash < guard && guard < decode && decode < execute, "{tool}");
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn powershell_accepts_only_verified_bytes_offline() {
        use sha2::{Digest, Sha256};
        // Exercise the actual verification block with synthetic bytes. No
        // downloads, new files, vendor scripts or changes to tool settings.
        let source = "Write-Output validated-fixture";
        for valid in [true, false] {
            let expected = if valid { source } else { "other" };
            let digest = format!("{:x}", Sha256::digest(expected.as_bytes()));
            let script = verified_installer("https://example.invalid", &digest, "");
            let (_, check) = script.split_once("$sha = ").unwrap();
            let command = format!(
                "$ErrorActionPreference = 'Stop'\n$bytes = [Text.Encoding]::UTF8.GetBytes('{source}')\n$sha = {check}"
            );
            let output = std::process::Command::new("powershell.exe")
                .args([
                    "-NoLogo",
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    &command,
                ])
                .output()
                .unwrap();
            assert_eq!(output.status.success(), valid);
            assert_eq!(
                String::from_utf8_lossy(&output.stdout).contains("validated-fixture"),
                valid
            );
            if !valid {
                assert!(String::from_utf8_lossy(&output.stderr)
                    .contains("INSTALLER_INTEGRITY_CHECK_FAILED"));
            }
        }
    }

    #[test]
    fn claude_and_codex_use_their_official_installers_abroad() {
        let claude = install_script("claude", ABROAD).unwrap();
        assert!(
            claude.contains("https://downloads.claude.ai/claude-code-releases/bootstrap.ps1"),
            "{claude}"
        );
        assert!(!claude.contains("npm"), "{claude}");
        let codex = install_script("codex", ABROAD).unwrap();
        assert!(
            codex.contains("$env:CODEX_NON_INTERACTIVE = '1'"),
            "{codex}"
        );
        assert!(codex.contains("https://releases.openai.com/codex/install.ps1"));
    }

    #[test]
    fn claude_and_codex_install_from_the_npm_mirror_in_mainland_china() {
        let host = InstallHost {
            mainland: true,
            ..ABROAD
        };
        let claude = install_script("claude", host).unwrap();
        assert!(
            claude.contains(
                "npm.cmd install -g @anthropic-ai/claude-code@latest --registry=https://registry.npmmirror.com"
            ),
            "{claude}"
        );
        assert!(!claude.contains("bootstrap.ps1"));
        let codex = install_script("codex", host).unwrap();
        assert!(codex.contains("npm.cmd install -g @openai/codex@latest --registry="));
    }

    #[test]
    fn hermes_runs_its_installer_without_prompts() {
        let hermes = install_script("hermes", ABROAD).unwrap();
        assert!(hermes.contains("if ($global:LASTEXITCODE -ne 0)"));
        assert!(
            hermes.contains("& ([scriptblock]::Create($source)) -NonInteractive -SkipBrowser"),
            "{hermes}"
        );
    }

    #[test]
    fn npm_tools_install_with_npm_cmd_and_check_its_exit_code() {
        let gemini = install_script("gemini", ABROAD).unwrap();
        assert!(
            gemini.contains("npm.cmd install -g @google/gemini-cli@latest\n"),
            "{gemini}"
        );
        assert!(gemini.contains("if ($LASTEXITCODE -ne 0)"));
        assert!(!gemini.contains("winget"));
        assert!(!gemini.contains("--registry"));
    }

    #[test]
    fn pi_and_dsh_install_from_the_official_npm_packages_in_both_regions() {
        for (tool, package) in [
            ("pi", "@earendil-works/pi-coding-agent"),
            ("dsh", "@deepseek-ai/dsh"),
        ] {
            for mainland in [false, true] {
                let script = install_script(tool, InstallHost { mainland, ..ABROAD }).unwrap();
                assert!(script.contains(&format!("npm.cmd install -g {package}@latest")));
                assert!(script.contains("if ($LASTEXITCODE -ne 0)"));
                assert_eq!(
                    script.contains("--registry=https://registry.npmmirror.com"),
                    mainland
                );
            }
        }
    }

    #[test]
    fn extra_cli_installers_use_their_vendor_routes_in_both_regions() {
        for (tool, route) in [
            ("grok", "https://x.ai/cli/install.ps1"),
            ("mcode", "https://filecdn.minimax.chat/public/install.ps1"),
            ("omp", "https://raw.githubusercontent.com/can1357/oh-my-pi/"),
            ("kimi", "npm.cmd install -g @moonshot-ai/kimi-code@latest"),
            ("copilot", "npm.cmd install -g @github/copilot@latest"),
        ] {
            for mainland in [false, true] {
                let script = install_script(tool, InstallHost { mainland, ..ABROAD }).unwrap();
                assert!(script.contains(route), "{tool}: {script}");
                if tool == "omp" {
                    assert!(script.contains("::Create($source)) -Binary"));
                }
            }
        }
    }

    #[test]
    fn npm_tools_install_node_with_winget_first_when_npm_is_missing() {
        let host = InstallHost {
            node_here: false,
            ..ABROAD
        };
        let script = install_script("openclaw", host).unwrap();
        let winget = script
            .find("winget install -e --id OpenJS.NodeJS.LTS --accept-source-agreements --accept-package-agreements")
            .expect("winget step");
        let refresh = script
            .find("[Environment]::GetEnvironmentVariable('Path','Machine')")
            .expect("PATH refresh");
        let npm = script
            .find("npm.cmd install -g openclaw@latest")
            .expect("npm step");
        assert!(winget < refresh && refresh < npm, "{script}");
        assert!(
            script.contains("-1978335189"),
            "winget's already-installed code is success"
        );
    }

    #[test]
    fn npm_tools_without_npm_or_winget_ask_for_node() {
        let host = InstallHost {
            node_here: false,
            winget_here: false,
            ..ABROAD
        };
        let error = install_script("opencode", host).unwrap_err();
        assert!(error.contains("Node.js"), "{error}");
        assert!(
            install_script("claude", host).is_ok(),
            "Claude's installer needs no Node"
        );
    }

    #[test]
    fn every_script_stops_on_errors_and_unknown_tools_are_refused() {
        for tool in [
            "claude", "codex", "hermes", "gemini", "opencode", "openclaw",
        ] {
            let script = install_script(tool, ABROAD).unwrap();
            assert!(
                script.starts_with("$ErrorActionPreference = 'Stop'\n"),
                "{tool}"
            );
            assert!(script.contains("Tls12"), "{tool}");
        }
        assert!(install_script("chatgpt", ABROAD).is_err());
    }

    #[test]
    fn an_agreed_node_upgrade_runs_and_is_checked_before_the_install() {
        let upgrade = crate::commands::node_requirement::NodeUpgrade {
            command: "winget install -e --id OpenJS.NodeJS.LTS".into(),
            minimum: semver::Version::new(24, 16, 0),
            below: Some(25),
            manual: "从 \"nodejs.org\" 安装".into(),
        };
        let script = install_script_with("openclaw", ABROAD, Some(&upgrade)).unwrap();
        let upgrade_at = script
            .find("winget install -e --id OpenJS.NodeJS.LTS")
            .unwrap();
        let check_at = script
            .find("[version]'24.16.0' -or $nodeVersion.Major -ge 25")
            .unwrap();
        let npm_at = script.find("npm.cmd install -g openclaw@latest").unwrap();
        assert!(upgrade_at < check_at && check_at < npm_at, "{script}");
        assert!(script.starts_with("$ErrorActionPreference = 'Stop'"));
        // The manual hint sits inside a double-quoted PowerShell string.
        assert!(script.contains("从 'nodejs.org' 安装"));
        assert_eq!(
            install_script("openclaw", ABROAD).unwrap(),
            install_script_with("openclaw", ABROAD, None).unwrap()
        );
    }

    #[test]
    fn guarded_script_records_why_an_install_failed() {
        let guarded = guarded_script("npm.cmd install -g x\n", r"C:\Temp\t\error.txt");
        assert!(
            guarded.starts_with("try {\nnpm.cmd install -g x\n} catch {"),
            "{guarded}"
        );
        assert!(guarded.contains(r"Set-Content -LiteralPath 'C:\Temp\t\error.txt' -Value $message"));
        assert!(guarded.contains("exit 1"));
        assert!(guarded.ends_with("exit 0\n"));
    }

    #[test]
    fn ps_quote_doubles_single_quotes() {
        assert_eq!(
            ps_quote(r"C:\Users\O'Brien\x.ps1"),
            r"'C:\Users\O''Brien\x.ps1'"
        );
    }

    #[test]
    fn wrapper_runs_the_installer_in_its_own_process_and_reports_its_exit_code() {
        let wrapper = wrapper_script(
            r"C:\Temp\in st\inner.ps1",
            r"C:\Temp\in st\done",
            "Claude Code",
        );
        assert!(
            wrapper.contains(r"-ExecutionPolicy Bypass -File 'C:\Temp\in st\inner.ps1'"),
            "{wrapper}"
        );
        assert!(wrapper.contains("$code = $LASTEXITCODE"));
        assert!(wrapper.contains(r"Move-Item -LiteralPath 'C:\Temp\in st\done.tmp' -Destination 'C:\Temp\in st\done' -Force"));
        assert!(wrapper.contains("Read-Host"), "failures wait for the user");
        assert!(
            wrapper.ends_with("Remove-Item -LiteralPath (Split-Path -Parent $PSCommandPath) -Recurse -Force -ErrorAction SilentlyContinue\n"),
            "{wrapper}"
        );
        assert!(wrapper.contains("Claude Code"));
    }
}
