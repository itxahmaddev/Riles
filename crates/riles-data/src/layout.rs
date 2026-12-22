//! How each folder is shown: view mode, sorting, grouping and columns.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{FileId, Store, file_id, fsx, paths};

const FILE: &str = "layout.json";
/// The path the app uses for the Recycle Bin, which has no column view.
pub const RECYCLE_BIN: &str = "Shell:RecycleBinFolder";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LayoutMode {
    Details,
    List,
    Cards,
    Columns,
    Grid,
    /// Only valid as the global default: the app picks a view per folder.
    #[default]
    Adaptive,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortOption {
    #[default]
    Name,
    DateModified,
    DateCreated,
    Size,
    FileType,
    SyncStatus,
    FileTag,
    OriginalFolder,
    DateDeleted,
    Path,
    /// Sort by `sort_property`.
    Property,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GroupOption {
    #[default]
    None,
    Name,
    DateModified,
    DateCreated,
    Size,
    FileType,
    SyncStatus,
    FileTag,
    OriginalFolder,
    DateDeleted,
    FolderPath,
    /// Group by `group_property`.
    Property,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortDirection {
    #[default]
    Ascending,
    Descending,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DateUnit {
    #[default]
    Year,
    Month,
    Day,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Column {
    /// Pixels.
    pub width: f64,
    pub visible: bool,
}

/// Column id, default width, visible by default. In default display order.
pub const BUILT_IN_COLUMNS: [(&str, f64, bool); 15] = [
    ("System.ItemNameDisplay", 240.0, true),
    ("Files.Git.Status", 80.0, false),
    ("Files.Git.LastCommitDate", 140.0, false),
    ("Files.Git.LastCommitMessage", 140.0, false),
    ("Files.Git.CommitAuthor", 140.0, false),
    ("Files.Git.LastCommitSha", 80.0, false),
    ("Files.Tags", 140.0, true),
    ("System.ItemPathDisplay", 200.0, true),
    ("System.Recycle.DeletedFrom", 200.0, true),
    ("System.Recycle.DateDeleted", 200.0, true),
    ("System.DateModified", 200.0, true),
    ("System.DateCreated", 200.0, false),
    ("System.ItemTypeText", 140.0, true),
    ("System.Size", 100.0, true),
    ("System.StorageProviderUIStatus", 50.0, true),
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayoutPreferences {
    pub mode: LayoutMode,
    /// The user chose a view, so the adaptive guess must not change it.
    pub adaptive_overridden: bool,
    pub sort: SortOption,
    pub sort_property: String,
    pub sort_direction: SortDirection,
    pub group: GroupOption,
    pub group_property: String,
    pub group_direction: SortDirection,
    pub group_date_unit: DateUnit,
    pub sort_folders_with_files: bool,
    pub sort_files_first: bool,
    pub columns: BTreeMap<String, Column>,
    /// Empty means the order of [`BUILT_IN_COLUMNS`].
    pub column_order: Vec<String>,
}

impl Default for LayoutPreferences {
    fn default() -> Self {
        Self {
            mode: LayoutMode::Details,
            adaptive_overridden: false,
            sort: SortOption::default(),
            sort_property: String::new(),
            sort_direction: SortDirection::default(),
            group: GroupOption::default(),
            group_property: String::new(),
            group_direction: SortDirection::default(),
            group_date_unit: DateUnit::default(),
            sort_folders_with_files: false,
            sort_files_first: false,
            columns: BUILT_IN_COLUMNS
                .iter()
                .map(|&(id, width, visible)| (id.to_owned(), Column { width, visible }))
                .collect(),
            column_order: Vec::new(),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Entry {
    path: PathBuf,
    file_id: Option<FileId>,
    preferences: LayoutPreferences,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Data {
    sync_across_folders: bool,
    default_mode: LayoutMode,
    defaults: LayoutPreferences,
    folders: Vec<Entry>,
}

pub struct LayoutStore {
    store: Store,
    data: Data,
    downloads: Option<PathBuf>,
}

impl LayoutStore {
    pub fn open(store: &Store) -> io::Result<Self> {
        Ok(Self {
            store: store.clone(),
            data: store.load(FILE)?.unwrap_or_default(),
            downloads: std::env::var_os("USERPROFILE")
                .map(|home| PathBuf::from(home).join("Downloads")),
        })
    }

    /// Overrides the folder that is grouped by date by default.
    pub fn set_downloads_folder(&mut self, folder: Option<PathBuf>) {
        self.downloads = folder;
    }

    pub fn sync_across_folders(&self) -> bool {
        self.data.sync_across_folders
    }

    /// When on, every folder uses the global defaults.
    pub fn set_sync_across_folders(&mut self, on: bool) -> io::Result<()> {
        self.data.sync_across_folders = on;
        self.save()
    }

    pub fn default_mode(&self) -> LayoutMode {
        self.data.default_mode
    }

    pub fn set_default_mode(&mut self, mode: LayoutMode) -> io::Result<()> {
        self.data.default_mode = mode;
        self.save()
    }

    pub fn defaults(&self) -> LayoutPreferences {
        let mut preferences = self.data.defaults.clone();
        preferences.mode = match self.data.default_mode {
            LayoutMode::Adaptive => LayoutMode::Details,
            mode => mode,
        };
        preferences.adaptive_overridden = self.data.default_mode != LayoutMode::Adaptive;
        preferences
    }

    /// `mode` and `adaptive_overridden` are ignored; see [`Self::set_default_mode`].
    pub fn set_defaults(&mut self, preferences: LayoutPreferences) -> io::Result<()> {
        self.data.defaults = preferences;
        self.save()
    }

    /// What a folder without saved preferences looks like.
    fn default_for(&self, folder: &Path) -> LayoutPreferences {
        let mut preferences = self.defaults();
        let downloads = self.downloads.as_deref();
        if !self.data.sync_across_folders && downloads.is_some_and(|d| paths::same(d, folder)) {
            preferences.group = GroupOption::DateCreated;
            preferences.group_direction = SortDirection::Descending;
            preferences.group_date_unit = DateUnit::Year;
        }
        preferences
    }

    /// All tag searches share one set of preferences.
    fn folder_key(folder: &Path) -> &Path {
        if folder.to_string_lossy().starts_with("tag:") {
            Path::new("Home")
        } else {
            folder
        }
    }

    fn find(&self, folder: &Path) -> Option<usize> {
        let entries = &self.data.folders;
        entries
            .iter()
            .position(|entry| paths::same(&entry.path, folder))
            .or_else(|| {
                // Renamed outside Riles: same id and the old path is gone.
                let id = file_id(folder)?;
                entries
                    .iter()
                    .position(|entry| entry.file_id == Some(id) && !fsx::exists(&entry.path))
            })
    }

    /// True if the folder has its own saved preferences.
    pub fn has_own(&self, folder: &Path) -> bool {
        !self.data.sync_across_folders && self.find(Self::folder_key(folder)).is_some()
    }

    pub fn get(&self, folder: &Path) -> LayoutPreferences {
        let folder = Self::folder_key(folder);
        let recycle_bin = paths::is_under(folder, Path::new(RECYCLE_BIN));
        let own = (!self.data.sync_across_folders || recycle_bin)
            .then(|| self.find(folder))
            .flatten();
        let mut preferences = match own {
            Some(at) => self.data.folders[at].preferences.clone(),
            None => self.default_for(folder),
        };
        if recycle_bin && preferences.mode == LayoutMode::Columns {
            preferences.mode = LayoutMode::Details;
        }
        preferences
    }

    /// Saves for this folder, or globally when syncing across folders.
    pub fn set(&mut self, folder: &Path, preferences: LayoutPreferences) -> io::Result<()> {
        if self.data.sync_across_folders {
            self.set_global(preferences);
        } else {
            let folder = Self::folder_key(folder);
            let found = self.find(folder);
            // Do not create an entry that says nothing new.
            if found.is_none() && preferences == self.default_for(folder) {
                return Ok(());
            }
            let entry = Entry {
                path: folder.to_path_buf(),
                file_id: file_id(folder),
                preferences,
            };
            match found {
                Some(at) => self.data.folders[at] = entry,
                None => self.data.folders.push(entry),
            }
        }
        self.save()
    }

    fn set_global(&mut self, mut preferences: LayoutPreferences) {
        let old = &self.data.defaults;
        // These only make sense in the Recycle Bin, cloud folders, search or libraries.
        if matches!(
            preferences.sort,
            SortOption::Path
                | SortOption::OriginalFolder
                | SortOption::DateDeleted
                | SortOption::SyncStatus
        ) {
            preferences.sort = old.sort;
            preferences.sort_property = old.sort_property.clone();
        }
        if matches!(
            preferences.group,
            GroupOption::OriginalFolder
                | GroupOption::DateDeleted
                | GroupOption::FolderPath
                | GroupOption::SyncStatus
        ) {
            preferences.group = old.group;
            preferences.group_property = old.group_property.clone();
        }
        self.data.default_mode = preferences.mode;
        self.data.defaults = preferences;
    }

    /// Forgets one folder's preferences.
    pub fn reset(&mut self, folder: &Path) -> io::Result<()> {
        if let Some(at) = self.find(Self::folder_key(folder)) {
            self.data.folders.remove(at);
            self.save()?;
        }
        Ok(())
    }

    /// Forgets every folder's preferences. Global defaults stay.
    pub fn reset_all(&mut self) -> io::Result<()> {
        self.data.folders.clear();
        self.save()
    }

    /// Call after a rename or move; subfolders follow.
    pub fn moved(&mut self, old: &Path, new: &Path) -> io::Result<()> {
        let mut changed = false;
        for entry in &mut self.data.folders {
            if let Some(path) = paths::rebase(&entry.path, old, new) {
                entry.file_id = file_id(&path);
                entry.path = path;
                changed = true;
            }
        }
        if changed { self.save() } else { Ok(()) }
    }

    fn save(&self) -> io::Result<()> {
        self.store.save(FILE, &self.data)
    }
}
