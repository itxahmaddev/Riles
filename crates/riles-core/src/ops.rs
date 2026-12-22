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
    let same_item = path
        .file_name()
        .is_some_and(|old| old.to_string_lossy().to_lowercase() == new_name.to_lowercase());
    // fs::rename replaces existing files on Windows, so check first.
    if !same_item && target.symlink_metadata().is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "That name is already used",
        ));
    }
    fs::rename(path, &target)?;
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
        fs::copy(source, target)?;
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
    match fs::rename(source, &target) {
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
