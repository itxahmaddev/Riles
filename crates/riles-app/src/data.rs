//! Tags, pinned folders, recent files and folder layouts. One thread owns the stores, so
//! they are never read or written on the UI thread.

use crate::settings::Layout;
use crate::tasks::{Message, Reply};
use riles_core::{Entry, SortKey};
use riles_data::Store;
use riles_data::layout::{LayoutMode, LayoutStore, SortDirection, SortOption};
use riles_data::pinned::PinnedFolders;
use riles_data::recent::RecentItems;
use riles_data::tags::{Tag, TagIndex, TagList, read_file_tags};
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;

pub enum Request {
    Open {
        store: Store,
        /// Pinned if nothing was ever saved.
        pins: Vec<PathBuf>,
        default_layout: Layout,
    },
    Pin(PathBuf),
    Unpin(PathBuf),
    AddRecent(PathBuf),
    RemoveRecent(PathBuf),
    ClearRecent,
    /// Puts a tag on the items, or takes it off.
    SetTag {
        paths: Vec<PathBuf>,
        id: String,
        on: bool,
    },
    ClearTags(Vec<PathBuf>),
    CreateTag {
        name: String,
        color: String,
    },
    EditTag {
        id: String,
        name: String,
        color: String,
    },
    /// Removes the tag and takes it off every file known to have it.
    DeleteTag(String),
    /// The tags found on listed items.
    TagsRead(Vec<(PathBuf, Vec<String>)>),
    /// Lists the files that have the tag called `name`.
    ListTag {
        id: u64,
        name: String,
        sorted_by: (SortKey, bool),
    },
    GetLayout {
        id: u64,
        folder: PathBuf,
    },
    SetLayout {
        folder: PathBuf,
        layout: Layout,
        sorted_by: (SortKey, bool),
    },
    DefaultLayout(Layout),
    /// Items that were renamed or moved (`Some`) or sent away (`None`).
    Changed(Vec<(PathBuf, Option<PathBuf>)>),
}

/// Everything the views show from the stores.
pub struct Snapshot {
    pub tags: Vec<Tag>,
    pub tagged: Vec<(PathBuf, Vec<String>)>,
    pub pinned: Vec<PathBuf>,
    pub recent: Vec<PathBuf>,
}

/// How a folder was left.
pub struct FolderView {
    pub layout: Layout,
    pub sort_key: SortKey,
    pub ascending: bool,
}

struct Data {
    tags: TagList,
    index: TagIndex,
    pinned: PinnedFolders,
    recent: RecentItems,
    layouts: LayoutStore,
}

fn mode(layout: Layout) -> LayoutMode {
    match layout {
        Layout::Details => LayoutMode::Details,
        Layout::List => LayoutMode::List,
        Layout::Grid => LayoutMode::Grid,
        Layout::Columns => LayoutMode::Columns,
    }
}

impl Data {
    fn open(store: &Store, pins: &[PathBuf]) -> io::Result<Self> {
        let first_run = !store.dir().join("pinned.json").exists();
        let mut pinned = PinnedFolders::open(store)?;
        if first_run {
            pinned.set_all(pins)?;
        }
        Ok(Self {
            tags: TagList::open(store)?,
            index: TagIndex::open(store)?,
            pinned,
            recent: RecentItems::open(store)?,
            layouts: LayoutStore::open(store)?,
        })
    }

    fn snapshot(&self) -> Message {
        Message::Data(Snapshot {
            tags: self.tags.all().to_vec(),
            tagged: self
                .index
                .all()
                .iter()
                .map(|file| (file.path.clone(), file.tags.clone()))
                .collect(),
            pinned: self.pinned.all().to_vec(),
            recent: self.recent.files().iter().map(|i| i.path.clone()).collect(),
        })
    }

    fn folder_view(&self, folder: &Path) -> Option<FolderView> {
        if !self.layouts.has_own(folder) {
            return None;
        }
        let saved = self.layouts.get(folder);
        Some(FolderView {
            layout: match saved.mode {
                LayoutMode::List => Layout::List,
                LayoutMode::Grid | LayoutMode::Cards => Layout::Grid,
                LayoutMode::Columns => Layout::Columns,
                LayoutMode::Details | LayoutMode::Adaptive => Layout::Details,
            },
            sort_key: match saved.sort {
                SortOption::DateModified => SortKey::Modified,
                SortOption::FileType => SortKey::Kind,
                SortOption::Size => SortKey::Size,
                _ => SortKey::Name,
            },
            ascending: saved.sort_direction == SortDirection::Ascending,
        })
    }

    fn save_view(
        &mut self,
        folder: &Path,
        layout: Layout,
        sorted_by: (SortKey, bool),
    ) -> io::Result<()> {
        let mut saved = self.layouts.get(folder);
        saved.mode = mode(layout);
        saved.adaptive_overridden = true;
        saved.sort = match sorted_by.0 {
            SortKey::Name => SortOption::Name,
            SortKey::Modified => SortOption::DateModified,
            SortKey::Kind => SortOption::FileType,
            SortKey::Size => SortOption::Size,
        };
        saved.sort_direction = if sorted_by.1 {
            SortDirection::Ascending
        } else {
            SortDirection::Descending
        };
        self.layouts.set(folder, saved)
    }

    /// Adds or removes one tag on each item; returns what went wrong.
    fn set_tag(&mut self, paths: &[PathBuf], id: &str, on: bool) -> Vec<String> {
        let mut errors = Vec::new();
        for path in paths {
            let result = read_file_tags(path).and_then(|mut ids| {
                ids.retain(|tag| tag != id);
                if on {
                    ids.push(id.to_owned());
                }
                self.index.set_tags(path, &ids)
            });
            if let Err(error) = result {
                errors.push(tag_error(path, &error));
            }
        }
        errors
    }

    /// Removes the definition, then the tag on the files; returns what went wrong.
    fn delete_tag(&mut self, id: &str) -> io::Result<Vec<String>> {
        if !self.tags.delete(id)? {
            return Ok(Vec::new());
        }
        let failed = self.index.untag_all(id)?;
        Ok(failed
            .iter()
            .map(|(path, error)| tag_error(path, error))
            .collect())
    }

    /// Returns whether the index changed.
    fn tags_read(&mut self, found: &[(PathBuf, Vec<String>)]) -> bool {
        let known: HashMap<PathBuf, Vec<String>> = self
            .index
            .all()
            .iter()
            .map(|file| (file.path.clone(), file.tags.clone()))
            .collect();
        let mut changed = false;
        for (path, ids) in found {
            let before = known.get(path).map(Vec::as_slice).unwrap_or_default();
            if ids != before && self.index.refresh(path).is_ok() {
                changed = true;
            }
        }
        changed
    }

    fn changed(&mut self, changes: &[(PathBuf, Option<PathBuf>)]) -> io::Result<()> {
        for (old, new) in changes {
            match new {
                Some(new) if new != old => {
                    self.index.moved(old, new)?;
                    self.pinned.moved(old, new)?;
                    self.layouts.moved(old, new)?;
                }
                Some(_) => {}
                None => self.index.removed(old)?,
            }
        }
        Ok(())
    }

    fn tagged_entries(&self, name: &str) -> Vec<Entry> {
        let mut seen = HashSet::new();
        self.tags
            .by_name(name)
            .flat_map(|tag| self.index.with_tag(&tag.id))
            .filter(|file| seen.insert(file.path.clone()))
            .filter_map(|file| riles_core::entry(&file.path))
            .collect()
    }
}

fn tag_error(path: &Path, error: &io::Error) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    format!("Cannot tag {}: {error}", name.to_string_lossy())
}

/// The data thread. Requests before a successful `Open` are ignored.
pub fn serve(requests: Receiver<Request>, reply: Reply) {
    let mut data: Option<Data> = None;
    for request in requests {
        if let Request::Open {
            store,
            pins,
            default_layout,
        } = request
        {
            match Data::open(&store, &pins) {
                Ok(mut opened) => {
                    report(
                        &reply,
                        opened.layouts.set_default_mode(mode(default_layout)),
                    );
                    reply.send(opened.snapshot());
                    data = Some(opened);
                }
                Err(error) => reply.send(Message::Error(format!(
                    "Tags, pins and recent files are unavailable: {error}"
                ))),
            }
            continue;
        }
        let Some(data) = &mut data else {
            // A tag view must still finish loading.
            if let Request::ListTag { id, sorted_by, .. } = request {
                reply.send(Message::Listed {
                    id,
                    sorted_by,
                    result: Ok(Vec::new()),
                });
            }
            continue;
        };
        let changed = match request {
            Request::Open { .. } => false,
            Request::Pin(folder) => report(&reply, data.pinned.pin(&folder)),
            Request::Unpin(folder) => report(&reply, data.pinned.unpin(&folder)),
            Request::AddRecent(path) => report(&reply, data.recent.add_file(&path)),
            Request::RemoveRecent(path) => report(&reply, data.recent.remove(&path)),
            Request::ClearRecent => report(&reply, data.recent.clear()),
            Request::SetTag { paths, id, on } => {
                let errors = data.set_tag(&paths, &id, on);
                if !errors.is_empty() {
                    reply.send(Message::Error(errors.join("; ")));
                }
                true
            }
            Request::ClearTags(paths) => {
                for path in &paths {
                    if let Err(error) = data.index.set_tags(path, &[]) {
                        reply.send(Message::Error(tag_error(path, &error)));
                    }
                }
                true
            }
            Request::CreateTag { name, color } => report(&reply, data.tags.create(&name, &color)),
            Request::EditTag { id, name, color } => {
                report(&reply, data.tags.edit(&id, &name, &color))
            }
            Request::DeleteTag(id) => {
                match data.delete_tag(&id) {
                    Ok(errors) if errors.is_empty() => {}
                    Ok(errors) => reply.send(Message::Error(errors.join("; "))),
                    Err(error) => {
                        reply.send(Message::Error(format!("Could not delete the tag: {error}")));
                    }
                }
                true
            }
            Request::TagsRead(found) => data.tags_read(&found),
            Request::ListTag {
                id,
                name,
                sorted_by,
            } => {
                let mut entries = data.tagged_entries(&name);
                riles_core::sort_entries(&mut entries, sorted_by.0, sorted_by.1);
                reply.send(Message::Listed {
                    id,
                    sorted_by,
                    result: Ok(entries),
                });
                false
            }
            Request::GetLayout { id, folder } => {
                let view = data.folder_view(&folder);
                reply.send(Message::FolderView { id, view });
                false
            }
            Request::SetLayout {
                folder,
                layout,
                sorted_by,
            } => {
                report(&reply, data.save_view(&folder, layout, sorted_by));
                false
            }
            Request::DefaultLayout(layout) => {
                report(&reply, data.layouts.set_default_mode(mode(layout)));
                false
            }
            Request::Changed(changes) => report(&reply, data.changed(&changes)),
        };
        if changed {
            reply.send(data.snapshot());
        }
    }
}

/// Reports a failed save. Returns whether the views should be updated.
fn report<T>(reply: &Reply, result: io::Result<T>) -> bool {
    if let Err(error) = result {
        reply.send(Message::Error(format!("Could not save: {error}")));
    }
    true
}
