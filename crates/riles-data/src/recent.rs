//! Recently opened files and folders, newest first.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::{Store, paths};

const FILE: &str = "recent.json";

/// Files and folders are each limited to this many entries.
pub const MAX_RECENT: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentItem {
    pub path: PathBuf,
    /// Milliseconds since 1970-01-01 UTC.
    pub opened_ms: u64,
}

impl RecentItem {
    /// The file name, without its extension when extensions are hidden.
    pub fn display_name(&self, show_extensions: bool) -> String {
        let name = if show_extensions {
            self.path.file_name()
        } else {
            self.path.file_stem()
        };
        name.unwrap_or(self.path.as_os_str())
            .to_string_lossy()
            .into_owned()
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Lists {
    files: Vec<RecentItem>,
    folders: Vec<RecentItem>,
}

pub struct RecentItems {
    store: Store,
    lists: Lists,
}

fn push(list: &mut Vec<RecentItem>, path: &Path) {
    list.retain(|item| !paths::same(&item.path, path));
    let opened_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| {
            u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
        });
    list.insert(
        0,
        RecentItem {
            path: path.to_path_buf(),
            opened_ms,
        },
    );
    list.truncate(MAX_RECENT);
}

impl RecentItems {
    pub fn open(store: &Store) -> io::Result<Self> {
        Ok(Self {
            store: store.clone(),
            lists: store.load(FILE)?.unwrap_or_default(),
        })
    }

    pub fn files(&self) -> &[RecentItem] {
        &self.lists.files
    }

    pub fn folders(&self) -> &[RecentItem] {
        &self.lists.folders
    }

    pub fn add_file(&mut self, path: &Path) -> io::Result<()> {
        push(&mut self.lists.files, path);
        self.save()
    }

    pub fn add_folder(&mut self, path: &Path) -> io::Result<()> {
        push(&mut self.lists.folders, path);
        self.save()
    }

    /// Removes the entry from both lists. The item on disk is not touched.
    pub fn remove(&mut self, path: &Path) -> io::Result<()> {
        for list in [&mut self.lists.files, &mut self.lists.folders] {
            list.retain(|item| !paths::same(&item.path, path));
        }
        self.save()
    }

    pub fn clear(&mut self) -> io::Result<()> {
        self.lists = Lists::default();
        self.save()
    }

    fn save(&self) -> io::Result<()> {
        self.store.save(FILE, &self.lists)
    }
}
