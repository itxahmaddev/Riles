//! The few Windows file calls that `std` does not offer.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CopyFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_WRITE_ATTRIBUTES,
    GetFileInformationByHandle, MoveFileExW,
};

/// Identifies a file on its volume. It survives renames and moves on that volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileId {
    pub volume: u32,
    pub index: u64,
}

/// Returns `None` if the item cannot be opened or the file system has no ids.
pub fn file_id(path: &Path) -> Option<FileId> {
    let file = OpenOptions::new()
        .access_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
        .ok()?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open for the whole call and `info` is writable.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return None;
    }
    let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    (index != 0).then_some(FileId {
        volume: info.dwVolumeSerialNumber,
        index,
    })
}

/// Opens a file or folder only to change its times.
pub(crate) fn open_for_times(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(FILE_WRITE_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
}

pub(crate) fn stream_path(path: &Path, stream: &str) -> PathBuf {
    let mut name = OsString::from(path);
    name.push(":");
    name.push(stream);
    name.into()
}

pub(crate) fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

/// Returns `path`, or `name (2)` and so on if it is taken.
pub(crate) fn free_path(path: &Path, is_dir: bool) -> PathBuf {
    if !exists(path) {
        return path.to_path_buf();
    }
    let whole = path.file_name().unwrap_or_default().to_string_lossy();
    let (stem, extension) = match path.extension() {
        Some(extension) if !is_dir => (
            path.file_stem().unwrap_or_default().to_string_lossy(),
            format!(".{}", extension.to_string_lossy()),
        ),
        _ => (whole, String::new()),
    };
    let mut number = 2;
    loop {
        let candidate = path.with_file_name(format!("{stem} ({number}){extension}"));
        if !exists(&candidate) {
            return candidate;
        }
        number += 1;
    }
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn check(result: i32) -> io::Result<()> {
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// Renames on one volume. Fails if `to` exists (`fs::rename` would replace it).
fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    let (from, to) = (wide(from), wide(to));
    // SAFETY: both buffers are nul terminated and outlive the call.
    check(unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) })
}

/// Copies a file or folder tree. Never replaces anything; streams are kept.
pub(crate) fn copy_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    let kind = from.symlink_metadata()?.file_type();
    if kind.is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("Links are not supported yet: {}", from.display()),
        ));
    }
    if kind.is_dir() {
        if crate::paths::is_under(to, from) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "A folder cannot go inside itself",
            ));
        }
        fs::create_dir(to)?;
        for item in fs::read_dir(from)? {
            let item = item?;
            copy_no_replace(&item.path(), &to.join(item.file_name()))?;
        }
        Ok(())
    } else {
        let (from, to) = (wide(from), wide(to));
        // SAFETY: both buffers are nul terminated and outlive the call.
        check(unsafe { CopyFileW(from.as_ptr(), to.as_ptr(), 1) })
    }
}

/// Moves, also across volumes. Fails if `to` exists.
pub(crate) fn move_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    match rename_no_replace(from, to) {
        Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {
            // Remove the source only if the whole copy worked.
            copy_no_replace(from, to)?;
            if from.is_dir() {
                fs::remove_dir_all(from)
            } else {
                fs::remove_file(from)
            }
        }
        other => other,
    }
}
