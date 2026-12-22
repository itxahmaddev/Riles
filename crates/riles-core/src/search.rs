use crate::list::Entry;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Searches `root` and every folder below it on all CPU cores.
///
/// `found` receives matches in batches, one per folder, while the search runs.
/// Links and junctions are not followed, so the search cannot loop.
pub fn search(root: &Path, query: &str, cancel: &AtomicBool, found: &(dyn Fn(Vec<Entry>) + Sync)) {
    let needle = query.to_lowercase();
    if needle.is_empty() {
        return;
    }
    rayon::scope(|scope| walk(scope, root.to_path_buf(), &needle, cancel, found));
}

fn walk<'a>(
    scope: &rayon::Scope<'a>,
    folder: PathBuf,
    needle: &str,
    cancel: &'a AtomicBool,
    found: &'a (dyn Fn(Vec<Entry>) + Sync),
) {
    if cancel.load(Ordering::Relaxed) {
        return;
    }
    let Ok(items) = fs::read_dir(folder) else {
        return;
    };
    let mut matches = Vec::new();
    for item in items.flatten() {
        if item.file_type().is_ok_and(|t| t.is_dir()) {
            let path = item.path();
            let needle = needle.to_owned();
            scope.spawn(move |scope| walk(scope, path, &needle, cancel, found));
        }
        if item
            .file_name()
            .to_string_lossy()
            .to_lowercase()
            .contains(needle)
        {
            matches.extend(Entry::from_dir_entry(&item));
        }
    }
    if !matches.is_empty() && !cancel.load(Ordering::Relaxed) {
        found(matches);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn finds_names_in_subfolders() {
        let root = std::env::temp_dir().join(format!("riles-search-{}", std::process::id()));
        fs::create_dir_all(root.join("sub/deeper")).unwrap();
        fs::write(root.join("sub/deeper/Report.txt"), "x").unwrap();
        fs::write(root.join("other.txt"), "x").unwrap();

        let hits = Mutex::new(Vec::new());
        search(&root, "report", &AtomicBool::new(false), &|batch| {
            hits.lock().unwrap().extend(batch);
        });

        let hits = hits.into_inner().unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].name, "Report.txt");
        fs::remove_dir_all(root).unwrap();
    }
}
