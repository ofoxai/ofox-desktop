use super::{
    shown, Action, DesktopInstallation, Facts, Installation, UninstallPlan, UninstallSource,
};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Read},
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::process::Command;
use windows::Win32::{
    Foundation::HANDLE,
    Storage::FileSystem::{
        FileDispositionInfo, GetFileInformationByHandle, SetFileInformationByHandle,
        BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_INFO,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_SHARE_WRITE,
    },
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Removal {
    Appx {
        family: &'static str,
        package: Package,
        backup: Option<(PathBuf, PathBuf)>,
    },
    Registered {
        tool: &'static str,
        application: PathBuf,
        program: PathBuf,
        args: Vec<String>,
        elevate: bool,
    },
    Files(Vec<ProgramFile>),
    MiniMax {
        prefix: PathBuf,
        install: MiniMaxReceipt,
    },
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct Package {
    package_full_name: String,
    package_family_name: String,
    install_location: PathBuf,
}

fn system32(relative: &str) -> PathBuf {
    let root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|root| root.is_absolute())
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    root.join("System32").join(relative)
}

fn powershell(script: &str) -> Command {
    let mut command = Command::new(system32("WindowsPowerShell/v1.0/powershell.exe"));
    command
        .args(["-NoProfile", "-NonInteractive", "-Command"])
        .arg(format!(
            "[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false); {script}"
        ))
        // A parent running PowerShell 7 can pass module directories that
        // Windows PowerShell 5.1 cannot load. Use the system modules.
        .env("PSModulePath", system32("WindowsPowerShell/v1.0/Modules"))
        .creation_flags(CREATE_NO_WINDOW);
    command
}

fn app_family(tool: &str) -> Option<&'static str> {
    match tool {
        "chatgpt" => Some(super::super::chatgpt_updates::PACKAGE_FAMILY),
        "claude-desktop" => Some("Claude_pzs8sxrjxfjjc"),
        _ => None,
    }
}

async fn package(family: &str) -> Result<Option<Package>, String> {
    let name = family.split_once('_').ok_or("Invalid package family")?.0;
    let mut probe = powershell(
        r#"$ErrorActionPreference = 'Stop'
        $items = @(Get-AppxPackage -Name $env:OFOX_PACKAGE_NAME -PackageTypeFilter Main |
          Where-Object { $_.PackageFamilyName -ceq $env:OFOX_PACKAGE_FAMILY })
        if ($items.Count -gt 1) { throw 'Ambiguous application package' }
        if ($items.Count -eq 1) {
          $items[0] | Select-Object PackageFullName,PackageFamilyName,InstallLocation |
            ConvertTo-Json -Compress
        }"#,
    );
    probe
        .env("OFOX_PACKAGE_NAME", name)
        .env("OFOX_PACKAGE_FAMILY", family);
    let output = super::super::tool_update::bounded_output(probe).await?;
    if !output.status.success() {
        return Err("Could not identify the current user's application package".into());
    }
    if output.stdout.iter().all(u8::is_ascii_whitespace) {
        return Ok(None);
    }
    let package: Package = serde_json::from_slice(&output.stdout)
        .map_err(|_| "Invalid application package identity")?;
    if package.package_family_name != family
        || !package.install_location.is_absolute()
        || package.package_full_name.is_empty()
        || !package
            .package_full_name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-~".contains(&byte))
    {
        return Err("Invalid application package identity".into());
    }
    Ok(Some(package))
}

pub(super) async fn packaged_app(tool: &str) -> Result<Option<DesktopInstallation>, String> {
    let Some(family) = app_family(tool) else {
        return Ok(None);
    };
    Ok(package(family).await?.map(|package| DesktopInstallation {
        path: package.install_location,
        version: None,
        error: None,
    }))
}

fn same_path(left: &Path, right: &Path) -> bool {
    left.to_string_lossy()
        .replace('/', "\\")
        .eq_ignore_ascii_case(&right.to_string_lossy().replace('/', "\\"))
}

fn local_app_data() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

async fn running_under(directory: &Path) -> Result<bool, String> {
    let mut probe = powershell(
        r#"$ErrorActionPreference = 'Stop'
        $root = $env:OFOX_INSTALL_ROOT.TrimEnd([char]92, [char]47) + [char]92
        foreach ($process in Get-CimInstance Win32_Process) {
          if ($process.ExecutablePath -and $process.ExecutablePath.StartsWith(
              $root, [StringComparison]::OrdinalIgnoreCase)) {
            [Console]::Write('running')
            exit 0
          }
        }"#,
    );
    probe.env("OFOX_INSTALL_ROOT", directory);
    let output = super::super::tool_update::bounded_output(probe).await?;
    if !output.status.success() {
        return Err("Could not determine whether the application is running".into());
    }
    Ok(output.stdout == b"running")
}

struct DesktopInstaller {
    code: &'static str,
    program: &'static str,
    publisher: &'static [&'static str],
    args: &'static [&'static str],
    application_parent: &'static str,
}

fn desktop_installer(tool: &str) -> Option<DesktopInstaller> {
    match tool {
        "claude-desktop" => Some(DesktopInstaller {
            code: "AnthropicClaude",
            program: "Update.exe",
            publisher: &["Anthropic, PBC", "Anthropic PBC"],
            args: &["--uninstall", "-s"],
            application_parent: "AnthropicClaude",
        }),
        "workbuddy" => Some(DesktopInstaller {
            code: "BFD312E9-1019-4F57-9F44-F86246833B50",
            program: "Uninstall WorkBuddy.exe",
            publisher: &[
                "Tencent Technology (Shenzhen) Company Limited",
                "Tencent Technology (Shenzhen) Co., Ltd.",
                "Shenzhen Tencent Computer Systems Company Limited",
            ],
            args: &["/S"],
            application_parent: "WorkBuddy",
        }),
        "antigravity-app" => Some(DesktopInstaller {
            code: "121a0be4-63bd-531e-acf8-fc3924c7e984",
            program: "Uninstall Antigravity.exe",
            publisher: &["Google LLC"],
            args: &["/S"],
            application_parent: "Antigravity",
        }),
        _ => None,
    }
}

fn registration_program(command: &str) -> Option<&Path> {
    let command = command.trim();
    let program = if let Some(quoted) = command.strip_prefix('"') {
        quoted.split_once('"')?.0
    } else {
        command.split_ascii_whitespace().next()?
    };
    let program = Path::new(program);
    program.is_absolute().then_some(program)
}

fn registered_uninstaller(app: &Path, installer: &DesktopInstaller) -> Option<(PathBuf, bool)> {
    use winreg::{enums::*, RegKey};

    let parent = app.parent()?;
    // Squirrel keeps the active Claude executable in an app-<version> directory.
    let root = if installer.code == "AnthropicClaude" {
        if !parent.file_name()?.to_str()?.starts_with("app-") {
            return None;
        }
        parent.parent()?
    } else {
        parent
    };
    if !root
        .file_name()?
        .to_str()?
        .eq_ignore_ascii_case(installer.application_parent)
    {
        return None;
    }
    let program = root.join(installer.program);
    let real = safe_regular_path(&program)?;
    if !same_path(
        real.parent()?,
        &super::super::windows_tools::real_path(root).ok()?,
    ) {
        return None;
    }
    let registered = |key: &RegKey| {
        let codes = [installer.code.to_owned(), format!("{{{}}}", installer.code)];
        codes.iter().any(|code| {
            let subkey = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{code}");
            [KEY_WOW64_32KEY, KEY_WOW64_64KEY].into_iter().any(|view| {
                let Ok(entry) = key.open_subkey_with_flags(&subkey, KEY_QUERY_VALUE | view) else {
                    return false;
                };
                ["QuietUninstallString", "UninstallString"]
                    .iter()
                    .any(|field| {
                        entry
                            .get_value::<String, _>(*field)
                            .ok()
                            .as_deref()
                            .and_then(registration_program)
                            .and_then(safe_regular_path)
                            .is_some_and(|candidate| same_path(&candidate, &real))
                    })
            })
        })
    };
    let in_program_files = ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .any(|base| base.is_absolute() && super::within(root, &base));
    if in_program_files && registered(&RegKey::predef(HKEY_LOCAL_MACHINE)) {
        return Some((real, true));
    }
    registered(&RegKey::predef(HKEY_CURRENT_USER)).then_some((real, false))
}

async fn publisher(path: &Path, expected: &[&str]) -> Result<bool, String> {
    let mut probe = powershell(
        r#"$ErrorActionPreference = 'Stop'
        $signature = Get-AuthenticodeSignature -LiteralPath $env:OFOX_SIGNED_PROGRAM
        if ($signature.Status -eq 'Valid') {
          [Console]::Out.Write($signature.SignerCertificate.GetNameInfo('SimpleName', $false))
        }"#,
    );
    probe.env("OFOX_SIGNED_PROGRAM", path);
    let output = super::super::tool_update::bounded_output(probe).await?;
    if !output.status.success() {
        return Err("Could not verify the uninstall program's publisher".into());
    }
    let actual = String::from_utf8_lossy(&output.stdout);
    Ok(expected
        .iter()
        .any(|name| actual.trim().eq_ignore_ascii_case(name)))
}

pub(super) async fn desktop_plan(
    tool: &str,
    app: &DesktopInstallation,
    facts: &Facts,
) -> Result<Option<(UninstallPlan, bool)>, String> {
    if let Some(family) = app_family(tool) {
        if let Some(package) = package(family).await? {
            let running = running_under(&package.install_location).await?;
            let mut keeps = super::keeps_shown(facts);
            let data = local_app_data()
                .ok_or("Cannot locate Windows application data")?
                .join("Packages")
                .join(family);
            let backup = if super::super::tool_update::candidate_exists(&data)? {
                let directory = local_app_data()
                    .ok_or("Cannot locate the current user's application backup directory")?
                    .join("OfoxDesktop/uninstall-backups")
                    .join(family);
                if !directory.is_absolute()
                    || super::reaches_data(&directory, std::slice::from_ref(&data))
                {
                    return Err(
                        "Cannot locate a separate Windows application backup directory".into(),
                    );
                }
                keeps.push(shown(&directory, &facts.home));
                Some((data, directory))
            } else {
                None
            };
            return Ok(Some((
                UninstallPlan {
                    source: UninstallSource::App,
                    action: Action::Windows(Box::new(Removal::Appx {
                        family,
                        package,
                        backup,
                    })),
                    command: None,
                    removes: vec![family.into()],
                    keeps,
                },
                running,
            )));
        }
    }
    let tool = match tool {
        "claude-desktop" => "claude-desktop",
        "workbuddy" => "workbuddy",
        "antigravity-app" => "antigravity-app",
        _ => return Ok(None),
    };
    let Some(installer) = desktop_installer(tool) else {
        return Ok(None);
    };
    if !app.path.is_absolute()
        || (tool == "antigravity-app" && !super::antigravity_app_version(app.version.as_deref()))
        || super::reaches_data(&app.path, &facts.keeps)
    {
        return Ok(None);
    }
    let Some((program, elevate)) = registered_uninstaller(&app.path, &installer) else {
        return Ok(None);
    };
    if !publisher(&app.path, installer.publisher).await?
        || !publisher(&program, installer.publisher).await?
    {
        return Ok(None);
    }
    let running = running_under(program.parent().ok_or("Missing installation directory")?).await?;
    let args = installer
        .args
        .iter()
        .map(|arg| (*arg).to_owned())
        .collect::<Vec<_>>();
    Ok(Some((
        UninstallPlan {
            source: UninstallSource::App,
            command: Some(super::render_command(&program, &args)),
            action: Action::Windows(Box::new(Removal::Registered {
                tool,
                application: app.path.clone(),
                program,
                args,
                elevate,
            })),
            removes: vec![shown(&app.path, &facts.home)],
            keeps: super::keeps_shown(facts),
        },
        running,
    )))
}

fn no_reparse(path: &Path) -> bool {
    path.ancestors()
        .filter(|parent| !parent.as_os_str().is_empty())
        .all(|parent| {
            fs::symlink_metadata(parent)
                .is_ok_and(|entry| entry.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0)
        })
}

fn safe_regular_path(path: &Path) -> Option<PathBuf> {
    let canonical = super::super::windows_tools::real_path(path).ok()?;
    (canonical.is_file() && no_reparse(path)).then_some(canonical)
}

#[derive(PartialEq, Eq)]
enum BackupEntry {
    Directory,
    File(u64),
    Link(PathBuf),
}

fn backup_inventory(root: &Path) -> io::Result<BTreeMap<PathBuf, BackupEntry>> {
    if !root.is_dir() || !no_reparse(root) {
        return Err(io::Error::other("Invalid package data directory"));
    }
    let mut inventory = BTreeMap::new();
    let mut directories = vec![PathBuf::new()];
    while let Some(directory) = directories.pop() {
        for entry in fs::read_dir(root.join(&directory))? {
            let entry = entry?;
            let relative = directory.join(entry.file_name());
            let metadata = fs::symlink_metadata(entry.path())?;
            let data = if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
                BackupEntry::Link(fs::read_link(entry.path())?)
            } else if metadata.is_dir() {
                directories.push(relative.clone());
                BackupEntry::Directory
            } else if metadata.is_file() {
                BackupEntry::File(metadata.len())
            } else {
                return Err(io::Error::other("Unsupported package data entry"));
            };
            inventory.insert(relative, data);
        }
    }
    Ok(inventory)
}

async fn scan_backup(path: &Path) -> Result<BTreeMap<PathBuf, BackupEntry>, String> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || backup_inventory(&path))
        .await
        .map_err(|_| "Windows application data scan failed")?
        .map_err(|_| "Could not verify the Windows application data directory".into())
}

pub(super) async fn check_ready(action: &Removal) -> Result<(), String> {
    match action {
        Removal::Appx {
            backup: Some((source, _)),
            ..
        } => {
            scan_backup(source).await?;
        }
        Removal::MiniMax { prefix, install } => {
            if running_under(prefix).await?
                || minimax_receipt(prefix, prefix).as_ref() != Some(install)
            {
                return Err("Quit MiniMax Code and check the uninstall preview again".into());
            }
        }
        _ => {}
    }
    Ok(())
}

async fn restrict_backup(destination: &Path) -> Result<(), String> {
    let mut command = powershell(
        r#"$ErrorActionPreference = 'Stop'
        $directory = $env:OFOX_BACKUP_DIRECTORY
        $user = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
        $allowed = @(@($user, 'S-1-5-18') | Select-Object -Unique)
        $descriptor = 'D:P'
        foreach ($sid in $allowed) { $descriptor += ('(A;OICI;FA;;;' + $sid + ')') }
        $acl = [Security.AccessControl.DirectorySecurity]::new()
        $acl.SetSecurityDescriptorSddlForm($descriptor, [Security.AccessControl.AccessControlSections]::Access)
        [IO.Directory]::SetAccessControl($directory, $acl)
        $actual = [IO.Directory]::GetAccessControl($directory)
        $rules = @($actual.GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier]))
        if (!$actual.AreAccessRulesProtected -or $rules.Count -ne $allowed.Count -or
            @($rules | Where-Object {
                $_.IsInherited -or $_.IdentityReference.Value -notin $allowed
            }).Count -ne 0) {
            throw "Could not verify protected backup permissions (rules: $($rules.Count), protected: $($actual.AreAccessRulesProtected))"
        }"#,
    );
    command.env("OFOX_BACKUP_DIRECTORY", destination);
    let output = super::super::tool_update::bounded_output(command).await?;
    if !output.status.success() {
        let detail = super::present(&String::from_utf8_lossy(&output.stderr));
        return Err(format!(
            "Could not protect the Windows application data backup: {detail}"
        ));
    }
    Ok(())
}

async fn preserve_app_data(
    source: &Path,
    destination: &Path,
    log: &(dyn Fn(&str) + Sync),
    timeout: Duration,
) -> Result<(), String> {
    let entries = scan_backup(source).await?;
    let parent = destination
        .parent()
        .ok_or("Missing application backup directory")?;
    crate::config::create_private_dir_all(parent).map_err(|error| error.to_string())?;
    if !no_reparse(parent) {
        return Err("Windows application backup directory is unavailable".into());
    }
    fs::create_dir(destination).map_err(|error| error.to_string())?;
    restrict_backup(destination).await?;
    let mut copy = Command::new(system32("robocopy.exe"));
    copy.arg(source).arg(destination).args([
        "/E",
        "/SJ",
        "/SL",
        "/COPY:DAT",
        "/DCOPY:DAT",
        "/R:0",
        "/W:0",
        "/NFL",
        "/NDL",
        "/NP",
    ]);
    let status = super::super::tool_update::run_removal_process(copy, log, timeout).await?;
    if !matches!(status.code(), Some(0 | 1))
        || scan_backup(destination).await? != entries
        || scan_backup(source).await? != entries
    {
        return Err("Windows application data could not be backed up completely".into());
    }
    log(&format!(
        "Saved Windows application data at {}",
        destination.display()
    ));
    Ok(())
}

pub(super) async fn execute(
    action: &Removal,
    log: &(dyn Fn(&str) + Sync),
    timeout: Duration,
) -> Result<(), String> {
    match action {
        Removal::Appx {
            family,
            package: selected,
            backup,
        } => {
            if package(family).await?.as_ref() != Some(selected)
                || running_under(&selected.install_location).await?
            {
                return Err("The Windows application changed or is running".into());
            }
            let local = local_app_data().ok_or("Cannot locate Windows application data")?;
            let data = local.join("Packages").join(family);
            if let Some((source, directory)) = backup {
                if !same_path(source, &data) {
                    return Err("The Windows application data directory changed".into());
                }
                let destination = directory.join(uuid::Uuid::new_v4().to_string());
                if let Err(error) = preserve_app_data(source, &destination, log, timeout).await {
                    if no_reparse(&destination) {
                        let _ = fs::remove_dir_all(&destination);
                    }
                    return Err(error);
                }
            } else if super::super::tool_update::candidate_exists(&data)? {
                return Err(
                    "Windows application data appeared; open the uninstall preview again".into(),
                );
            }
            if running_under(&selected.install_location).await? {
                return Err("Quit the Windows application before uninstalling it".into());
            }
            let mut command = powershell(
                r#"$ErrorActionPreference = 'Stop'
                $items = @(Get-AppxPackage -PackageTypeFilter Main |
                  Where-Object { $_.PackageFamilyName -ceq $env:OFOX_PACKAGE_FAMILY })
                if ($items.Count -ne 1 -or $items[0].PackageFullName -cne $env:OFOX_PACKAGE_FULL) {
                  throw 'The registered application package changed'
                }
                Remove-AppxPackage -Package $items[0].PackageFullName -ErrorAction Stop"#,
            );
            command
                .env("OFOX_PACKAGE_FAMILY", family)
                .env("OFOX_PACKAGE_FULL", &selected.package_full_name);
            super::run_command(command, log, timeout).await
        }
        Removal::Registered {
            tool,
            application,
            program,
            args,
            elevate,
        } => {
            let installer = desktop_installer(tool).ok_or("Unknown Windows installer")?;
            let registered = registered_uninstaller(application, &installer);
            if !registered
                .is_some_and(|(path, machine)| same_path(&path, program) && machine == *elevate)
                || !publisher(application, installer.publisher).await?
                || !publisher(program, installer.publisher).await?
                || running_under(program.parent().ok_or("Missing installation directory")?).await?
            {
                return Err("The Windows installation changed or is running".into());
            }
            // NSIS starts a temporary worker and exits its first process. Wait
            // for the whole installer tree before the shared removal runner
            // drops its job and the caller probes the installed state again.
            let mut command = powershell(
                r#"$ErrorActionPreference = 'Stop'
                $options = @{
                    FilePath = $env:OFOX_UNINSTALL_PROGRAM
                    ArgumentList = $env:OFOX_UNINSTALL_ARGS
                    WorkingDirectory = [Environment]::SystemDirectory
                    Wait = $true
                    PassThru = $true
                }
                if ($env:OFOX_UNINSTALL_ELEVATED -eq '1') { $options.Verb = 'RunAs' }
                $result = Start-Process @options
                exit $result.ExitCode"#,
            );
            command
                .env("OFOX_UNINSTALL_PROGRAM", program)
                .env("OFOX_UNINSTALL_ARGS", args.join(" "))
                .env("OFOX_UNINSTALL_ELEVATED", if *elevate { "1" } else { "0" });
            super::run_command(command, log, timeout).await
        }
        Removal::Files(files) => remove_files(files, log),
        Removal::MiniMax { prefix, install } => remove_minimax(prefix, install, log).await,
    }
}

/// A captured Win32 file ID retains ownership across changes to PATH or metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProgramFile {
    path: PathBuf,
    identity: (u32, u64),
}

fn identity(file: &File) -> io::Result<(u32, u64)> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }
        .map_err(io::Error::other)?;
    if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 || !file.metadata()?.is_file() {
        return Err(io::Error::other(
            "The installation entry is not a regular file",
        ));
    }
    Ok((
        info.dwVolumeSerialNumber,
        (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
    ))
}

fn open_program(path: &Path, delete: bool) -> io::Result<File> {
    const READ_ATTRIBUTES: u32 = 0x80;
    OpenOptions::new()
        .access_mode(READ_ATTRIBUTES | if delete { DELETE.0 } else { 0 })
        .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE).0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)
}

impl ProgramFile {
    fn capture(path: PathBuf) -> Option<Self> {
        let path = safe_regular_path(&path)?;
        let identity = identity(&open_program(&path, false).ok()?).ok()?;
        Some(Self { path, identity })
    }
}

fn remove_files(files: &[ProgramFile], log: &(dyn Fn(&str) + Sync)) -> Result<(), String> {
    let opened = files
        .iter()
        .map(|entry| {
            if !no_reparse(&entry.path) {
                return Err("The installed executable moved".into());
            }
            let handle = open_program(&entry.path, true).map_err(|error| error.to_string())?;
            if identity(&handle).map_err(|error| error.to_string())? != entry.identity {
                return Err("The installed executable changed".into());
            }
            Ok(handle)
        })
        .collect::<Result<Vec<_>, String>>()?;
    for (entry, handle) in files.iter().zip(opened) {
        let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
        unsafe {
            SetFileInformationByHandle(
                HANDLE(handle.as_raw_handle()),
                FileDispositionInfo,
                (&disposition as *const FILE_DISPOSITION_INFO).cast(),
                std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
            )
        }
        .map_err(|error| format!("Could not remove {}: {error}", entry.path.display()))?;
        drop(handle);
        log(&format!("Removed {}", entry.path.display()));
    }
    Ok(())
}

fn regular_bytes(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let path = safe_regular_path(path)?;
    let mut bytes = Vec::new();
    let read = File::open(path)
        .ok()?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .ok()? as u64;
    (read <= limit).then_some(bytes)
}

fn json_bytes(bytes: &[u8]) -> Option<serde_json::Value> {
    serde_json::from_slice(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes)).ok()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MiniMaxReceipt {
    identity: (u32, u64),
    manifest: Vec<u8>,
    current: Vec<u8>,
}

fn minimax_receipt(prefix: &Path, expected_prefix: &Path) -> Option<MiniMaxReceipt> {
    if !no_reparse(prefix)
        || !super::holds_only(
            prefix,
            &[
                "install.json",
                "current",
                "releases",
                "runtime",
                "mcode.cmd",
                "mcode.ps1",
                "mcode-tools.cmd",
                "mcode-tools.ps1",
                ".mcode-active",
                ".mcode-update.lock",
            ],
        )
    {
        return None;
    }
    let bytes = regular_bytes(&prefix.join("install.json"), 65536)?;
    let receipt = json_bytes(&bytes)?;
    if receipt["product"] != "minimax-code"
        || receipt["updateOwner"] != "npm-prefix"
        || !super::idle_minimax_update(prefix)
        || receipt["schemaVersion"] != 2
        || receipt["layoutVersion"] != 2
        || receipt["currentFile"] != "current"
        || receipt["releasesDirectory"] != "releases"
        || receipt["packageManager"] != "npm"
        || receipt["packageName"] != "@minimax-ai/code"
        || !receipt["prefix"]
            .as_str()
            .is_some_and(|path| same_path(Path::new(path), expected_prefix))
    {
        return None;
    }
    let current = regular_bytes(&prefix.join("current"), 128)?;
    let active = std::str::from_utf8(current.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&current))
        .ok()?
        .trim();
    if active.is_empty()
        || active == "."
        || active == ".."
        || !active
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    {
        return None;
    }
    let manifest = prefix
        .join("releases")
        .join(active)
        .join("node_modules/@minimax-ai/code/package.json");
    let package = json_bytes(&regular_bytes(&manifest, 65536)?)?;
    if package["name"] != "@minimax-ai/code" {
        return None;
    }
    let install = ProgramFile::capture(prefix.join("install.json"))?;
    Some(MiniMaxReceipt {
        identity: install.identity,
        manifest: bytes,
        current,
    })
}

async fn remove_minimax(
    prefix: &Path,
    install: &MiniMaxReceipt,
    log: &(dyn Fn(&str) + Sync),
) -> Result<(), String> {
    if running_under(prefix).await? || minimax_receipt(prefix, prefix).as_ref() != Some(install) {
        return Err("Quit MiniMax Code and check the uninstall preview again".into());
    }
    let staged = prefix.with_file_name(format!(".ofox-uninstall-minimax-{}", uuid::Uuid::new_v4()));
    fs::rename(prefix, &staged)
        .map_err(|error| format!("Could not stage the MiniMax installation: {error}"))?;
    if minimax_receipt(&staged, prefix).as_ref() != Some(install) {
        let _ = fs::rename(&staged, prefix);
        return Err("The MiniMax installation changed".into());
    }
    fs::remove_dir_all(&staged)
        .map_err(|error| format!("Could not remove {}: {error}", staged.display()))?;
    log(&format!("Removed {}", prefix.display()));
    Ok(())
}

pub(super) fn hermes_installation(install: &Installation, home: &Path) -> bool {
    let Some(local) = local_app_data() else {
        return false;
    };
    let prefix = local.join("hermes");
    let bin = prefix.join("bin");
    let checkout = prefix.join("hermes-agent");
    let receipt = checkout.join(".hermes-bootstrap-complete");
    let receipt_verified = regular_bytes(&receipt, 65536)
        .and_then(|bytes| json_bytes(&bytes))
        .is_some_and(|receipt| {
            receipt["schemaVersion"] == 1
                && receipt["pinnedCommit"].as_str().is_some_and(|commit| {
                    commit.len() == 40 && commit.bytes().all(|char| char.is_ascii_hexdigit())
                })
        });
    prefix.is_absolute()
        && super::within(&prefix, home)
        && install.error.is_none()
        && ["hermes.exe", "hermes.cmd"].into_iter().any(|name| {
            same_path(&install.path, &bin.join(name))
                && same_path(&install.path, &install.real)
                && safe_regular_path(&install.path).is_some()
        })
        && receipt_verified
        && super::holds_only(
            &bin,
            &[
                "hermes.exe",
                "hermes.cmd",
                "hermes-acp.exe",
                "hermes-acp.cmd",
            ],
        )
        && safe_regular_path(&checkout.join("hermes_cli/uninstall.py")).is_some()
}

fn pe_executable(path: &Path) -> bool {
    let mut magic = [0; 2];
    File::open(path)
        .and_then(|mut file| file.read_exact(&mut magic))
        .is_ok()
        && magic == *b"MZ"
}

fn same_contents(left: &Path, right: &Path) -> io::Result<bool> {
    let left = File::open(left)?;
    let right = File::open(right)?;
    if left.metadata()?.len() != right.metadata()?.len() {
        return Ok(false);
    }
    let mut left = io::BufReader::new(left);
    let mut right = io::BufReader::new(right);
    loop {
        use io::BufRead;
        let a = left.fill_buf()?;
        let b = right.fill_buf()?;
        let count = a.len().min(b.len());
        if count == 0 {
            return Ok(a.is_empty() && b.is_empty());
        }
        if a[..count] != b[..count] {
            return Ok(false);
        }
        left.consume(count);
        right.consume(count);
    }
}

fn codex_standalone(install: &Installation, home: &Path) -> Option<PathBuf> {
    let releases = home.join(".codex/packages/standalone/releases");
    let bin = install.real.parent()?;
    let release = bin.parent()?;
    let active = local_app_data()?.join("Programs/OpenAI/Codex/bin/codex.exe");
    if !same_path(&install.path, &active)
        || !same_path(release.parent()?, &releases)
        || !same_path(&install.real, &release.join("bin/codex.exe"))
    {
        return None;
    }
    Some(install.real.clone())
}

fn aider_plan(install: &Installation, facts: &Facts, home: &Path) -> Option<UninstallPlan> {
    let local = local_app_data()?;
    let launcher = &install.path;
    let bin = launcher.parent()?;
    if !same_path(launcher, &home.join(".local/bin/aider.exe"))
        || super::reaches_data(launcher, &facts.keeps)
    {
        return None;
    }
    let roaming = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())?;
    let providers = [
        (
            "uv",
            roaming.join("uv/tools"),
            "uv-receipt.toml",
            "UV_TOOL_DIR",
            "UV_TOOL_BIN_DIR",
        ),
        (
            "uv",
            roaming.join("uv/data/tools"),
            "uv-receipt.toml",
            "UV_TOOL_DIR",
            "UV_TOOL_BIN_DIR",
        ),
        (
            "pipx",
            local.join("pipx/pipx/venvs"),
            "pipx_metadata.json",
            "PIPX_HOME",
            "PIPX_BIN_DIR",
        ),
    ];
    for (manager, store, receipt, store_env, bin_env) in providers {
        let venv = store.join("aider-chat");
        let entry = venv.join("Scripts/aider.exe");
        if super::reaches_data(&venv, &facts.keeps)
            || (manager == "uv" && !super::known_uv_tool_store(&store))
            || safe_regular_path(&venv.join(receipt)).is_none()
            || safe_regular_path(&entry).is_none()
        {
            continue;
        }
        let same_launcher = same_path(&install.real, &entry)
            || (safe_regular_path(launcher).is_some()
                && same_contents(launcher, &entry).unwrap_or(false));
        if !same_launcher {
            continue;
        }
        let program = super::super::windows_tools::find_tool(manager)?;
        let args = if manager == "uv" {
            vec!["tool".into(), "uninstall".into(), "aider-chat".into()]
        } else {
            vec!["uninstall".into(), "aider-chat".into()]
        };
        let root = if manager == "uv" {
            &store
        } else {
            store.parent()?
        };
        return Some(UninstallPlan {
            source: UninstallSource::Native,
            command: Some(super::render_command(&program, &args)),
            action: Action::Run {
                program,
                args,
                path: install.search_path.clone(),
                env: vec![
                    (store_env.into(), root.to_str()?.into()),
                    (bin_env.into(), bin.to_str()?.into()),
                ],
            },
            removes: vec![shown(&venv, &facts.home), shown(launcher, &facts.home)],
            keeps: super::keeps_shown(facts),
        });
    }
    None
}

pub(super) fn vendor_plan(
    tool: &str,
    install: &Installation,
    facts: &Facts,
) -> Option<UninstallPlan> {
    let home = super::super::windows_tools::real_path(&facts.home).ok()?;
    if install.error.is_some() {
        return None;
    }
    if tool == "aider" {
        return aider_plan(install, facts, &home);
    }
    if tool == "mcode" {
        let prefix = home.join(".minimax-code");
        let launchers = ["mcode.cmd", "mcode.ps1"];
        if !launchers.iter().any(|name| {
            let launcher = prefix.join(name);
            same_path(&install.path, &launcher)
                && same_path(&install.real, &launcher)
                && safe_regular_path(&launcher).is_some()
        }) || super::reaches_data(&prefix, &facts.keeps)
        {
            return None;
        }
        let install = minimax_receipt(&prefix, &prefix)?;
        return Some(UninstallPlan {
            source: UninstallSource::Native,
            removes: vec![shown(&prefix, &facts.home)],
            keeps: super::keeps_shown(facts),
            command: None,
            action: Action::Windows(Box::new(Removal::MiniMax { prefix, install })),
        });
    }
    let expected = match tool {
        "agy" => local_app_data()?.join("agy/bin/agy.exe"),
        "omp" => local_app_data()?.join("omp/omp.exe"),
        "kimi" => home.join(".kimi-code/bin/kimi.exe"),
        "grok" => home.join(".grok/bin/grok.exe"),
        "claude" => home.join(".local/bin/claude.exe"),
        "opencode" => home.join(".opencode/bin/opencode.exe"),
        "goose-cli" => home.join(".local/bin/goose.exe"),
        "codex" => codex_standalone(install, &home)?,
        _ => return None,
    };
    if (tool != "codex" && !same_path(&install.path, &expected))
        || !same_path(&install.real, &expected)
        || facts.keeps.iter().any(|keep| {
            if (tool == "kimi" && same_path(keep, &home.join(".kimi-code")))
                || (tool == "grok" && same_path(keep, &home.join(".grok")))
                || (tool == "codex" && same_path(keep, &home.join(".codex")))
            {
                false
            } else {
                super::reaches_data(&expected, std::slice::from_ref(keep))
            }
        })
    {
        return None;
    }
    let file = ProgramFile::capture(expected)?;
    if !pe_executable(&file.path) {
        return None;
    }
    let mut files = vec![file];
    if tool == "grok" {
        let bin = files[0].path.parent()?;
        let aliases = ["agent.exe", "gork.exe"]
            .into_iter()
            .filter_map(|name| {
                let alias = ProgramFile::capture(bin.join(name))?;
                (alias.identity != files[0].identity
                    && same_contents(&files[0].path, &alias.path).ok()?
                    && !facts.keeps.iter().any(|keep| {
                        !same_path(keep, &home.join(".grok"))
                            && super::reaches_data(&alias.path, std::slice::from_ref(keep))
                    }))
                .then_some(alias)
            })
            .collect::<Vec<_>>();
        files.extend(aliases);
    }
    let removes = files
        .iter()
        .map(|file| shown(&file.path, &facts.home))
        .collect();
    Some(UninstallPlan {
        source: UninstallSource::Native,
        removes,
        keeps: super::keeps_shown(facts),
        command: None,
        action: Action::Windows(Box::new(Removal::Files(files))),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registration_requires_an_absolute_executable_and_ignores_arguments() {
        assert_eq!(
            registration_program(r#""C:\Users\有 空格\Update.exe" --uninstall -s"#),
            Some(Path::new(r"C:\Users\有 空格\Update.exe"))
        );
        assert!(registration_program("Update.exe --uninstall").is_none());
        assert!(registration_program(r#""C:\Programs\Update.exe"#).is_none());
        assert!(same_path(
            Path::new(r"C:\Users\name/Programs/Grok.exe"),
            Path::new(r"c:\users\name\Programs\grok.exe")
        ));
    }

    #[test]
    fn checked_removal_preserves_other_files_and_rejects_replaced_programs() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("agent.exe");
        let data = root.path().join("other.json");
        fs::write(&path, b"MZ program").unwrap();
        fs::write(&data, b"settings").unwrap();
        let file = ProgramFile::capture(path.clone()).unwrap();
        fs::rename(&path, root.path().join("old.exe")).unwrap();
        fs::write(&path, b"MZ replacement").unwrap();
        assert!(remove_files(&[file], &|_| {}).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"MZ replacement");

        let file = ProgramFile::capture(path.clone()).unwrap();
        remove_files(&[file], &|_| {}).unwrap();
        assert!(!path.exists());
        assert_eq!(fs::read(&data).unwrap(), b"settings");
    }

    #[tokio::test]
    async fn backs_up_package_data_with_the_current_user_and_system_as_readers() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("package");
        let destination = root.path().join("private/保存");
        fs::create_dir_all(source.join("LocalState")).unwrap();
        fs::write(source.join("LocalState/session.json"), b"session").unwrap();
        preserve_app_data(&source, &destination, &|_| {}, Duration::from_secs(30))
            .await
            .unwrap();
        assert_eq!(
            fs::read(destination.join("LocalState/session.json")).unwrap(),
            b"session"
        );
        let mut probe = powershell(
            r#"$ErrorActionPreference = 'Stop'
            $acl = [IO.Directory]::GetAccessControl($env:OFOX_BACKUP_DIRECTORY)
            $owner = [Security.Principal.WindowsIdentity]::GetCurrent().User
            $rules = @($acl.GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier]))
            $allowed = @(@($owner.Value, 'S-1-5-18') | Select-Object -Unique)
            if (!$acl.AreAccessRulesProtected -or $rules.Count -ne $allowed.Count -or
                @($rules | Where-Object {
                    $_.IsInherited -or $_.IdentityReference.Value -notin $allowed
                }).Count -ne 0) {
              throw 'Backup ACL is not restricted'
            }"#,
        );
        probe.env("OFOX_BACKUP_DIRECTORY", &destination);
        let output = super::super::super::tool_update::bounded_output(probe)
            .await
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        // The same Windows PowerShell process also needs the system security
        // module to verify registered EXE uninstallers.
        assert!(
            !publisher(&source.join("LocalState/session.json"), &["Test publisher"])
                .await
                .unwrap()
        );
    }

    #[test]
    fn minimax_receipt_rejects_a_changed_release_and_unrecognized_data() {
        let root = tempfile::tempdir().unwrap();
        let prefix = root.path().join(".minimax-code");
        let manifest = prefix.join("releases/0.8.2/node_modules/@minimax-ai/code/package.json");
        fs::create_dir_all(manifest.parent().unwrap()).unwrap();
        fs::write(manifest, br#"{"name":"@minimax-ai/code"}"#).unwrap();
        let receipt = serde_json::json!({
            "schemaVersion": 2, "layoutVersion": 2, "releasesDirectory": "releases",
            "currentFile": "current", "product": "minimax-code", "packageManager": "npm",
            "packageName": "@minimax-ai/code", "prefix": &prefix, "updateOwner": "npm-prefix"
        });
        fs::write(prefix.join("install.json"), receipt.to_string()).unwrap();
        fs::write(prefix.join("current"), b"0.8.2").unwrap();
        assert!(minimax_receipt(&prefix, &prefix).is_some());
        fs::write(prefix.join("current"), b"../").unwrap();
        assert!(minimax_receipt(&prefix, &prefix).is_none());
        fs::write(prefix.join("current"), b"0.8.2").unwrap();
        fs::write(prefix.join("user-settings.json"), b"settings").unwrap();
        assert!(minimax_receipt(&prefix, &prefix).is_none());
    }
}
