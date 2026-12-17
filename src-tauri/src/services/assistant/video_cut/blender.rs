//! Local shot previews. Never open a Blender project, inherit user preferences,
//! execute a caller-supplied script, or accept executable and output paths.
pub mod model;
mod obj;
mod reference;
use super::{render, Project, VideoProject, FAILED};
use crate::{
    config::atomic_write,
    services::assistant::process::{self, Child},
};
pub(in crate::services::assistant) use reference::motion_reference;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{process::Command, time::timeout};

const MISSING: &str = "missing";
const LIMITED: &str = "limited";
pub(super) const ERROR: &str = "assistant_video_blender_failed";
const SCRIPT: &[u8] = include_bytes!("blender/preview.py");

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Shape {
    Bottle,
    Box,
    Can,
    Model,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Camera {
    Orbit,
    Push,
    Crane,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Scene {
    shape: Shape,
    camera: Camera,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<model::Settings>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    // Only a pending render needs this guard. Published previews stay readable.
    #[serde(skip)]
    pub(super) revision: Option<String>,
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
    pub shot_id: String,
    pub scene: Scene,
    pub seconds: u32,
}

impl Preview {
    pub(in crate::services::assistant) fn changes_view(&self) -> bool {
        !matches!(self.scene.camera, Camera::Push)
            || self
                .scene
                .model
                .as_ref()
                .is_some_and(model::Settings::spins)
    }

    pub(in crate::services::assistant) fn read(
        file: &super::Attachment,
        plan: &VideoProject,
    ) -> Option<Self> {
        if file.origin.as_deref() != Some("video-input")
            || file.status != "ready"
            || file.mime_type != "video/mp4"
        {
            return None;
        }
        let value = file.details.as_ref()?.get("videoPrevis")?;
        let preview = Self::deserialize(value).ok()?;
        (preview.id == file.id && preview.matches(plan)).then_some(preview)
    }
    pub(super) fn matches(&self, plan: &VideoProject) -> bool {
        plan.shots
            .iter()
            .any(|shot| shot.id == self.shot_id && shot.duration == self.seconds)
    }
}

impl Project {
    pub(super) fn preview(
        &self,
        shot_id: String,
        scene: Scene,
    ) -> Result<(tempfile::TempDir, Preview), String> {
        let record = self.store.load_record(&self.scope.session_id)?;
        let plan = self.plan(&record)?;
        let shot = plan
            .shots
            .iter()
            .find(|shot| shot.id == shot_id)
            .ok_or(FAILED)?;
        if !(1..=60).contains(&shot.duration) {
            return Err(ERROR.into());
        }
        if matches!(scene.shape, Shape::Model) != scene.model.is_some() {
            return Err(FAILED.into());
        }
        let stage = workspace()?;
        if let Some(model) = &scene.model {
            model.prepare(self, &record, stage.path())?;
        }
        let id = super::id();
        Ok((
            stage,
            Preview {
                revision: super::timeline::revision(plan).map(str::to_owned),
                name: format!("previs-{}.mp4", &id[..8]),
                digest: None,
                id,
                shot_id,
                seconds: shot.duration,
                scene,
            },
        ))
    }
}

pub(super) fn workspace() -> Result<tempfile::TempDir, String> {
    let dir = tempfile::tempdir().map_err(|_| ERROR)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).map_err(|_| ERROR)?;
    }
    Ok(dir)
}

#[cfg(target_os = "macos")]
async fn executable(dir: &Path) -> Option<PathBuf> {
    let mut candidates = vec![PathBuf::from(
        "/Applications/Blender.app/Contents/MacOS/Blender",
    )];
    if let Some(home) = crate::config::try_get_home_dir() {
        candidates.push(home.join("Applications/Blender.app/Contents/MacOS/Blender"));
    }
    #[cfg(test)]
    if let Some(binary) = std::env::var_os("OFOX_TEST_BLENDER") {
        candidates.insert(0, PathBuf::from(binary));
    }
    for candidate in candidates {
        if !candidate.is_absolute() || !candidate.is_file() {
            continue;
        }
        let Ok(binary) = candidate.canonicalize() else {
            continue;
        };
        let args=["--verify","--strict",r#"-R=anchor apple generic and identifier "org.blenderfoundation.blender" and certificate leaf[subject.OU] = "68UA947AUU""#,binary.to_str()?].map(String::from);
        if render::run(Path::new("/usr/bin/codesign"), dir, &args)
            .await
            .is_ok()
        {
            return Some(binary);
        }
    }
    None
}

#[cfg(target_os = "windows")]
async fn executable(_: &Path) -> Option<PathBuf> {
    let root = PathBuf::from(std::env::var_os("ProgramFiles")?)
        .join("Blender Foundation")
        .canonicalize()
        .ok()?;
    let mut binaries = fs::read_dir(&root)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            if !entry.file_name().to_string_lossy().starts_with("Blender ") {
                return None;
            }
            let path = entry.path().join("blender.exe").canonicalize().ok()?;
            (path.is_file() && path.starts_with(&root)).then_some(path)
        })
        .collect::<Vec<_>>();
    binaries.sort();
    binaries.pop()
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
async fn executable(_: &Path) -> Option<PathBuf> {
    let binary = PathBuf::from("/usr/bin/blender");
    binary.is_file().then_some(binary)
}

fn command(binary: &Path, dir: &Path) -> Result<Command, String> {
    let dir = dir.canonicalize().map_err(|_| ERROR)?;
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut cmd = Command::new("/usr/bin/sandbox-exec");
        cmd.arg("-D").arg(format!("WORK={}",dir.to_str().ok_or(ERROR)?))
        .args(["-p",r#"(version 1)(allow default)(deny network*)(deny file-write*)(allow file-write* (subpath (param "WORK")) (literal "/dev/null"))"#]).arg(binary);
        cmd
    };
    #[cfg(not(target_os = "macos"))]
    let mut cmd = Command::new(binary);
    cmd.current_dir(&dir).env_clear();
    #[cfg(unix)]
    cmd.env("PATH", "/usr/bin:/bin");
    #[cfg(windows)]
    for key in ["SystemRoot", "WINDIR"] {
        if let Some(value) = std::env::var_os(key) {
            cmd.env(key, value);
        }
    }
    for key in [
        "HOME",
        "TMP",
        "TEMP",
        "TMPDIR",
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "BLENDER_USER_RESOURCES",
        "XDG_CACHE_HOME",
        "XDG_CONFIG_HOME",
    ] {
        cmd.env(key, &dir);
    }
    cmd.env("BLENDER_USER_CONFIG", dir.join("config"))
        .env("BLENDER_USER_SCRIPTS", dir.join("scripts"));
    Ok(cmd)
}

async fn run(mut cmd: Command, args: &[&str]) -> Result<Vec<u8>, String> {
    cmd.args(args);
    let mut child = Child::spawn(cmd).map_err(|_| ERROR)?;
    drop(child.take_stdin());
    let out = child.take_stdout().ok_or(ERROR)?;
    let err = child.take_stderr().ok_or(ERROR)?;
    let (out, _, status) = tokio::join!(
        process::bounded_output(out, 512),
        process::bounded_output(err, 0),
        child.child.wait()
    );
    if !status.is_ok_and(|s| s.success()) {
        return Err(ERROR.into());
    }
    out.map_err(|_| ERROR.into())
}

fn version(output: &[u8]) -> Option<String> {
    let value = std::str::from_utf8(output)
        .ok()?
        .lines()
        .next()?
        .strip_prefix("Blender ")?
        .split_ascii_whitespace()
        .next()?;
    let parts = value
        .split('.')
        .map(str::parse::<u32>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    (parts.len() == 3 && (parts[0], parts[1]) >= (4, 5)).then(|| value.to_owned())
}

async fn detect(dir: &Path) -> Result<(PathBuf, String), &'static str> {
    let binary = executable(dir).await.ok_or(MISSING)?;
    let cmd = command(&binary, dir).map_err(|_| LIMITED)?;
    let output = run(cmd, &["--version"]).await.map_err(|_| LIMITED)?;
    let version = version(&output).ok_or(MISSING)?;
    render::binaries().map_err(|_| LIMITED)?;
    Ok((binary, version))
}

pub(super) async fn status() -> String {
    let Ok(dir) = workspace() else {
        return LIMITED.into();
    };
    match timeout(Duration::from_secs(20), detect(dir.path())).await {
        Ok(Ok((_, version))) => version,
        Ok(Err(message)) => message.into(),
        Err(_) => LIMITED.into(),
    }
}

pub(super) async fn render(dir: &Path, preview: &Preview) -> Result<(), String> {
    let (binary, _) = detect(dir).await.map_err(|_| ERROR)?;
    let (ffmpeg, _) = render::binaries()?;
    let seconds = preview.seconds;
    let poses = (seconds * 12).min(36);
    let config = serde_json::json!({
        "poses":poses,"seconds":seconds,"camera":preview.scene.camera,"shape":preview.scene.shape,
        "model":preview.scene.model.as_ref().map(|m|m.scene())
    });
    atomic_write(&dir.join("scene.json"), config.to_string().as_bytes()).map_err(|_| ERROR)?;
    atomic_write(&dir.join("preview.py"), SCRIPT).map_err(|_| ERROR)?;
    run(
        command(&binary, dir)?,
        &[
            "--background",
            "--factory-startup",
            "--offline-mode",
            "--disable-autoexec",
            "--threads",
            "2",
            "--python-exit-code",
            "1",
            "--python",
            "preview.py",
        ],
    )
    .await?;
    let args = [
        "-v",
        "error",
        "-xerror",
        "-nostdin",
        "-protocol_whitelist",
        "file",
        "-f",
        "image2",
        "-framerate",
        &format!("{poses}/{seconds}"),
        "-i",
        "frame%04d.png",
        "-f",
        "lavfi",
        "-i",
        "anullsrc=r=48000:cl=stereo",
        "-vf",
        "fps=24,format=yuv420p",
        "-t",
        &seconds.to_string(),
        "-c:v",
        "libx264",
        "-threads",
        "2",
        "-c:a",
        "aac",
        "-movflags",
        "+faststart",
        "previs.mp4",
    ]
    .map(String::from);
    render::run(&ffmpeg, dir, &args).await?;
    render::verify(&ffmpeg, dir, "previs.mp4", u64::from(seconds) * 24).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn video_cut_blender_requires_supported_versions_and_uses_only_the_work_area() {
        assert_eq!(
            version(b"Blender 4.5.18 LTS\n  build date: private"),
            Some("4.5.18".into())
        );
        for bad in [
            "Blender 4.4.2",
            "Blender 5.a",
            "unknown 5.1.1",
            "Blender 5.1.1/private",
        ] {
            assert!(version(bad.as_bytes()).is_none());
        }
        let work = workspace().unwrap();
        let cmd = command(Path::new("not-run"), work.path()).unwrap();
        let cmd = cmd.as_std();
        for (key, value) in cmd.get_envs() {
            if !["PATH", "SystemRoot", "WINDIR"]
                .iter()
                .any(|name| key == *name)
            {
                assert!(Path::new(value.unwrap()).starts_with(work.path().canonicalize().unwrap()));
            }
        }
        assert!(!cmd.get_args().any(|arg| arg == "--enable-autoexec"));
    }
}
