use std::fs::File;
use std::io::{ErrorKind, Read};
use std::os::windows::fs::MetadataExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::time::SystemTime;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    FileBasicInfo, GetFileInformationByHandleEx, GetVolumeInformationByHandleW,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_BASIC_INFO,
};

use super::{reusable_windows_change_time, FileStamp, MAX_BYTES};
use crate::services::assistant::documents::windows_sandbox::{open_regular, publish_cache_file};

fn local_change_time(file: &File) -> Option<i64> {
    let handle = HANDLE(file.as_raw_handle());
    let mut volume = [0; 32];
    // Start with NTFS. Missing support (including SMB) is a cache miss; a
    // filesystem with only coarse write time cannot prove an unchanged file.
    unsafe { GetVolumeInformationByHandleW(handle, None, None, None, None, Some(&mut volume)) }
        .ok()?;
    if !volume.starts_with(&[b'N' as u16, b'T' as u16, b'F' as u16, b'S' as u16, 0]) {
        return None;
    }
    let mut basic = FILE_BASIC_INFO::default();
    unsafe {
        GetFileInformationByHandleEx(
            handle,
            FileBasicInfo,
            (&mut basic as *mut FILE_BASIC_INFO).cast(),
            size_of::<FILE_BASIC_INFO>() as u32,
        )
    }
    .ok()?;
    (basic.ChangeTime > 0 && basic.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0)
        .then_some(basic.ChangeTime)
}

pub(super) fn source_stamp(path: &Path) -> Option<FileStamp> {
    let file = File::open(path).ok()?;
    let mut stamp = FileStamp::of(&file).ok()?;
    // Only compressed Codex headers use this additional proof. Transcripts,
    // search, usage and the general SourceStamp contract stay independent.
    if let Some(change) = local_change_time(&file) {
        let change = reusable_windows_change_time(change, SystemTime::now())?;
        // Older snapshots were admitted without checking the write window.
        stamp.change_ns = Some(format!("ntfs-stable:{change}"));
    }
    Some(stamp)
}

pub(super) fn read(path: &Path) -> Option<Vec<u8>> {
    let root = path.parent()?.parent()?;
    let mut file = open_regular(root, path, MAX_BYTES).ok()?;
    let before = FileStamp::of(&file).ok()?;
    let change = local_change_time(&file)?;
    let mut bytes = Vec::new();
    (&mut file)
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 == before.size
        && bytes.len() as u64 <= MAX_BYTES
        && FileStamp::of(&file).ok()? == before
        && local_change_time(&file)? == change)
        .then_some(bytes)
}

pub(super) fn store(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let root = path
        .parent()
        .and_then(Path::parent)
        .ok_or("invalid cache path")?;
    let relative = path.strip_prefix(root).map_err(|_| "invalid cache path")?;
    // Reject a dangling reparse point as well as a live one. The publication
    // helper also checks links when opening the existing destination.
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 => {
            return Err("cache entry is a reparse point".into());
        }
        Err(error) if error.kind() != ErrorKind::NotFound => {
            return Err("cache entry is unreadable".into());
        }
        _ => {}
    }
    publish_cache_file(root, relative, bytes)
}
