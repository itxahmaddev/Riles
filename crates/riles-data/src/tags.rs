//! File tags. A file's tag ids live in its NTFS stream `:files` as a comma
//! separated list; [`TagIndex`] remembers which files have them.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::{FileId, Store, file_id, fsx, paths};

const STREAM: &str = "files";
const TAGS_FILE: &str = "tags.json";
const INDEX_FILE: &str = "tagged-files.json";

/// Reads the tag ids of a file or folder. No stream means no tags.
pub fn read_file_tags(path: &Path) -> io::Result<Vec<String>> {
    match fs::read(fsx::stream_path(path, STREAM)) {
        Ok(bytes) => Ok(String::from_utf8_lossy(&bytes)
            .trim_start_matches('\u{feff}')
            .split(',')
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
            .collect()),
        // The item exists but has no stream.
        Err(error) if error.kind() == io::ErrorKind::NotFound && fsx::exists(path) => {
            Ok(Vec::new())
        }
        Err(error) => Err(error),
    }
}

/// Puts back the read-only flag and modified date when dropped.
struct Restore<'a> {
    path: &'a Path,
    modified: Option<SystemTime>,
    read_only: bool,
}

impl Drop for Restore<'_> {
    fn drop(&mut self) {
        if let Some(modified) = self.modified {
            let _ = fsx::open_for_times(self.path).and_then(|file| file.set_modified(modified));
        }
        if self.read_only {
            let _ = set_read_only(self.path, true);
        }
    }
}

#[allow(clippy::permissions_set_readonly_false)] // Windows only: clears one attribute.
fn set_read_only(path: &Path, read_only: bool) -> io::Result<()> {
    let mut permissions = fs::metadata(path)?.permissions();
    permissions.set_readonly(read_only);
    fs::set_permissions(path, permissions)
}

/// Writes the tag ids, or removes the stream if there are none. The modified
/// date and the read-only flag are left as they were.
pub fn write_file_tags(path: &Path, ids: &[String]) -> io::Result<()> {
    if ids.iter().any(|id| id.is_empty() || id.contains(',')) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "A tag id cannot be empty or contain a comma",
        ));
    }
    let metadata = fs::metadata(path)?;
    if read_file_tags(path)? == ids {
        return Ok(());
    }
    let read_only = !metadata.is_dir() && metadata.permissions().readonly();
    if read_only {
        set_read_only(path, false)?;
    }
    let _restore = Restore {
        path,
        modified: metadata.modified().ok(),
        read_only,
    };
    let stream = fsx::stream_path(path, STREAM);
    if ids.is_empty() {
        fs::remove_file(stream)
    } else {
        fs::write(stream, ids.join(","))
    }
}

/// A tag definition. Files refer to it by `id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tag {
    pub id: String,
    pub name: String,
    /// `#RRGGBB`.
    pub color: String,
}

impl Tag {
    fn new(id: &str, name: &str, color: &str) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            color: color.into(),
        }
    }

    /// Shown for an id that has no definition.
    pub fn unknown(id: &str) -> Self {
        Self::new(id, "Unknown", "#9ea3a1")
    }

    /// The search query that lists files with this tag.
    pub fn query(&self) -> String {
        format!("tag:{}", self.name)
    }
}

pub fn default_tags() -> Vec<Tag> {
    [
        ("f7e0e137-2eb5-4fa4-a50d-ddd65df17c34", "Home", "#0072BD"),
        ("c84a8131-c4de-47d9-9440-26e859d14b3d", "Work", "#D95319"),
        ("d4b8d4bd-ceaf-4e58-ac61-a185fcf96c5d", "Photos", "#EDB120"),
        (
            "79376daf-c44a-4fe4-aa3b-8b30baea453e",
            "Important",
            "#77AC30",
        ),
    ]
    .map(|(id, name, color)| Tag::new(id, name, color))
    .into()
}

/// The list of tag definitions, in display order.
pub struct TagList {
    store: Store,
    tags: Vec<Tag>,
}

impl TagList {
    /// Starts with [`default_tags`] if none were saved.
    pub fn open(store: &Store) -> io::Result<Self> {
        Ok(Self {
            store: store.clone(),
            tags: store.load(TAGS_FILE)?.unwrap_or_else(default_tags),
        })
    }

    pub fn all(&self) -> &[Tag] {
        &self.tags
    }

    pub fn by_id(&self, id: &str) -> Option<&Tag> {
        self.tags.iter().find(|tag| tag.id == id)
    }

    pub fn by_name<'a>(&'a self, name: &str) -> impl Iterator<Item = &'a Tag> {
        let name = name.to_lowercase();
        self.tags
            .iter()
            .filter(move |tag| tag.name.to_lowercase() == name)
    }

    /// Definitions for a file's ids, in list order; unknown ids come last.
    pub fn resolve(&self, ids: &[String]) -> Vec<Tag> {
        let mut found: Vec<(usize, Tag)> = ids
            .iter()
            .map(|id| match self.tags.iter().position(|tag| &tag.id == id) {
                Some(position) => (position, self.tags[position].clone()),
                None => (usize::MAX, Tag::unknown(id)),
            })
            .collect();
        found.sort_by_key(|(position, _)| *position);
        found.into_iter().map(|(_, tag)| tag).collect()
    }

    pub fn create(&mut self, name: &str, color: &str) -> io::Result<Tag> {
        let tag = Tag::new(&uuid::Uuid::new_v4().to_string(), name, color);
        self.tags.push(tag.clone());
        self.save()?;
        Ok(tag)
    }

    /// Returns `false` if there is no such tag.
    pub fn edit(&mut self, id: &str, name: &str, color: &str) -> io::Result<bool> {
        let Some(tag) = self.tags.iter_mut().find(|tag| tag.id == id) else {
            return Ok(false);
        };
        tag.name = name.into();
        tag.color = color.into();
        self.save()?;
        Ok(true)
    }

    /// Removes the definition only. Call [`TagIndex::untag_all`] as well.
    pub fn delete(&mut self, id: &str) -> io::Result<bool> {
        let before = self.tags.len();
        self.tags.retain(|tag| tag.id != id);
        if self.tags.len() == before {
            return Ok(false);
        }
        self.save()?;
        Ok(true)
    }

    fn save(&self) -> io::Result<()> {
        self.store.save(TAGS_FILE, &self.tags)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaggedFile {
    pub path: PathBuf,
    pub file_id: Option<FileId>,
    pub tags: Vec<String>,
}

/// Which files are tagged, so they can be listed without scanning the disk.
/// The stream on the file is the truth; this is a cache of it.
pub struct TagIndex {
    store: Store,
    files: Vec<TaggedFile>,
}

impl TagIndex {
    pub fn open(store: &Store) -> io::Result<Self> {
        Ok(Self {
            store: store.clone(),
            files: store.load(INDEX_FILE)?.unwrap_or_default(),
        })
    }

    pub fn all(&self) -> &[TaggedFile] {
        &self.files
    }

    pub fn with_tag<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a TaggedFile> {
        self.files
            .iter()
            .filter(move |file| file.tags.iter().any(|tag| tag == id))
    }

    pub fn under<'a>(&'a self, folder: &'a Path) -> impl Iterator<Item = &'a TaggedFile> {
        self.files
            .iter()
            .filter(move |file| paths::is_under(&file.path, folder))
    }

    /// Tags the file on disk and records it.
    pub fn set_tags(&mut self, path: &Path, ids: &[String]) -> io::Result<()> {
        write_file_tags(path, ids)?;
        self.record(path, ids.to_vec())
    }

    /// Re-reads a file's stream, for example when its folder is listed. A file
    /// that was renamed outside Riles is recognised by its id.
    pub fn refresh(&mut self, path: &Path) -> io::Result<Vec<String>> {
        let ids = read_file_tags(path)?;
        self.record(path, ids.clone())?;
        Ok(ids)
    }

    fn record(&mut self, path: &Path, tags: Vec<String>) -> io::Result<()> {
        let id = file_id(path);
        let found = self
            .files
            .iter()
            .position(|file| paths::same(&file.path, path))
            .or_else(|| {
                // Same id and the old path is gone: it was renamed.
                self.files
                    .iter()
                    .position(|file| id.is_some() && file.file_id == id && !fsx::exists(&file.path))
            });
        let new = (!tags.is_empty()).then(|| TaggedFile {
            path: path.to_path_buf(),
            file_id: id,
            tags,
        });
        match (found, new) {
            (Some(at), Some(new)) if self.files[at] == new => return Ok(()),
            (Some(at), Some(new)) => self.files[at] = new,
            (Some(at), None) => drop(self.files.remove(at)),
            (None, Some(new)) => self.files.push(new),
            (None, None) => return Ok(()),
        }
        self.save()
    }

    /// Call after a rename or move. Items inside a moved folder follow it.
    pub fn moved(&mut self, old: &Path, new: &Path) -> io::Result<()> {
        let mut changed = false;
        for file in &mut self.files {
            if let Some(path) = paths::rebase(&file.path, old, new) {
                file.file_id = file_id(&path);
                file.path = path;
                changed = true;
            }
        }
        if changed { self.save() } else { Ok(()) }
    }

    /// Call after a delete. Forgets the item and everything inside it.
    pub fn removed(&mut self, path: &Path) -> io::Result<()> {
        let before = self.files.len();
        self.files.retain(|file| !paths::is_under(&file.path, path));
        if self.files.len() == before {
            Ok(())
        } else {
            self.save()
        }
    }

    /// Removes a tag from every recorded file. Returns the files that could not
    /// be changed; they stay in the index.
    pub fn untag_all(&mut self, id: &str) -> io::Result<Vec<(PathBuf, io::Error)>> {
        let mut failures = Vec::new();
        let targets: Vec<PathBuf> = self.with_tag(id).map(|file| file.path.clone()).collect();
        for path in targets {
            let result = read_file_tags(&path).and_then(|mut ids| {
                ids.retain(|tag| tag != id);
                self.set_tags(&path, &ids)
            });
            if let Err(error) = result {
                failures.push((path, error));
            }
        }
        Ok(failures)
    }

    fn save(&self) -> io::Result<()> {
        self.store.save(INDEX_FILE, &self.files)
    }
}
