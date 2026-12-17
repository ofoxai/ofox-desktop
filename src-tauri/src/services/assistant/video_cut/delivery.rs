//! Local, resumable source export. Only a native picker can choose the
//! parent. A file with differing contents is a conflict, never overwritten.
mod media;
mod plan;
use super::*;
use crate::config::{atomic_copy_with, AtomicOpts};
use plan::Package;
use sha2::{Digest, Sha256};
use std::io::{self, ErrorKind};
use tempfile::TempDir;

#[derive(Debug, Serialize, Default)]
pub struct ResultFiles {
    pub folder: String,
    written: usize,
    reused: usize,
    failed: Vec<String>,
}
fn hash(path: &Path) -> Result<String, String> {
    let (file, n) = attachments::open_written(path, MAX_VIDEO_BYTES)?;
    let mut digest = Sha256::new();
    if n == 0 || io::copy(&mut file.take(n + 1), &mut digest).map_err(|_| FAILED)? != n {
        return Err(FAILED.into());
    }
    Ok(format!("{:x}", digest.finalize()))
}

fn private_stage() -> Result<TempDir, String> {
    let dir = tempfile::tempdir().map_err(|_| FAILED)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).map_err(|_| FAILED)?;
    }
    Ok(dir)
}
fn stage(root: &Path, source: &Attachment, is_srt: bool) -> Result<TempDir, String> {
    let dir = private_stage()?;
    let cap = if is_srt { 64 * 1024 } else { MAX_VIDEO_BYTES };
    let (file, n) = attachments::open_written(&root.join(&source.id), cap)?;
    let mut copy = fs::File::create_new(dir.path().join("input")).map_err(|_| FAILED)?;
    if n == 0
        || n != source.size_bytes
        || io::copy(&mut file.take(n + 1), &mut copy).map_err(|_| FAILED)? != n
    {
        return Err(FAILED.into());
    }
    Ok(dir)
}

#[derive(Clone)]
struct Target {
    revision: Option<String>,
    project: Arc<Project>,
    host: Arc<AssistantHost>,
    version: String,
    folder: PathBuf,
    signal: watch::Receiver<bool>,
}
impl Target {
    fn current(&self) -> Result<(), String> {
        if *self.signal.borrow() {
            return Err(CANCELLED.into());
        }
        self.host.admit(self.project.scope.expected_generation)?;
        let record = self
            .project
            .store
            .load_record(&self.project.scope.session_id)?;
        let plan = self.project.plan(&record)?;
        if timeline::version(plan) != Some(self.version.as_str())
            || timeline::revision(plan) != self.revision.as_deref()
        {
            return Err(timeline::STALE.into());
        }
        if !fs::symlink_metadata(&self.folder).is_ok_and(|m| m.is_dir())
            || self.folder.canonicalize().map_err(|_| FAILED)? != self.folder
        {
            return Err(FAILED.into());
        }
        Ok(())
    }
    fn publish(&self, src: &Path, name: &str) -> Result<(String, bool), String> {
        self.current()?;
        let target = self.folder.join(name);
        let expected = hash(src)?;
        match fs::symlink_metadata(&target) {
            Ok(_) if hash(&target)? == expected => return Ok((expected, false)),
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            _ => return Err(FAILED.into()),
        }
        let temp = tempfile::NamedTempFile::new_in(&self.folder)
            .map_err(|_| FAILED)?
            .into_temp_path();
        let (file, n) = attachments::open_written(src, MAX_VIDEO_BYTES)?;
        atomic_copy_with(
            &temp,
            &mut file.take(n + 1),
            AtomicOpts { mode: Some(0o600) },
        )
        .map_err(|_| FAILED)?;
        self.current()?;
        temp.persist_noclobber(&target).map_err(|_| FAILED)?;
        if hash(&target)? != expected {
            return Err(FAILED.into());
        }
        Ok((expected, true))
    }
}
impl ResultFiles {
    async fn add(
        &mut self,
        target: &Target,
        path: PathBuf,
        name: &str,
        hashes: &mut serde_json::Value,
    ) -> Result<(), String> {
        let to = target.clone();
        let key = name.to_owned();
        match blocking(move || to.publish(&path, &key)).await {
            Ok((sha, written)) => {
                hashes[name] = json!(sha);
                if written {
                    self.written += 1;
                } else {
                    self.reused += 1;
                }
            }
            Err(e) if e == FAILED => self.failed.push(name.into()),
            Err(e) if e == attachments::UNREADABLE => self.failed.push(name.into()),
            Err(e) => return Err(e),
        }
        Ok(())
    }
}
pub(super) async fn choose(
    host: Arc<AssistantHost>,
    project: Arc<Project>,
    version: String,
    pick: impl FnOnce() -> Result<Option<PathBuf>, String> + Send + 'static,
    signal: watch::Receiver<bool>,
) -> Result<Option<ResultFiles>, String> {
    let p = project.clone();
    let v = version.clone();
    let Some((destination, revision)) = blocking(move || {
        let revision = p.package(&v)?.revision;
        pick().map(|path| path.map(|dir| (dir, revision)))
    })
    .await?
    else {
        return Ok(None);
    };
    host.admit(project.scope.expected_generation)?;
    let p = project.clone();
    let v = version.clone();
    let package = blocking(move || p.package(&v)).await?;
    if revision != package.revision {
        return Err(timeline::STALE.into());
    }
    export(host, project, version, package, destination, signal)
        .await
        .map(Some)
}
async fn export(
    host: Arc<AssistantHost>,
    project: Arc<Project>,
    version: String,
    package: Package,
    destination: PathBuf,
    signal: watch::Receiver<bool>,
) -> Result<ResultFiles, String> {
    let Package {
        revision,
        folder,
        sources,
        mut manifest,
        frames,
        captions,
    } = package;
    let dir = destination
        .canonicalize()
        .map_err(|_| FAILED)?
        .join(&folder);
    match fs::symlink_metadata(&dir) {
        Ok(m) if m.is_dir() => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {
            #[cfg(unix)]
            let created = {
                use std::os::unix::fs::DirBuilderExt;
                fs::DirBuilder::new().mode(0o700).create(&dir)
            };
            #[cfg(not(unix))]
            let created = fs::create_dir(&dir);
            created.map_err(|_| FAILED)?;
        }
        _ => return Err(FAILED.into()),
    }
    let root = project.store.attachment_root(&project.scope.session_id)?;
    let target = Target {
        revision,
        project,
        host,
        version,
        folder: dir,
        signal,
    };
    let mut files = ResultFiles {
        folder,
        ..Default::default()
    };
    let mut hashes = json!({});
    for item in sources {
        target.current()?;
        let folder = root.clone();
        let entry = item.file;
        let is_srt = item.demuxer == "srt";
        let valid = async {
            let temp = blocking(move || stage(&folder, &entry, is_srt)).await?;
            media::validate(temp.path(), item.demuxer, &captions).await?;
            Ok::<_, String>(temp)
        }
        .await;
        let Ok(temp) = valid else {
            files.failed.push(item.name);
            if let Some((name, _, _)) = item.stem {
                files.failed.push(name);
            }
            continue;
        };
        files
            .add(&target, temp.path().join("input"), &item.name, &mut hashes)
            .await?;
        if let Some((name, offset, music)) = item.stem {
            if media::align(temp.path(), item.demuxer, offset, music, frames)
                .await
                .is_ok()
            {
                files
                    .add(&target, temp.path().join("aligned"), &name, &mut hashes)
                    .await?;
            } else {
                files.failed.push(name);
            }
        }
    }
    if files.failed.is_empty() {
        manifest["sha256"] = hashes;
        let temp = private_stage()?;
        let path = temp.path().join("manifest");
        crate::config::atomic_write(
            &path,
            &serde_json::to_vec_pretty(&manifest).map_err(|_| FAILED)?,
        )
        .map_err(|_| FAILED)?;
        files
            .add(&target, path, "manifest.json", &mut json!({}))
            .await?;
    }
    Ok(files)
}
