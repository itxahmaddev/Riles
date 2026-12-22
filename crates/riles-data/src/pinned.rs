//! Folders pinned to the sidebar, in the user's order.

use std::io;
use std::path::{Path, PathBuf};

use crate::{Store, paths};

const FILE: &str = "pinned.json";

pub struct PinnedFolders {
    store: Store,
    folders: Vec<PathBuf>,
}

impl PinnedFolders {
    pub fn open(store: &Store) -> io::Result<Self> {
        Ok(Self {
            store: store.clone(),
            folders: store.load(FILE)?.unwrap_or_default(),
        })
    }

    pub fn all(&self) -> &[PathBuf] {
        &self.folders
    }

    pub fn is_pinned(&self, folder: &Path) -> bool {
        self.folders.iter().any(|item| paths::same(item, folder))
    }

    /// Appends. Returns `false` if it was already pinned.
    pub fn pin(&mut self, folder: &Path) -> io::Result<bool> {
        if folder.as_os_str().is_empty() || self.is_pinned(folder) {
            return Ok(false);
        }
        self.folders.push(folder.to_path_buf());
        self.save()?;
        Ok(true)
    }

    pub fn unpin(&mut self, folder: &Path) -> io::Result<bool> {
        let before = self.folders.len();
        self.folders.retain(|item| !paths::same(item, folder));
        if self.folders.len() == before {
            return Ok(false);
        }
        self.save()?;
        Ok(true)
    }

    /// Replaces the whole list, for drag reordering. Drops blanks and duplicates.
    pub fn set_all(&mut self, folders: &[PathBuf]) -> io::Result<()> {
        self.folders.clear();
        for folder in folders {
            if !folder.as_os_str().is_empty() && !self.is_pinned(folder) {
                self.folders.push(folder.clone());
            }
        }
        self.save()
    }

    /// Call after a rename or move so pins keep pointing at their folders.
    pub fn moved(&mut self, old: &Path, new: &Path) -> io::Result<()> {
        let mut changed = false;
        for folder in &mut self.folders {
            if let Some(path) = paths::rebase(folder, old, new) {
                *folder = path;
                changed = true;
            }
        }
        if changed { self.save() } else { Ok(()) }
    }

    fn save(&self) -> io::Result<()> {
        self.store.save(FILE, &self.folders)
    }
}
