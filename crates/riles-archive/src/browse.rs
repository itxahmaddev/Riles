//! Browsing an archive like a folder, and extracting what was selected in it.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::SystemTime;

use crate::extract::extract_selected;
use crate::{CancelToken, Entry, Error, ExtractOptions, ExtractReport, Progress, Result, list};

/// An item directly inside a folder of an archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Child {
    pub name: String,
    /// `/` separated path from the archive root, as taken by [`list_folder`] and
    /// [`extract_entries`].
    pub path: String,
    pub is_dir: bool,
    /// Uncompressed size; 0 for folders and when unknown (gz).
    pub size: u64,
    pub encrypted: bool,
    pub is_link: bool,
    /// `None` for a folder the archive only implies through the paths of its files.
    pub modified: Option<SystemTime>,
}

/// The parts of a path inside an archive, whichever separator it uses.
fn parts(path: &str) -> Vec<&str> {
    path.split(['/', '\\'])
        .filter(|part| !matches!(*part, "" | "."))
        .collect()
}

fn missing(path: &str) -> Error {
    Error::Invalid(format!("'{path}' is not in the archive"))
}

/// Lists the items directly inside `folder` (`""` is the root), folders first, then by name.
///
/// Folders that have no entry of their own are included. As with [`list`], entries with a `..`
/// segment are not shown.
pub fn list_folder(
    archive: &Path,
    folder: &str,
    password: Option<&str>,
    encoding: Option<&str>,
) -> Result<Vec<Child>> {
    children(&list(archive, password, encoding)?, folder)
}

fn children(entries: &[Entry], folder: &str) -> Result<Vec<Child>> {
    let prefix = parts(folder);
    let mut found = BTreeMap::<&str, Child>::new();
    let mut exists = prefix.is_empty();
    for entry in entries {
        let segments = parts(&entry.name);
        let Some(rest) = segments.strip_prefix(prefix.as_slice()) else {
            continue;
        };
        let Some(&name) = rest.first() else {
            exists |= entry.is_dir;
            continue;
        };
        exists = true;
        let own = rest.len() == 1;
        let is_dir = !own || entry.is_dir;
        let child = found.entry(name).or_insert_with(|| Child {
            name: name.to_owned(),
            path: segments[..=prefix.len()].join("/"),
            is_dir,
            size: 0,
            encrypted: false,
            is_link: false,
            modified: None,
        });
        child.is_dir |= is_dir;
        if own {
            child.size = if child.is_dir { 0 } else { entry.size };
            child.encrypted = entry.encrypted;
            child.is_link = entry.is_link;
            child.modified = entry.modified;
        } else {
            child.size = 0;
        }
    }
    if !exists {
        return Err(missing(folder));
    }
    let mut children: Vec<Child> = found.into_values().collect();
    // Stable, so names stay sorted within folders and within files.
    children.sort_by_key(|child| !child.is_dir);
    Ok(children)
}

/// Extracts the selected files and folders (paths as in [`Child::path`]) into `destination`.
///
/// Each one arrives under its own name: selecting `a/b` creates `destination/b`. The rules of
/// [`extract`](crate::extract) apply to every selected entry: nothing is overwritten, unsafe
/// entries are rejected before anything is written, and links are never created.
pub fn extract_entries<S: AsRef<str>>(
    archive: &Path,
    selected: &[S],
    destination: &Path,
    options: &ExtractOptions,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(&Progress),
) -> Result<ExtractReport> {
    cancel.check()?;
    let wanted: Vec<Vec<&str>> = selected.iter().map(|s| parts(s.as_ref())).collect();
    if wanted.is_empty() || wanted.iter().any(|w| w.is_empty() || w.contains(&"..")) {
        return Err(Error::Invalid("nothing valid is selected".into()));
    }
    let entries = list(
        archive,
        options.password.as_deref(),
        options.encoding.as_deref(),
    )?;
    for (path, selected) in wanted.iter().zip(selected) {
        if !entries.iter().any(|e| parts(&e.name).starts_with(path)) {
            return Err(missing(selected.as_ref()));
        }
    }
    let select = |name: &str| {
        let segments = parts(name);
        // The outermost selection wins, so nothing is written twice.
        let depth = wanted
            .iter()
            .filter(|w| segments.starts_with(w))
            .map(Vec::len)
            .min()?;
        Some(segments[depth - 1..].join("/"))
    };
    extract_selected(archive, destination, options, cancel, progress, &select)
}
