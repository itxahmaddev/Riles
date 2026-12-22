//! File operations. None of them overwrite an existing item.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

fn check_name(name: &str) -> io::Result<()> {
    let invalid = name.trim().is_empty()
        || name == "."
        || name == ".."
        || name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']);
    if invalid {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "That name is not allowed",
        ));
    }
    Ok(())
}

/// Renames without ever replacing: it fails if `to` exists, even if it appeared just now.
/// (`fs::rename` would replace a file.)
#[cfg(windows)]
fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;
    let (from, to) = (wide(from)?, wide(to)?);
    // SAFETY: both strings are terminated and live through the call.
    match unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } {
        0 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}

/// Copies one file, failing if `to` exists.
#[cfg(windows)]
fn copy_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    use windows_sys::Win32::Storage::FileSystem::CopyFileW;
    let (from, to) = (wide(from)?, wide(to)?);
    // SAFETY: both strings are terminated and live through the call.
    match unsafe { CopyFileW(from.as_ptr(), to.as_ptr(), 1) } {
        0 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}

/// A terminated UTF-16 path; `absolute` also lifts the 260 character limit where possible.
#[cfg(windows)]
fn wide(path: &Path) -> io::Result<Vec<u16>> {
    use std::os::windows::ffi::OsStrExt;
    let path = std::path::absolute(path)?;
    let text = path.as_os_str();
    let mut wide: Vec<u16> = text.encode_wide().collect();
    let drive = wide.get(1) == Some(&u16::from(b':'));
    if wide.len() >= 240 && drive {
        wide.splice(0..0, r"\\?\".encode_utf16());
    }
    wide.push(0);
    Ok(wide)
}

#[cfg(not(windows))]
fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    if to.symlink_metadata().is_ok() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::rename(from, to)
}

#[cfg(not(windows))]
fn copy_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    let mut source = fs::File::open(from)?;
    io::copy(&mut source, &mut fs::File::create_new(to)?).map(drop)
}

/// Returns `folder/name`, or `folder/name (2)` and so on if it is taken.
fn free_path(folder: &Path, name: &Path) -> PathBuf {
    let mut candidate = folder.join(name);
    let stem = name.file_stem().unwrap_or_default().to_string_lossy();
    let extension = name
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()));
    let mut number = 2;
    while candidate.symlink_metadata().is_ok() {
        candidate = folder.join(format!(
            "{stem} ({number}){}",
            extension.as_deref().unwrap_or("")
        ));
        number += 1;
    }
    candidate
}

pub fn create_folder(parent: &Path, name: &str) -> io::Result<PathBuf> {
    check_name(name)?;
    let path = free_path(parent, Path::new(name));
    fs::create_dir(&path)?;
    Ok(path)
}

pub fn rename(path: &Path, new_name: &str) -> io::Result<PathBuf> {
    check_name(new_name)?;
    let target = path.with_file_name(new_name);
    // A change of letter case only is allowed: the "existing" item is this one.
    rename_no_replace(path, &target)?;
    Ok(target)
}

/// Sends items to the Recycle Bin.
pub fn trash_items(paths: &[PathBuf]) -> io::Result<()> {
    trash::delete_all(paths).map_err(io::Error::other)
}

fn destination_for(source: &Path, folder: &Path) -> io::Result<PathBuf> {
    let name = source
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "A drive cannot be copied"))?;
    if folder.canonicalize()?.starts_with(source.canonicalize()?) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "A folder cannot go inside itself",
        ));
    }
    Ok(free_path(folder, Path::new(name)))
}

fn copy_tree(source: &Path, target: &Path) -> io::Result<()> {
    let kind = source.symlink_metadata()?.file_type();
    if kind.is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("Links are not supported yet: {}", source.display()),
        ));
    }
    if kind.is_dir() {
        fs::create_dir(target)?;
        for item in fs::read_dir(source)? {
            let item = item?;
            copy_tree(&item.path(), &target.join(item.file_name()))?;
        }
    } else {
        copy_no_replace(source, target)?;
    }
    Ok(())
}

pub fn copy_into(source: &Path, folder: &Path) -> io::Result<PathBuf> {
    let target = destination_for(source, folder)?;
    copy_tree(source, &target)?;
    Ok(target)
}

pub fn move_into(source: &Path, folder: &Path) -> io::Result<PathBuf> {
    if source.parent() == Some(folder) {
        return Ok(source.to_path_buf());
    }
    let target = destination_for(source, folder)?;
    match rename_no_replace(source, &target) {
        Ok(()) => Ok(target),
        // Another drive: copy everything, and remove the source only if that fully worked.
        Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {
            copy_tree(source, &target)?;
            if source.is_dir() {
                fs::remove_dir_all(source)?;
            } else {
                fs::remove_file(source)?;
            }
            Ok(target)
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("riles-{tag}-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn copy_keeps_both_files() {
        let root = scratch("copy");
        fs::write(root.join("a.txt"), "one").unwrap();
        let copy = copy_into(&root.join("a.txt"), &root).unwrap();
        assert_eq!(copy, root.join("a (2).txt"));
        assert_eq!(fs::read_to_string(copy).unwrap(), "one");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rename_never_overwrites() {
        let root = scratch("rename");
        fs::write(root.join("a.txt"), "one").unwrap();
        fs::write(root.join("b.txt"), "two").unwrap();
        assert!(rename(&root.join("a.txt"), "b.txt").is_err());
        assert_eq!(fs::read_to_string(root.join("b.txt")).unwrap(), "two");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn folder_cannot_go_inside_itself() {
        let root = scratch("self");
        fs::create_dir_all(root.join("x/y")).unwrap();
        assert!(copy_into(&root.join("x"), &root.join("x/y")).is_err());
        assert!(move_into(&root.join("x"), &root.join("x/y")).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
