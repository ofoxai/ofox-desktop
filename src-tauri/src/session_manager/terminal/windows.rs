use base64::{engine::general_purpose::STANDARD, Engine as _};
use std::path::Path;

fn encoded_resume(
    executable: &Path,
    args: &[String],
    cwd: &str,
    pi_dir: Option<&str>,
) -> Result<String, String> {
    let executable = executable
        .to_str()
        .ok_or("The session executable path is not valid Unicode")?;
    // The only text cmd.exe sees comes from quoted, single-pass environment
    // expansion. Embedded quotes and control characters cannot be represented.
    if std::iter::once(executable)
        .chain(args.iter().map(String::as_str))
        .any(|value| value.chars().any(|c| c == '"' || c.is_control()))
    {
        return Err("A session argument cannot be passed to the Windows terminal".into());
    }
    let request = serde_json::json!({
        "executable": executable,
        "arguments": args,
        "cwd": cwd,
        "piDir": pi_dir,
    });
    let request = STANDARD.encode(request.to_string());
    let script = format!("$data = '{request}'\n{RESUME_SCRIPT}");
    Ok(STANDARD.encode(
        script
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>(),
    ))
}

const RESUME_SCRIPT: &str = r#"
$request = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($data)) | ConvertFrom-Json
Set-Location -LiteralPath $request.cwd -ErrorAction Stop
if ($null -ne $request.piDir) {
    $env:PI_CODING_AGENT_DIR = $request.piDir
}
$agentArgs = @($request.arguments)
if ([IO.Path]::GetExtension($request.executable) -ieq '.cmd') {
    $start = New-Object System.Diagnostics.ProcessStartInfo
    $start.FileName = [IO.Path]::Combine([Environment]::SystemDirectory, 'cmd.exe')
    $start.WorkingDirectory = $PWD.ProviderPath
    $start.UseShellExecute = $false
    $start.EnvironmentVariables['OFOX_RESUME_EXE'] = $request.executable
    $words = @('"%OFOX_RESUME_EXE%"')
    for ($i = 0; $i -lt $agentArgs.Count; $i++) {
        $name = "OFOX_RESUME_ARG_$i"
        $start.EnvironmentVariables[$name] = $agentArgs[$i]
        $words += '"' + '%' + $name + '%"'
    }
    $start.Arguments = '/D /V:OFF /S /C "' + ($words -join ' ') + '"'
    $process = [Diagnostics.Process]::Start($start)
    $process.WaitForExit()
    $process.Dispose()
} else {
    & $request.executable @agentArgs
}
"#;

#[cfg(windows)]
pub(super) fn launch(
    preferred: Option<&str>,
    args: &[String],
    cwd: &str,
    pi_dir: Option<&str>,
) -> Result<(), String> {
    use crate::commands::windows_tools;
    use std::{os::windows::process::CommandExt, path::PathBuf, process::Command};

    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
    let (bin, args) = args.split_first().ok_or("Resume command is empty")?;
    let executable = windows_tools::find_tool(bin)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| format!("{bin} was not found on Windows"))?;
    use std::path::{Component, Prefix};
    if executable
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd"))
        && matches!(
            Path::new(cwd).components().next(),
            Some(Component::Prefix(prefix))
                if matches!(prefix.kind(), Prefix::UNC(..) | Prefix::VerbatimUNC(..))
        )
    {
        // cmd.exe falls back to the system directory when started in a UNC
        // folder. The UI can offer the command to run in a mapped drive.
        return Err("Windows command shims need a local or mapped project drive".into());
    }
    let script = encoded_resume(&executable, args, cwd, pi_dir)?;
    let system_dir = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or("Cannot locate the Windows system directory")?
        .join("System32");
    let powershell = system_dir.join(r"WindowsPowerShell\v1.0\powershell.exe");
    if !powershell.is_file() {
        return Err("Windows PowerShell is unavailable".into());
    }
    let path = std::env::join_paths(
        powershell
            .parent()
            .into_iter()
            .map(Path::to_path_buf)
            .chain(std::env::split_paths(&windows_tools::effective_path())),
    )
    .map_err(|_| "Cannot prepare the Windows terminal PATH")?;
    let shell_args = ["-NoLogo", "-NoProfile", "-EncodedCommand", &script];
    let spawn = |command: &mut Command| {
        command
            .current_dir(&system_dir)
            .env("PATH", &path)
            .creation_flags(CREATE_NEW_CONSOLE)
            .spawn()
            .map(|_| ())
    };
    let preferred_result = match preferred {
        Some("powershell") => spawn(Command::new(&powershell).arg("-NoExit").args(shell_args)).ok(),
        Some("wt") => windows_tools::find_tool("wt")
            .filter(|program| program.is_absolute())
            .and_then(|program| {
                spawn(
                    Command::new(program)
                        .arg("new-tab")
                        .arg(&powershell)
                        .arg("-NoExit")
                        .args(shell_args),
                )
                .ok()
            }),
        _ => None,
    };
    if preferred_result.is_some() {
        return Ok(());
    }
    spawn(
        Command::new(system_dir.join("cmd.exe"))
            .args(["/D", "/K", "powershell.exe"])
            .args(shell_args),
    )
    .map_err(|err| format!("Could not open the Windows terminal: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resume_paths_and_arguments_are_encoded_as_data() {
        let executable = Path::new(r"C:\Program Files\npm\pi.cmd");
        let arg = r"C:\测试\%VAR% ! ^ & ’ session.jsonl";
        let cwd = r"\\server\share\项目 [1]";
        let encoded = encoded_resume(executable, &[arg.into()], cwd, Some("C:\\pi")).unwrap();
        let bytes = STANDARD.decode(encoded).unwrap();
        let script = String::from_utf16(
            &bytes
                .chunks_exact(2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .collect::<Vec<_>>(),
        )
        .unwrap();
        assert!(!script.contains(arg));
        let (data, template) = script.split_once('\n').unwrap();
        assert_eq!(template, RESUME_SCRIPT);
        let data = data
            .strip_prefix("$data = '")
            .and_then(|s| s.strip_suffix('\''))
            .unwrap();
        let data: serde_json::Value =
            serde_json::from_slice(&STANDARD.decode(data).unwrap()).unwrap();
        assert_eq!(data["executable"], executable.to_str().unwrap());
        assert_eq!(data["arguments"][0], arg);
        assert_eq!(data["cwd"], cwd);
        assert_eq!(data["piDir"], "C:\\pi");
    }

    #[test]
    fn resume_rejects_unrepresentable_batch_arguments() {
        for arg in ["a\"b", "a\nb", "a\0b"] {
            assert!(encoded_resume(Path::new("pi.cmd"), &[arg.into()], "C:\\work", None).is_err());
        }
    }

    #[cfg(windows)]
    #[test]
    fn resume_runs_an_installed_cmd_shim_with_literal_arguments_and_project() {
        let temp = tempfile::tempdir().unwrap();
        let project = temp.path().join("project [1] ' %PATH% !");
        std::fs::create_dir(&project).unwrap();
        let shim = temp.path().join("fixture %PATH%.cmd");
        // The child only reports its received values. Both fixture paths and
        // the environment stay isolated from any installed Agent.
        std::fs::write(
            &shim,
            concat!(
                "@echo off\r\n",
                "setlocal DisableDelayedExpansion\r\n",
                // Capture the shim's directory before the reporter initializes
                // its own PowerShell provider location.
                "set \"CD=\"\r\n",
                "set \"OFOX_TEST_CWD=%CD%\"\r\n",
                "set \"OFOX_TEST_ARG=%~1\"\r\n",
                r#"powershell.exe -NoProfile -Command "[Console]::OutputEncoding=[Text.Encoding]::UTF8; [Console]::WriteLine($env:OFOX_TEST_CWD); [Console]::WriteLine($env:OFOX_TEST_ARG); [Console]::WriteLine($env:PI_CODING_AGENT_DIR)""#,
                "\r\n",
            ),
        )
        .unwrap();
        let session = r"C:\sessions\模型 %PATH% ! ^ & ’.jsonl";
        let pi_dir = temp.path().join("Pi ' settings");
        let project = project.to_str().unwrap();
        let pi_dir = pi_dir.to_str().unwrap();
        let payload = encoded_resume(&shim, &[session.into()], project, Some(pi_dir)).unwrap();
        let result = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-EncodedCommand", &payload])
            .output()
            .unwrap();
        assert!(result.status.success(), "{:?}", result.stderr);
        let stdout = String::from_utf8(result.stdout).unwrap();
        let mut lines = stdout.lines();
        let actual_dir = Path::new(lines.next().expect("shim working directory"));
        assert!(
            actual_dir.is_absolute(),
            "unexpected directory: {actual_dir:?}"
        );
        assert_eq!(
            actual_dir.canonicalize().unwrap(),
            Path::new(project).canonicalize().unwrap()
        );
        assert_eq!(lines.collect::<Vec<_>>(), [session, pi_dir]);
    }
}
