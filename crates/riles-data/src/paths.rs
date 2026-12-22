//! Case-insensitive path comparison, as Windows does it.

use std::path::{Path, PathBuf};

/// Comparison key: one kind of separator, no trailing separator, lower case.
pub(crate) fn key(path: &Path) -> String {
    path.to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

pub(crate) fn same(a: &Path, b: &Path) -> bool {
    key(a) == key(b)
}

/// True if `path` is `folder` or anything inside it.
pub(crate) fn is_under(path: &Path, folder: &Path) -> bool {
    let (path, folder) = (key(path), key(folder));
    path.strip_prefix(&folder)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
}

/// Moves `path` from inside `old` to the same place inside `new`.
pub(crate) fn rebase(path: &Path, old: &Path, new: &Path) -> Option<PathBuf> {
    if !is_under(path, old) {
        return None;
    }
    let mut result = new.to_path_buf();
    result.extend(path.components().skip(old.components().count()));
    Some(result)
}
