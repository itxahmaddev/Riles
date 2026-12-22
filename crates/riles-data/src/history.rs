//! Undo and redo of file operations. Neither ever overwrites: if a name is
//! taken, the item gets a free one such as `name (2)`.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{Store, fsx, paths};

const FILE: &str = "history.json";

/// Older entries are dropped beyond this.
pub const MAX_HISTORY: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OperationKind {
    CreateNew,
    CreateLink,
    Rename,
    Copy,
    Move,
    Extract,
    Recycle,
    Restore,
    Delete,
}

/// What `source` and `destination` mean depends on the operation; use the
/// [`Operation`] constructors. A "bin path" is whatever [`Shell::recycle`] returned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub source: PathBuf,
    pub destination: PathBuf,
}

/// One user action, possibly on several items.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Operation {
    pub kind: OperationKind,
    pub items: Vec<Item>,
}

impl Operation {
    fn pairs(kind: OperationKind, pairs: Vec<(PathBuf, PathBuf)>) -> Self {
        let items = pairs
            .into_iter()
            .map(|(source, destination)| Item {
                source,
                destination,
            })
            .collect();
        Self { kind, items }
    }

    fn single(kind: OperationKind, paths: Vec<PathBuf>) -> Self {
        Self::pairs(kind, paths.into_iter().map(|p| (p.clone(), p)).collect())
    }

    /// New files or folders.
    pub fn create_new(created: Vec<PathBuf>) -> Self {
        Self::single(OperationKind::CreateNew, created)
    }

    /// `(target, link)` pairs.
    pub fn create_link(pairs: Vec<(PathBuf, PathBuf)>) -> Self {
        Self::pairs(OperationKind::CreateLink, pairs)
    }

    /// `(old path, new path)` pairs.
    pub fn rename(pairs: Vec<(PathBuf, PathBuf)>) -> Self {
        Self::pairs(OperationKind::Rename, pairs)
    }

    /// `(original, copy)` pairs.
    pub fn copy(pairs: Vec<(PathBuf, PathBuf)>) -> Self {
        Self::pairs(OperationKind::Copy, pairs)
    }

    /// `(old path, new path)` pairs.
    pub fn move_items(pairs: Vec<(PathBuf, PathBuf)>) -> Self {
        Self::pairs(OperationKind::Move, pairs)
    }

    /// Cannot be undone.
    pub fn extract(extracted: Vec<PathBuf>) -> Self {
        Self::single(OperationKind::Extract, extracted)
    }

    /// `(original path, bin path)` pairs.
    pub fn recycle(pairs: Vec<(PathBuf, PathBuf)>) -> Self {
        Self::pairs(OperationKind::Recycle, pairs)
    }

    /// `(bin path, restored path)` pairs.
    pub fn restore(pairs: Vec<(PathBuf, PathBuf)>) -> Self {
        Self::pairs(OperationKind::Restore, pairs)
    }

    /// Permanent deletion. Cannot be undone.
    pub fn delete(deleted: Vec<PathBuf>) -> Self {
        Self::single(OperationKind::Delete, deleted)
    }
}

/// Windows shell actions that undo and redo need; the app provides them.
pub trait Shell {
    /// Sends an item to the Recycle Bin and returns its path there.
    fn recycle(&self, path: &Path) -> io::Result<PathBuf>;
    /// Brings a binned item back to `to`, which is free. Must not overwrite.
    fn restore(&self, bin_path: &Path, to: &Path) -> io::Result<()>;
    /// Creates a shortcut at `link`, which is free.
    fn create_link(&self, target: &Path, link: &Path) -> io::Result<()>;
}

/// The result of one undo or redo.
#[derive(Debug)]
pub struct Report {
    pub kind: OperationKind,
    /// `(from, to)` for every item that changed place, so that tags, pins and
    /// layout preferences can follow. `to` is empty for a recycled item.
    pub changes: Vec<(PathBuf, Option<PathBuf>)>,
    /// Items that could not be processed, with the reason.
    pub failures: Vec<(PathBuf, io::Error)>,
    /// The files changed but the history could not be written to disk.
    pub save_error: Option<io::Error>,
}

#[derive(Default, Serialize, Deserialize)]
struct Data {
    entries: Vec<Operation>,
    /// How many entries are currently applied.
    applied: usize,
}

pub struct History {
    store: Store,
    data: Data,
}

#[derive(Clone, Copy, PartialEq)]
enum Direction {
    Undo,
    Redo,
}

type Change = Option<(PathBuf, Option<PathBuf>)>;

/// The wanted path, or a free variant if something else is there.
fn target(wanted: &Path, moving: &Path) -> PathBuf {
    // Changing only the letter case finds the item itself.
    if paths::same(wanted, moving) {
        wanted.to_path_buf()
    } else {
        fsx::free_path(wanted, moving.is_dir())
    }
}

fn apply(
    kind: OperationKind,
    direction: Direction,
    item: &mut Item,
    shell: &dyn Shell,
) -> io::Result<Change> {
    use Direction::{Redo, Undo};
    use OperationKind::*;

    let change = match (kind, direction) {
        (CreateNew, Undo) => {
            item.source = shell.recycle(&item.destination)?;
            (item.destination.clone(), None)
        }
        (Copy | CreateLink, Undo) => {
            shell.recycle(&item.destination)?;
            (item.destination.clone(), None)
        }
        (CreateNew, Redo) => {
            let to = fsx::free_path(&item.destination, false);
            shell.restore(&item.source, &to)?;
            item.destination = to.clone();
            (item.source.clone(), Some(to))
        }
        (Copy, Redo) => {
            let to = fsx::free_path(&item.destination, item.source.is_dir());
            fsx::copy_no_replace(&item.source, &to)?;
            item.destination = to.clone();
            (item.source.clone(), Some(to))
        }
        (CreateLink, Redo) => {
            let to = fsx::free_path(&item.destination, false);
            shell.create_link(&item.source, &to)?;
            item.destination = to.clone();
            (item.source.clone(), Some(to))
        }
        (Rename | Move, Undo) => {
            let back = target(&item.source, &item.destination);
            fsx::move_no_replace(&item.destination, &back)?;
            item.source = back.clone();
            (item.destination.clone(), Some(back))
        }
        (Rename | Move, Redo) => {
            let to = target(&item.destination, &item.source);
            fsx::move_no_replace(&item.source, &to)?;
            item.destination = to.clone();
            (item.source.clone(), Some(to))
        }
        (Recycle, Undo) => {
            let back = fsx::free_path(&item.source, false);
            shell.restore(&item.destination, &back)?;
            item.source = back.clone();
            (item.destination.clone(), Some(back))
        }
        (Recycle, Redo) => {
            item.destination = shell.recycle(&item.source)?;
            (item.source.clone(), None)
        }
        (Restore, Undo) => {
            item.source = shell.recycle(&item.destination)?;
            (item.destination.clone(), None)
        }
        (Restore, Redo) => {
            let to = fsx::free_path(&item.destination, false);
            shell.restore(&item.source, &to)?;
            item.destination = to.clone();
            (item.source.clone(), Some(to))
        }
        (Extract | Delete, _) => return Ok(None),
    };
    Ok(Some(change))
}

impl History {
    pub fn open(store: &Store) -> io::Result<Self> {
        let mut data: Data = store.load(FILE)?.unwrap_or_default();
        data.applied = data.applied.min(data.entries.len());
        Ok(Self {
            store: store.clone(),
            data,
        })
    }

    /// The operation that [`Self::undo`] would reverse.
    pub fn next_undo(&self) -> Option<&Operation> {
        self.data.entries.get(self.data.applied.checked_sub(1)?)
    }

    /// The operation that [`Self::redo`] would repeat.
    pub fn next_redo(&self) -> Option<&Operation> {
        self.data.entries.get(self.data.applied)
    }

    /// Records a finished operation. Anything that could be redone is dropped.
    pub fn add(&mut self, operation: Operation) -> io::Result<()> {
        if operation.items.is_empty() {
            return Ok(());
        }
        self.data.entries.truncate(self.data.applied);
        self.data.entries.push(operation);
        let excess = self.data.entries.len().saturating_sub(MAX_HISTORY);
        self.data.entries.drain(..excess);
        self.data.applied = self.data.entries.len();
        self.save()
    }

    pub fn clear(&mut self) -> io::Result<()> {
        self.data = Data::default();
        self.save()
    }

    /// Returns `None` if there is nothing to undo.
    pub fn undo(&mut self, shell: &dyn Shell) -> Option<Report> {
        let at = self.data.applied.checked_sub(1)?;
        Some(self.run(at, Direction::Undo, shell))
    }

    /// Returns `None` if there is nothing to redo.
    pub fn redo(&mut self, shell: &dyn Shell) -> Option<Report> {
        let at = self.data.applied;
        (at < self.data.entries.len()).then(|| self.run(at, Direction::Redo, shell))
    }

    /// Items that fail are reported and leave the entry. If all fail, the entry
    /// stays for another try, unless none of the items exist any more.
    fn run(&mut self, at: usize, direction: Direction, shell: &dyn Shell) -> Report {
        let kind = self.data.entries[at].kind;
        let mut items = self.data.entries[at].items.clone();
        if direction == Direction::Undo {
            items.reverse();
        }

        let mut done = Vec::new();
        let mut changes = Vec::new();
        let mut failures = Vec::new();
        for mut item in items {
            match apply(kind, direction, &mut item, shell) {
                Ok(change) => {
                    changes.extend(change);
                    done.push(item);
                }
                Err(error) => {
                    let path = match (kind, direction) {
                        (OperationKind::Recycle, Direction::Redo) => item.source,
                        (OperationKind::Rename | OperationKind::Move, Direction::Redo) => {
                            item.source
                        }
                        _ => item.destination,
                    };
                    failures.push((path, error));
                }
            }
        }

        if !done.is_empty() {
            if direction == Direction::Undo {
                done.reverse();
                self.data.applied = at;
            } else {
                self.data.applied = at + 1;
            }
            self.data.entries[at].items = done;
        } else if failures
            .iter()
            .all(|(_, error)| error.kind() == io::ErrorKind::NotFound)
        {
            self.data.entries.remove(at);
            if direction == Direction::Undo {
                self.data.applied = at;
            }
        }

        Report {
            kind,
            changes,
            failures,
            save_error: self.save().err(),
        }
    }

    fn save(&self) -> io::Result<()> {
        self.store.save(FILE, &self.data)
    }
}
