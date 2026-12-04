//! Compressed rollouts need a full decompression even for head/tail metadata.
//! Retain only that presentation metadata across processes. Every cache hit
//! still requires fresh native enumeration and a matching physical file stamp;
//! transcript and mutation admission keep their own source verification.
use super::{FileStamp, ScanCache, SessionMeta, SCANNED};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

#[cfg(windows)]
mod windows_storage;

const VERSION: u32 = 1;
const MAX_BYTES: u64 = 16 * 1024 * 1024;
const MAX_ROWS: usize = 20_000;
static SCAN: Mutex<()> = Mutex::new(());

#[cfg(any(windows, test))]
const FILETIME_UNIX_EPOCH: u64 = 116_444_736_000_000_000;

/// An NTFS ChangeTime can repeat when two writes share a clock tick. Do not
/// admit readings from a recently changed file to either header cache.
#[cfg(any(windows, test))]
fn reusable_windows_change_time(change: i64, now: std::time::SystemTime) -> Option<i64> {
    use std::time::{Duration, UNIX_EPOCH};
    let ticks = u64::try_from(change)
        .ok()?
        .checked_sub(FILETIME_UNIX_EPOCH)?;
    let age = now
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos()
        .checked_sub(u128::from(ticks) * 100)?;
    (age >= Duration::from_secs(1).as_nanos()).then_some(change)
}

#[derive(Serialize, Deserialize)]
struct Snapshot {
    version: u32,
    root: PathBuf,
    rows: ScanCache,
}

fn cache_path(root: &Path) -> PathBuf {
    let name = format!(
        "codex-{:x}.json",
        Sha256::digest(root.to_string_lossy().as_bytes())
    );
    let base = crate::config::get_app_config_dir();
    // Resolve the configured application directory once, including macOS's
    // /var alias in test homes. The private child directory and cache entry
    // must still be physical, no-follow paths at read/publication time.
    let physical = base.canonicalize().unwrap_or_else(|_| {
        base.parent()
            .and_then(|parent| parent.canonicalize().ok())
            .zip(base.file_name())
            .map(|(parent, name)| parent.join(name))
            .unwrap_or(base)
    });
    physical.join("session-header-cache").join(name)
}

pub(in crate::session_manager) fn compressed(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext == "zst" || ext == "zstd")
}

pub(in crate::session_manager) fn stamp(path: &Path) -> Option<FileStamp> {
    #[cfg(windows)]
    if compressed(path) {
        return windows_storage::source_stamp(path);
    }
    FileStamp::at(path).ok()
}

#[cfg(unix)]
fn read(path: &Path) -> Option<Vec<u8>> {
    crate::config::read_private_with(path, MAX_BYTES, || {}).ok()?
}

#[cfg(windows)]
use windows_storage::read;

#[cfg(not(any(unix, windows)))]
fn read(_path: &Path) -> Option<Vec<u8>> {
    None
}

fn load(path: &Path, root: &Path) -> Option<ScanCache> {
    let saved: Snapshot = serde_json::from_slice(&read(path)?).ok()?;
    if saved.version != VERSION || saved.root != root || saved.rows.len() > MAX_ROWS {
        return None;
    }
    Some(
        saved
            .rows
            .into_iter()
            .filter(|(path, (stamp, meta))| {
                path.starts_with(root)
                    && compressed(path)
                    && stamp.change_ns.is_some()
                    && meta.as_ref().is_some_and(|meta| {
                        meta.provider_id == "codex" && meta.source_path.as_deref() == path.to_str()
                    })
            })
            .collect(),
    )
}

pub(super) fn scan(root: &Path) -> Vec<SessionMeta> {
    if !cfg!(any(unix, windows)) {
        return super::scan_in(root);
    }
    // A usage refresh and a page preload may race on startup. Share the real
    // decompression rather than performing it twice before either saves.
    let _scan = SCAN.lock().unwrap_or_else(|e| e.into_inner());
    let path = cache_path(root);
    let saved = load(&path, root);
    if let Some(saved) = &saved {
        let mut scanned = SCANNED.lock().unwrap_or_else(|e| e.into_inner());
        for (path, entry) in saved {
            scanned.entry(path.clone()).or_insert_with(|| entry.clone());
        }
    }
    let listing = super::scan_in(root);
    let rows: ScanCache = {
        let scanned = SCANNED.lock().unwrap_or_else(|e| e.into_inner());
        listing
            .iter()
            .filter_map(|meta| {
                let path = PathBuf::from(meta.source_path.as_deref()?);
                if !compressed(&path) {
                    return None;
                }
                let entry = scanned.get(&path)?;
                (entry.0.change_ns.is_some() && stamp(&path).as_ref() == Some(&entry.0))
                    .then(|| (path, entry.clone()))
            })
            .collect()
    };
    if !rows.is_empty() && rows.len() <= MAX_ROWS && saved.as_ref() != Some(&rows) {
        let snapshot = Snapshot {
            version: VERSION,
            root: root.to_owned(),
            rows,
        };
        if let Ok(bytes) = serde_json::to_vec(&snapshot) {
            if bytes.len() as u64 <= MAX_BYTES {
                // Derived, private machine data. A failed cache write leaves
                // the live listing usable and the previous snapshot intact.
                if store(&path, &bytes).is_err() {
                    log::debug!("[SESSIONS] compressed header cache write unavailable");
                }
            }
        }
    }
    listing
}

fn store(path: &Path, bytes: &[u8]) -> Result<(), crate::error::AppError> {
    #[cfg(unix)]
    {
        let parent = path
            .parent()
            .ok_or_else(|| crate::error::AppError::Config("invalid cache path".into()))?;
        std::fs::create_dir_all(parent).map_err(|e| crate::error::AppError::io(parent, e))?;
        crate::config::atomic_write_private_with(path, bytes, || {})
    }
    #[cfg(windows)]
    {
        windows_storage::store(path, bytes)
            .map_err(|_| crate::error::AppError::Config("privateStateWriteFailed".into()))
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (path, bytes);
        Ok(())
    }
}

#[cfg(all(test, any(unix, windows)))]
mod tests {
    use super::super::HEADER_READS;
    use super::*;

    const ID: &str = "11111111-2222-3333-4444-555555555555";

    fn write(root: &Path, question: &str) -> PathBuf {
        std::fs::create_dir_all(crate::config::get_app_config_dir()).unwrap();
        std::fs::create_dir_all(root).unwrap();
        let path = root.join(format!("rollout-{ID}.jsonl.zst"));
        let lines = [
            serde_json::json!({"type":"session_meta","payload":{"id":ID,"cwd":"/work"}}),
            serde_json::json!({"type":"response_item","payload":{"type":"message","role":"user",
                "content":[{"type":"input_text","text":question}]}}),
        ];
        let body = lines
            .iter()
            .map(|line| format!("{line}\n"))
            .collect::<String>();
        std::fs::write(&path, zstd::stream::encode_all(body.as_bytes(), 1).unwrap()).unwrap();
        path
    }

    fn write_cacheable(root: &Path, question: &str) -> PathBuf {
        let path = write(root, question);
        #[cfg(windows)]
        {
            use std::{
                thread,
                time::{Duration, Instant},
            };
            let deadline = Instant::now() + Duration::from_secs(4);
            while !stamp(&path).is_some_and(|stamp| stamp.change_ns.is_some()) {
                assert!(
                    Instant::now() < deadline,
                    "local NTFS fixture never became cacheable"
                );
                thread::sleep(Duration::from_millis(10));
            }
        }
        path
    }

    #[test]
    fn windows_timestamps_inside_the_write_window_cannot_be_used_as_proof() {
        use std::time::{Duration, UNIX_EPOCH};
        let change = (FILETIME_UNIX_EPOCH + 50_000_000) as i64;
        let changed_at = UNIX_EPOCH + Duration::from_secs(5);
        assert_eq!(
            reusable_windows_change_time(change, changed_at - Duration::from_secs(1)),
            None
        );
        assert_eq!(reusable_windows_change_time(change, changed_at), None);
        assert_eq!(
            reusable_windows_change_time(change, changed_at + Duration::from_millis(999)),
            None
        );
        assert_eq!(
            reusable_windows_change_time(change, changed_at + Duration::from_secs(1)),
            Some(change)
        );
    }

    #[test]
    #[serial_test::serial]
    fn rewriting_in_place_with_mtime_restored_invalidates_the_snapshot() {
        let sandbox = crate::test_sandbox::sandbox();
        let db = crate::database::Database::memory().unwrap();
        let root = sandbox.home().join("rollouts");
        let path = write_cacheable(&root, "Question A");
        let mut listing = scan(&root);
        crate::session_manager::meta_cache::enrich(&mut listing, Some(&db));
        assert_eq!(listing[0].title.as_deref(), Some("Question A"));
        let cached_rows: i64 = db.conn.lock().unwrap().query_row(
            "SELECT count(*) FROM session_meta_cache WHERE source_path=?1 AND provider_id='codex'",
            [path.to_str().unwrap()],
            |row| row.get(0),
        ).unwrap();
        assert_eq!(cached_rows, 1);
        assert!(cache_path(&root).is_file());
        let before = stamp(&path).unwrap();
        assert!(before.change_ns.is_some());
        let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
        write(&root, "Question B");
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(modified))
            .unwrap();
        let after = FileStamp::at(&path).unwrap();
        assert_eq!(after.size, before.size);
        assert_eq!(after.mtime_ns, before.mtime_ns);
        assert_eq!(after.physical_identity, before.physical_identity);
        assert_ne!(stamp(&path).as_ref(), Some(&before));

        SCANNED.lock().unwrap().clear();
        HEADER_READS.with(|reads| reads.set(0));
        let mut listing = scan(&root);
        assert_eq!(listing[0].title.as_deref(), Some("Question B"));
        assert_eq!(HEADER_READS.with(|reads| reads.get()), 1);
        crate::session_manager::meta_cache::enrich(&mut listing, Some(&db));
        assert_eq!(listing[0].title.as_deref(), Some("Question B"));
    }

    #[test]
    #[serial_test::serial]
    fn a_replaced_source_with_the_same_length_and_mtime_is_read_again() {
        let sandbox = crate::test_sandbox::sandbox();
        let root = sandbox.home().join("rollouts");
        let path = write_cacheable(&root, "Question A");
        assert_eq!(scan(&root)[0].title.as_deref(), Some("Question A"));
        let old = std::fs::metadata(&path).unwrap();
        let replacement = write(&sandbox.home().join("replacement"), "Question B");
        assert_eq!(std::fs::metadata(&replacement).unwrap().len(), old.len());
        std::fs::File::options()
            .write(true)
            .open(&replacement)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(old.modified().unwrap()))
            .unwrap();
        // Windows cannot rename over an existing target. Removing this temp
        // fixture first still changes the native physical-identity proof.
        std::fs::remove_file(&path).unwrap();
        std::fs::rename(replacement, &path).unwrap();
        SCANNED.lock().unwrap().clear();
        HEADER_READS.with(|reads| reads.set(0));
        assert_eq!(scan(&root)[0].title.as_deref(), Some("Question B"));
        assert_eq!(HEADER_READS.with(|reads| reads.get()), 1);
    }

    #[test]
    #[serial_test::serial]
    fn cached_headers_do_not_resurrect_removed_sources_or_other_roots() {
        let sandbox = crate::test_sandbox::sandbox();
        let root = sandbox.home().join("rollouts");
        let path = write_cacheable(&root, "Question A");
        assert_eq!(scan(&root).len(), 1);
        SCANNED.lock().unwrap().clear();
        assert!(scan(&sandbox.home().join("another-root")).is_empty());
        std::fs::remove_file(path).unwrap();
        assert!(scan(&root).is_empty());
    }

    #[test]
    #[serial_test::serial]
    fn names_remain_live_and_invalid_snapshots_fall_back_to_native_reads() {
        let sandbox = crate::test_sandbox::sandbox();
        let root = sandbox.home().join("sessions");
        write_cacheable(&root, "Question A");
        assert_eq!(scan(&root)[0].title.as_deref(), Some("Question A"));
        std::fs::write(
            sandbox.home().join("session_index.jsonl"),
            format!("{{\"id\":\"{ID}\",\"thread_name\":\"Renamed thread\"}}\n"),
        )
        .unwrap();
        SCANNED.lock().unwrap().clear();
        HEADER_READS.with(|reads| reads.set(0));
        assert_eq!(scan(&root)[0].title.as_deref(), Some("Renamed thread"));
        assert_eq!(HEADER_READS.with(|reads| reads.get()), 0);
        std::fs::write(cache_path(&root), b"{invalid JSON").unwrap();
        SCANNED.lock().unwrap().clear();
        assert_eq!(scan(&root)[0].title.as_deref(), Some("Renamed thread"));
        assert_eq!(HEADER_READS.with(|reads| reads.get()), 1);
    }

    #[test]
    #[serial_test::serial]
    fn an_unchanged_snapshot_is_reused_without_republishing_it() {
        let sandbox = crate::test_sandbox::sandbox();
        let root = sandbox.home().join("rollouts");
        write_cacheable(&root, "Question A");
        assert_eq!(scan(&root)[0].title.as_deref(), Some("Question A"));
        let path = cache_path(&root);
        let original = FileStamp::at(&path).unwrap();

        SCANNED.lock().unwrap().clear();
        HEADER_READS.with(|reads| reads.set(0));
        assert_eq!(scan(&root)[0].title.as_deref(), Some("Question A"));
        assert_eq!(HEADER_READS.with(|reads| reads.get()), 0);
        assert_eq!(FileStamp::at(&path).unwrap(), original);
    }

    #[test]
    #[serial_test::serial]
    fn a_snapshot_without_change_evidence_cannot_seed_the_scan() {
        let sandbox = crate::test_sandbox::sandbox();
        let root = sandbox.home().join("rollouts");
        write_cacheable(&root, "Question A");
        scan(&root);
        let path = cache_path(&root);
        let mut saved: Snapshot = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        for (stamp, _) in saved.rows.values_mut() {
            stamp.change_ns = None;
        }
        std::fs::write(&path, serde_json::to_vec(&saved).unwrap()).unwrap();
        assert!(
            load(&path, &root).unwrap().is_empty(),
            "Windows stamps without ChangeTime must not be reused across processes"
        );
    }

    #[cfg(unix)]
    #[test]
    #[serial_test::serial]
    fn a_cache_symlink_never_overwrites_its_target() {
        let sandbox = crate::test_sandbox::sandbox();
        let root = sandbox.home().join("rollouts");
        write(&root, "Question A");
        let path = cache_path(&root);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let unrelated = sandbox.home().join("unrelated");
        std::fs::write(&unrelated, b"keep user data").unwrap();
        std::os::unix::fs::symlink(&unrelated, &path).unwrap();
        assert_eq!(scan(&root).len(), 1);
        assert_eq!(std::fs::read(unrelated).unwrap(), b"keep user data");
        assert!(std::fs::symlink_metadata(path)
            .unwrap()
            .file_type()
            .is_symlink());
    }

    #[cfg(windows)]
    #[test]
    #[serial_test::serial]
    fn a_cache_hard_link_is_ignored_and_preserved() {
        let sandbox = crate::test_sandbox::sandbox();
        let root = sandbox.home().join("rollouts");
        write_cacheable(&root, "Question A");
        assert_eq!(scan(&root).len(), 1);
        let cache = cache_path(&root);
        std::fs::remove_file(&cache).unwrap();
        let unrelated = sandbox.home().join("unrelated");
        std::fs::write(&unrelated, b"keep user data").unwrap();
        std::fs::hard_link(&unrelated, &cache).unwrap();
        let original = FileStamp::at(&cache).unwrap();

        SCANNED.lock().unwrap().clear();
        HEADER_READS.with(|reads| reads.set(0));
        assert_eq!(scan(&root)[0].title.as_deref(), Some("Question A"));
        assert_eq!(HEADER_READS.with(|reads| reads.get()), 1);
        assert_eq!(FileStamp::at(&cache).unwrap(), original);
        assert_eq!(std::fs::read(&unrelated).unwrap(), b"keep user data");
    }

    #[cfg(unix)]
    #[test]
    #[serial_test::serial]
    fn a_fifo_cache_never_blocks_a_native_scan() {
        use std::os::unix::{ffi::OsStrExt, fs::OpenOptionsExt};
        let sandbox = crate::test_sandbox::sandbox();
        let root = sandbox.home().join("rollouts");
        let path = cache_path(&root);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let name = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let (tx, rx) = std::sync::mpsc::channel();
        let fifo = path.clone();
        let reader = std::thread::spawn(move || {
            tx.send(load(&fifo, &root).is_none()).unwrap();
        });
        let result = rx.recv_timeout(std::time::Duration::from_secs(1));
        if result.is_err() {
            // Release an old blocking File::open so even the RED run leaves
            // no blocked thread or FIFO writer behind.
            let writer = std::fs::OpenOptions::new()
                .write(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(&path)
                .unwrap();
            drop(writer);
        }
        reader.join().unwrap();
        assert_eq!(
            result.ok(),
            Some(true),
            "special cache files must fail without waiting for a writer"
        );
    }
}
