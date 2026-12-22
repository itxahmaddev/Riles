//! Turning untrusted entry names into paths that stay inside the destination.

use std::path::{Path, PathBuf};

use crate::{Error, Result};

fn unsafe_entry(entry: &str, reason: &'static str) -> Error {
    Error::Unsafe {
        entry: entry.to_owned(),
        reason,
    }
}

const RESERVED: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Makes one path segment valid on Windows.
fn sanitize(segment: &str) -> String {
    let mut clean: String = segment
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    // Windows drops trailing dots and spaces.
    clean.truncate(clean.trim_end_matches(['.', ' ']).len());
    let base = clean.split('.').next().unwrap_or_default().trim_end();
    if RESERVED.iter().any(|r| base.eq_ignore_ascii_case(r)) {
        clean.insert(0, '_');
    }
    clean
}

/// Relative path of an entry. An empty path means the destination itself (a "./" entry).
pub(crate) fn relative_path(entry: &str) -> Result<PathBuf> {
    if entry.starts_with(['/', '\\']) {
        return Err(unsafe_entry(entry, "absolute path"));
    }
    let mut path = PathBuf::new();
    for segment in entry.split(['/', '\\']) {
        match segment {
            "" | "." => continue,
            ".." => return Err(unsafe_entry(entry, "parent directory segment")),
            _ => {}
        }
        let bytes = segment.as_bytes();
        if path.as_os_str().is_empty()
            && bytes.len() >= 2
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
        {
            return Err(unsafe_entry(entry, "drive letter"));
        }
        let clean = sanitize(segment);
        if clean.is_empty() {
            return Err(unsafe_entry(entry, "name made of dots or spaces"));
        }
        path.push(clean);
    }
    Ok(path)
}

/// Fails if a link (symlink or junction) already exists on the way to `relative` under `root`.
pub(crate) fn check_no_links(root: &Path, relative: &Path, entry: &str) -> Result<()> {
    let mut current = root.to_path_buf();
    for part in relative.components() {
        current.push(part);
        match current.symlink_metadata() {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(unsafe_entry(
                    entry,
                    "goes through a link in the destination",
                ));
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

/// Fails if a link stored in the archive points outside the destination.
/// `from_root` is true for hard links, whose target is relative to the archive root.
pub(crate) fn check_link_target(entry: &str, target: &str, from_root: bool) -> Result<()> {
    let escapes = || unsafe_entry(entry, "link escapes the destination");
    let bytes = target.as_bytes();
    if target.starts_with(['/', '\\']) || (bytes.len() >= 2 && bytes[1] == b':') {
        return Err(escapes());
    }
    let mut depth = if from_root {
        0
    } else {
        relative_path(entry)?.components().count().saturating_sub(1)
    };
    for segment in target.split(['/', '\\']) {
        match segment {
            "" | "." => {}
            ".." => depth = depth.checked_sub(1).ok_or_else(escapes)?,
            _ => depth += 1,
        }
    }
    Ok(())
}
