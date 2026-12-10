use super::{
    shown, Action, DesktopInstallation, ExecutableRemoval, Facts, Installation, UninstallPlan,
    UninstallSource, UpdatePlan,
};
use std::{
    fs::{self, File},
    io::Read,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

const MANAGED_COPILOT: &str = "copilot-managed";
const MCODE_PACKAGE: &str = "@minimax-ai/code";

pub(super) fn is_managed_copilot(tool: &str) -> bool {
    tool == MANAGED_COPILOT
}

pub(super) async fn detect_app(tool: &str) -> Result<Option<DesktopInstallation>, String> {
    let (name, bundle_id) = match tool {
        "claude-desktop" => ("Claude.app", "com.anthropic.claudefordesktop"),
        "antigravity-app" => ("Antigravity.app", "com.google.antigravity"),
        _ => return Err("Unknown macOS desktop application".into()),
    };
    let home = crate::config::get_home_dir();
    let candidates = [
        home.join("Applications").join(name),
        Path::new("/Applications").join(name),
    ];
    super::super::tool_update::detect_macos_apps(&candidates, bundle_id).await
}

/// The installer prefix is separate from MiniMax's provider configuration and sessions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MiniMaxInstallation {
    pub(crate) prefix: PathBuf,
    identity: (u64, u64),
    receipt: String,
    current: String,
    pub(crate) launchers: Vec<ExecutableRemoval>,
}

impl MiniMaxInstallation {
    pub(super) fn unchanged(&self) -> bool {
        super::idle_minimax_update(&self.prefix)
            && directory_identity(&self.prefix) == Some(self.identity)
            && regular_text(&self.prefix.join("install.json"), 65536).as_deref()
                == Some(self.receipt.as_str())
            && regular_text(&self.prefix.join("current"), 128).as_deref()
                == Some(self.current.as_str())
    }
}

pub(super) fn directory_identity(path: &Path) -> Option<(u64, u64)> {
    let metadata = fs::symlink_metadata(path).ok()?;
    metadata
        .is_dir()
        .then_some((metadata.dev(), metadata.ino()))
}

fn regular_text(path: &Path, max_bytes: u64) -> Option<String> {
    if !fs::symlink_metadata(path).ok()?.is_file() || path.canonicalize().ok()? != path {
        return None;
    }
    let mut text = String::new();
    let file = File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let size = file.take(max_bytes + 1).read_to_string(&mut text).ok()? as u64;
    (size <= max_bytes).then_some(text)
}

fn home_launcher(path: &Path, prefix: &Path, tool: &str) -> Option<ExecutableRemoval> {
    let target = prefix.join("bin").join(tool);
    if let Some(launcher) = ExecutableRemoval::launcher(path.to_path_buf(), &target) {
        return Some(launcher);
    }
    let text = regular_text(path, 4096)?;
    let expected = format!("#!/bin/sh\nexec \"$HOME/.minimax-code/bin/{tool}\" \"$@\"");
    if text.trim_end() != expected {
        return None;
    }
    ExecutableRemoval::new(path.to_path_buf(), false)
}

fn minimax(install: &Installation, facts: &Facts) -> Option<UninstallPlan> {
    let home = facts.home.canonicalize().ok()?;
    let prefix = home.join(".minimax-code");
    if prefix.canonicalize().ok()? != prefix || super::reaches_data(&prefix, &facts.keeps) {
        return None;
    }
    let identity = directory_identity(&prefix)?;
    let receipt_text = regular_text(&prefix.join("install.json"), 65536)?;
    let receipt: serde_json::Value = serde_json::from_str(&receipt_text).ok()?;
    if receipt["product"] != "minimax-code"
        || receipt["updateOwner"] != "npm-prefix"
        || !super::idle_minimax_update(&prefix)
        || receipt["schemaVersion"] != 2
        || receipt["layoutVersion"] != 2
        || receipt["releasesDirectory"] != "releases"
        || receipt["currentFile"] != "current"
        || receipt["packageManager"] != "npm"
        || receipt["packageName"] != MCODE_PACKAGE
        || receipt["prefix"].as_str().map(Path::new) != Some(prefix.as_path())
        || !super::holds_only(
            &prefix,
            &[
                "bin",
                "current",
                "install.json",
                "releases",
                "runtime",
                ".mcode-active",
                ".mcode-update.lock",
            ],
        )
    {
        return None;
    }
    let current_text = regular_text(&prefix.join("current"), 128)?;
    let current = current_text.trim();
    if current.is_empty()
        || current == "."
        || current == ".."
        || !current
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    {
        return None;
    }
    let release = prefix.join("releases").join(current);
    if release.canonicalize().ok()? != release {
        return None;
    }
    let manifest: serde_json::Value = serde_json::from_str(&regular_text(
        &release.join("lib/node_modules/@minimax-ai/code/package.json"),
        65536,
    )?)
    .ok()?;
    if manifest["name"] != MCODE_PACKAGE {
        return None;
    }
    let bin = prefix.join("bin/mcode");
    let external = home.join(".local/bin/mcode");
    let path = if install.path.parent()?.canonicalize().ok()? == home.join(".local/bin") {
        &external
    } else {
        &bin
    };
    if install.path.file_name()?.to_str()? != "mcode"
        || install.path.parent()?.canonicalize().ok()? != path.parent()?
        || install.path.canonicalize().ok()? != install.real
        || (path == &external && home_launcher(path, &prefix, "mcode").is_none())
    {
        return None;
    }
    let launchers: Vec<_> = ["mcode", "mcode-tools"]
        .into_iter()
        .filter_map(|tool| home_launcher(&home.join(".local/bin").join(tool), &prefix, tool))
        .collect();
    let removes = std::iter::once(&prefix)
        .chain(launchers.iter().map(|file| &file.path))
        .map(|path| shown(path, &facts.home))
        .collect();
    Some(UninstallPlan {
        source: UninstallSource::Native,
        action: Action::RemoveMiniMax(MiniMaxInstallation {
            prefix,
            identity,
            receipt: receipt_text,
            current: current_text,
            launchers,
        }),
        command: None,
        removes,
        keeps: super::keeps_shown(facts),
    })
}

fn mach_o(path: &Path) -> bool {
    let mut magic = [0; 4];
    File::open(path)
        .and_then(|mut file| file.read_exact(&mut magic))
        .is_ok()
        && matches!(
            magic,
            [0xCF, 0xFA, 0xED, 0xFE]
                | [0xFE, 0xED, 0xFA, 0xCF]
                | [0xCA, 0xFE, 0xBA, 0xBE]
                | [0xCA, 0xFE, 0xBA, 0xBF]
        )
}

pub(super) fn vendor_plan(
    tool: &str,
    install: &Installation,
    facts: &Facts,
) -> Option<UninstallPlan> {
    if tool == "mcode" {
        return minimax(install, facts);
    }
    let home = facts.home.canonicalize().ok()?;
    let name = install.path.file_name()?.to_str()?;
    let parent = install.path.parent()?.canonicalize().ok()?;
    if name != tool || install.error.is_some() {
        return None;
    }
    let path = parent.join(name);
    let kimi_bin = home.join(".kimi-code/bin");
    let recognized = match tool {
        "agy" | "omp" => parent == home.join(".local/bin"),
        "kimi" => parent == kimi_bin || parent == home.join(".local/bin"),
        _ => false,
    };
    if !recognized || install.real != path || path.canonicalize().ok()? != path {
        return None;
    }
    // Kimi's installer puts the executable beside its data. Remove that exact
    // regular file, and never its bin directory or data directory.
    let protects = |keep: &PathBuf| {
        if tool == "kimi" && parent == kimi_bin && keep == &home.join(".kimi-code") {
            return false;
        }
        super::reaches_data(&path, std::slice::from_ref(keep))
    };
    if facts.keeps.iter().any(protects) {
        return None;
    }
    let file = ExecutableRemoval::new(path.clone(), false)?;
    if !mach_o(&path) || ExecutableRemoval::new(path.clone(), false).as_ref() != Some(&file) {
        return None;
    }
    Some(UninstallPlan {
        source: UninstallSource::Native,
        action: Action::RemoveExecutables(vec![file]),
        command: None,
        removes: vec![shown(&path, &facts.home)],
        keeps: super::keeps_shown(facts),
    })
}

/// pnpm 10 generates shell shims referring to its global/5 store. Confirm
/// the active manager still owns that store without changing update behavior.
pub(super) async fn legacy_pnpm_owner(tool: &str, install: &Installation) -> Option<UpdatePlan> {
    let package = super::installed_npm_package(tool, &install.path, &install.real)?;
    let bin = install.path.parent()?.canonicalize().ok()?;
    let global = bin.join("global");
    let modules = global.join("5/node_modules");
    let package_dir = modules.join(package).canonicalize().ok()?;
    let virtual_store = global.join("5/.pnpm").canonicalize().ok()?;
    if !package_dir.starts_with(&virtual_store) || !package_dir.ends_with(package) {
        return None;
    }
    let path = bin.join(install.path.file_name()?);
    let shim = regular_text(&path, 65536)?;
    let matches_launcher = shim
        .lines()
        .filter(|line| line.trim_start().starts_with("exec "))
        .filter_map(|line| {
            let (_, target) = line.split_once("\"$basedir/global/5/")?;
            let (target, _) = target.split_once('"')?;
            global.join("5").join(target).canonicalize().ok()
        })
        .any(|path| path.is_file() && path.starts_with(&package_dir));
    if !matches_launcher {
        return None;
    }
    let program = std::env::split_paths(&install.search_path)
        .map(|dir| dir.join("pnpm"))
        .find(|path| path.is_absolute() && path.is_file())?;
    let query = |verb| {
        let mut command = tokio::process::Command::new(&program);
        command
            .args([verb, "--global"])
            .env("PATH", &install.search_path)
            .env("PNPM_HOME", &bin)
            .current_dir(&bin);
        super::super::tool_update::bounded_output(command)
    };
    let (reported_modules, reported_bin) = tokio::join!(query("root"), query("bin"));
    let matches = |output: std::process::Output, path: &Path| {
        output.status.success()
            && Path::new(String::from_utf8_lossy(&output.stdout).trim())
                .canonicalize()
                .is_ok_and(|reported| reported == path)
    };
    if !matches(reported_modules.ok()?, &modules) || !matches(reported_bin.ok()?, &bin) {
        return None;
    }
    Some(UpdatePlan {
        source: "pnpm",
        program,
        args: vec![
            "--dir".into(),
            bin.to_str()?.into(),
            "add".into(),
            "--global".into(),
            format!("--config.global-dir={}", global.display()),
            format!("--config.global-bin-dir={}", bin.display()),
            format!("{package}@latest"),
        ],
        path: install.search_path.clone(),
    })
}

pub(super) fn aider_plan(install: &Installation, facts: &Facts) -> Option<UninstallPlan> {
    let home = facts.home.canonicalize().ok()?;
    let bin_dir = install.path.parent()?.canonicalize().ok()?;
    let real = install.path.canonicalize().ok()?;
    if install.path.file_name()?.to_str()? != "aider" || real != install.real {
        return None;
    }
    let venv = real.parent()?.parent()?;
    if !venv.starts_with(&home) || real != venv.join("bin/aider") || !venv.ends_with("aider-chat") {
        return None;
    }
    let store = venv.parent()?;
    let (manager, args, directory_env, bin_env, root) = if store.ends_with("uv/tools")
        && venv.join("uv-receipt.toml").is_file()
        && super::known_uv_tool_store(store)
    {
        (
            "uv",
            vec!["tool", "uninstall", "aider-chat"],
            "UV_TOOL_DIR",
            "UV_TOOL_BIN_DIR",
            store,
        )
    } else if store.ends_with("pipx/venvs") && venv.join("pipx_metadata.json").is_file() {
        (
            "pipx",
            vec!["uninstall", "aider-chat"],
            "PIPX_HOME",
            "PIPX_BIN_DIR",
            store.parent()?,
        )
    } else {
        return None;
    };
    if super::reaches_data(venv, &facts.keeps) || super::reaches_data(&install.path, &facts.keeps) {
        return None;
    }
    let program = std::env::split_paths(&install.search_path)
        .map(|dir| dir.join(manager))
        .find(|path| path.is_absolute() && path.is_file())?;
    let args = args.into_iter().map(str::to_string).collect::<Vec<_>>();
    Some(UninstallPlan {
        source: UninstallSource::Native,
        command: Some(super::render_command(&program, &args)),
        action: Action::Run {
            program,
            args,
            path: install.search_path.clone(),
            env: vec![
                (directory_env.into(), root.to_str()?.into()),
                (bin_env.into(), bin_dir.to_str()?.into()),
            ],
        },
        removes: vec![shown(venv, &facts.home), shown(&install.path, &facts.home)],
        keeps: super::keeps_shown(facts),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn confirms_the_manager_for_an_older_pnpm_launcher() {
        let temp = tempfile::tempdir().unwrap();
        let bin = temp.path().canonicalize().unwrap();
        let global = bin.join("global/5");
        let scope = global.join("node_modules/@deepseek-ai");
        let target = global.join(".pnpm/dsh/node_modules/@deepseek-ai/dsh");
        fs::create_dir_all(&scope).unwrap();
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("cli.js"), "").unwrap();
        std::os::unix::fs::symlink(&target, scope.join("dsh")).unwrap();
        let pnpm = bin.join("pnpm");
        fs::write(
            &pnpm,
            "#!/bin/sh\ncase \"$1\" in root) printf '%s/global/5/node_modules\\n' \"$PWD\";; bin) printf '%s\\n' \"$PWD\";; esac\n",
        )
        .unwrap();
        crate::config::set_file_mode(&pnpm, 0o755).unwrap();
        let shim = bin.join("dsh");
        fs::write(
            &shim,
            "#!/bin/sh\nexec node \"$basedir/global/5/.pnpm/dsh/node_modules/@deepseek-ai/dsh/cli.js\" \"$@\"\n",
        )
        .unwrap();
        let install = Installation {
            path: shim.clone(),
            real: shim.clone(),
            version: "1.0.0".into(),
            error: None,
            search_path: bin.to_string_lossy().into_owned(),
        };
        let owner = legacy_pnpm_owner("dsh", &install).await.unwrap();
        assert_eq!(owner.source, "pnpm");
        assert_eq!(owner.program, pnpm);
        assert!(owner.args.contains(&format!(
            "--config.global-dir={}",
            bin.join("global").display()
        )));
        fs::write(&shim, "exec node \"$basedir/other-tool\" \"$@\"").unwrap();
        assert!(legacy_pnpm_owner("dsh", &install).await.is_none());
    }

    #[test]
    fn verifies_minimax_prefix_and_leaves_separate_agent_data_out_of_the_plan() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let prefix = home.join(".minimax-code");
        let package = prefix.join("releases/0.8.2/lib/node_modules/@minimax-ai/code/package.json");
        let launcher = home.join(".local/bin/mcode");
        fs::create_dir_all(package.parent().unwrap()).unwrap();
        fs::create_dir_all(launcher.parent().unwrap()).unwrap();
        fs::write(package, br#"{"name":"@minimax-ai/code"}"#).unwrap();
        fs::write(
            &launcher,
            "#!/bin/sh\nexec \"$HOME/.minimax-code/bin/mcode\" \"$@\"\n",
        )
        .unwrap();
        crate::config::set_file_mode(&launcher, 0o755).unwrap();
        fs::create_dir_all(prefix.join("bin")).unwrap();
        fs::write(prefix.join("bin/mcode"), "#!/bin/sh\nexit 0\n").unwrap();
        crate::config::set_file_mode(&prefix.join("bin/mcode"), 0o755).unwrap();
        let receipt = serde_json::json!({
            "schemaVersion": 2, "layoutVersion": 2, "releasesDirectory": "releases",
            "currentFile": "current", "product": "minimax-code", "packageManager": "npm",
            "packageName": MCODE_PACKAGE, "prefix": &prefix, "updateOwner": "npm-prefix"
        });
        fs::write(prefix.join("install.json"), receipt.to_string()).unwrap();
        fs::write(prefix.join("current"), b"0.8.2").unwrap();
        let keeps = home.join(".minimax");
        fs::create_dir(&keeps).unwrap();
        let install = Installation {
            path: launcher.clone(),
            real: launcher,
            version: "0.8.2".into(),
            error: None,
            search_path: "/usr/bin:/bin".into(),
        };
        let facts = Facts {
            home,
            keeps: vec![keeps],
            owner: Err("native install".into()),
            hermes_help: None,
            hermes_dry_run: None,
        };
        let plan = minimax(&install, &facts).unwrap();
        assert_eq!(plan.keeps, ["~/.minimax"]);
        assert_eq!(plan.removes, ["~/.minimax-code", "~/.local/bin/mcode"]);
        let Action::RemoveMiniMax(verified) = plan.action else {
            panic!("expected a MiniMax plan");
        };
        assert!(verified.unchanged());

        let lock = prefix.join(".mcode-update.lock");
        fs::create_dir(&lock).unwrap();
        fs::write(lock.join("123.claim"), b"update").unwrap();
        assert!(!verified.unchanged());
        assert!(minimax(&install, &facts).is_none());
        fs::remove_file(lock.join("123.claim")).unwrap();
        fs::write(prefix.join("current"), b"../").unwrap();
        assert!(!verified.unchanged());
        assert!(minimax(&install, &facts).is_none());
    }
}
