//! One file view: where it is, what it lists, what is selected. A tab has one or two.

use crate::data::Request;
use crate::git::RepoInfo;
use crate::location;
use crate::selection::Selection;
use crate::settings::Layout;
use crate::tasks::Tasks;
use riles_core::{Entry, SortKey};
use riles_git::{Branch, Commit};
use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

/// The "folder" that shows the Home page.
const HOME: &str = "riles:home";

pub fn home() -> PathBuf {
    PathBuf::from(HOME)
}

pub fn is_home(path: &Path) -> bool {
    path.as_os_str() == HOME
}

/// The "folder" that lists the files with a tag, written as Files writes the search.
const TAG: &str = "tag:";

pub fn tag_folder(name: &str) -> PathBuf {
    PathBuf::from(format!("{TAG}{name}"))
}

pub fn tag_name(path: &Path) -> Option<&str> {
    path.to_str()?.strip_prefix(TAG)
}

/// Views that are not folders on disk: nothing can be created or pasted in them.
pub fn is_virtual(path: &Path) -> bool {
    is_home(path) || tag_name(path).is_some() || location::is_remote(path)
}

/// The name shown on tabs, breadcrumbs and column headers.
pub fn title(path: &Path) -> String {
    if is_home(path) {
        return "Home".to_owned();
    }
    if let Some(name) = tag_name(path) {
        return format!("Tag: {name}");
    }
    location::name(path)
}

pub fn display_path(path: &Path) -> String {
    if is_home(path) {
        "Home".to_owned()
    } else {
        location::display(path)
    }
}

/// Turns path box text into a path. Relative paths start at `current`.
pub fn typed_path(current: &Path, text: &str) -> Option<PathBuf> {
    let text = text.trim().trim_matches('"');
    if text.is_empty() {
        return None;
    }
    if text.eq_ignore_ascii_case("home") && is_home(current) {
        return Some(home());
    }
    if tag_name(Path::new(text)).is_some() || location::is_ftp(Path::new(text)) {
        return Some(PathBuf::from(text));
    }
    // "C:" alone means "the current folder on C", which is never what the user wants here.
    let path = if cfg!(windows) && text.len() == 2 && text.ends_with(':') {
        PathBuf::from(format!("{text}\\"))
    } else if is_virtual(current) {
        dirs::home_dir().unwrap_or_default().join(text)
    } else {
        current.join(text)
    };
    Some(std::path::absolute(&path).unwrap_or(path))
}

pub struct Search {
    pub id: u64,
    pub cancel: Arc<AtomicBool>,
    pub running: bool,
    pub query: String,
}

pub struct Pane {
    pub current: PathBuf,
    pub back: Vec<PathBuf>,
    pub forward: Vec<PathBuf>,
    pub path_text: String,

    /// The folder's items, or the search results while searching.
    pub entries: Vec<Entry>,
    /// Indices into `entries` of the rows shown, top to bottom.
    pub visible: Vec<usize>,
    pub selection: Selection,
    pub sort_key: SortKey,
    pub ascending: bool,
    pub show_hidden: bool,
    pub layout: Layout,
    /// Narrows the shown items by name without searching subfolders.
    pub filter: Option<String>,

    pub listing_id: u64,
    pub loading: bool,
    pub list_error: Option<String>,
    /// Stops the listing of a server folder.
    pub list_cancel: Option<riles_ftp::CancelToken>,

    pub search_text: String,
    pub search: Option<Search>,
    pub search_due: Option<Instant>,
    pub results_changed: Option<Instant>,

    /// Items to select once they show up in a listing.
    pub select_when_listed: Vec<PathBuf>,
    pub scroll_to_row: Option<usize>,
    pub scroll_to_top: bool,
    /// How many rows Up/Down (grid) or Left/Right (list) jump, as last drawn.
    pub stride: Cell<usize>,

    /// The leftmost folder of the columns layout.
    pub column_root: PathBuf,
    /// The repository the folder is in, once known.
    pub git: Option<RepoInfo>,
    pub commits: HashMap<PathBuf, Commit>,
    /// The repository's branches, read when the branch menu is opened.
    pub branches: Option<Vec<Branch>>,
    pub git_cancel: Option<Arc<AtomicBool>>,
    /// The pending question about how this folder was left.
    pub view_request: u64,

    /// Listings of the folders left of the current one.
    pub columns: HashMap<PathBuf, Vec<Entry>>,
}

impl Pane {
    pub fn new(folder: PathBuf, layout: Layout, show_hidden: bool, tasks: &Tasks) -> Self {
        let mut pane = Self {
            path_text: display_path(&folder),
            column_root: folder.clone(),
            current: folder,
            back: Vec::new(),
            forward: Vec::new(),
            entries: Vec::new(),
            visible: Vec::new(),
            selection: Selection::default(),
            sort_key: SortKey::Name,
            ascending: true,
            show_hidden,
            layout,
            filter: None,
            listing_id: 0,
            loading: false,
            list_error: None,
            list_cancel: None,
            search_text: String::new(),
            search: None,
            search_due: None,
            results_changed: None,
            select_when_listed: Vec::new(),
            scroll_to_row: None,
            scroll_to_top: false,
            stride: Cell::new(1),
            git: None,
            commits: HashMap::new(),
            branches: None,
            git_cancel: None,
            view_request: 0,
            columns: HashMap::new(),
        };
        pane.ask_view(tasks);
        pane.reload(tasks);
        pane
    }

    /// Asks how this folder was left; the answer arrives later.
    pub fn ask_view(&mut self, tasks: &Tasks) {
        if is_virtual(&self.current) {
            self.view_request = 0;
            return;
        }
        self.view_request = tasks.next_id();
        tasks.data(Request::GetLayout {
            id: self.view_request,
            folder: self.current.clone(),
        });
    }

    pub fn forget_git(&mut self) {
        if let Some(cancel) = self.git_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.git = None;
        self.commits.clear();
        self.branches = None;
    }

    pub fn is_virtual(&self) -> bool {
        is_virtual(&self.current)
    }

    pub fn is_home(&self) -> bool {
        is_home(&self.current)
    }

    pub fn entry(&self, row: usize) -> &Entry {
        &self.entries[self.visible[row]]
    }

    /// The selected items in the order shown.
    pub fn selected(&self) -> impl Iterator<Item = &Entry> {
        self.visible
            .iter()
            .map(|&i| &self.entries[i])
            .filter(|entry| self.selection.contains(&entry.path))
    }

    pub fn selected_paths(&self) -> Vec<PathBuf> {
        self.selected().map(|entry| entry.path.clone()).collect()
    }

    /// Recomputes the shown rows. Items that are not shown cannot stay selected.
    pub fn update_visible(&mut self) {
        let filter = self.filter.as_deref().unwrap_or("").to_lowercase();
        self.visible = (0..self.entries.len())
            .filter(|&i| {
                let entry = &self.entries[i];
                (self.show_hidden || !entry.is_hidden)
                    && (filter.is_empty() || entry.name.to_lowercase().contains(&filter))
            })
            .collect();
        let shown: std::collections::HashSet<&Path> = self
            .visible
            .iter()
            .map(|&i| self.entries[i].path.as_path())
            .collect();
        self.selection.retain(|path| shown.contains(path));
    }

    pub fn sort(&mut self) {
        riles_core::sort_entries(&mut self.entries, self.sort_key, self.ascending);
        for column in self.columns.values_mut() {
            riles_core::sort_entries(column, self.sort_key, self.ascending);
        }
        self.update_visible();
    }

    fn clear_items(&mut self) {
        self.entries.clear();
        self.visible.clear();
        self.selection.clear();
    }

    /// The folders shown as their own column left of the current one, outermost first.
    pub fn column_ancestors(&self) -> Vec<PathBuf> {
        if self.layout != Layout::Columns || self.is_virtual() || self.search.is_some() {
            return Vec::new();
        }
        let mut folders: Vec<PathBuf> = self
            .current
            .ancestors()
            .skip(1)
            .take_while(|folder| folder.starts_with(&self.column_root))
            .map(Path::to_path_buf)
            .collect();
        folders.reverse();
        folders
    }

    fn load_columns(&mut self, tasks: &Tasks) {
        if !self.current.starts_with(&self.column_root) {
            self.column_root = self.current.clone();
        }
        for folder in self.column_ancestors() {
            if !self.columns.contains_key(&folder) {
                tasks.list_column(folder, (self.sort_key, self.ascending));
            }
        }
    }

    pub fn set_layout(&mut self, layout: Layout, tasks: &Tasks) {
        if layout == Layout::Columns && self.layout != Layout::Columns {
            self.column_root = self.current.clone();
        }
        self.layout = layout;
        self.load_columns(tasks);
        self.scroll_to_row = self.lead_row();
    }

    /// Lists the current folder again, keeping what is on screen until the answer arrives.
    pub fn reload(&mut self, tasks: &Tasks) {
        self.listing_id = tasks.next_id();
        self.load_columns(tasks);
        if self.is_home() {
            self.loading = false;
            return;
        }
        self.loading = true;
        self.stop_loading();
        if location::is_remote(&self.current) {
            let cancel = riles_ftp::CancelToken::new();
            self.list_cancel = Some(cancel.clone());
            tasks.list_remote(
                self.listing_id,
                self.current.clone(),
                (self.sort_key, self.ascending),
                cancel,
            );
            return;
        }
        if let Some(name) = tag_name(&self.current) {
            tasks.data(Request::ListTag {
                id: self.listing_id,
                name: name.to_owned(),
                sorted_by: (self.sort_key, self.ascending),
            });
            return;
        }
        tasks.list(
            self.listing_id,
            self.current.clone(),
            (self.sort_key, self.ascending),
        );
    }

    pub fn stop_loading(&mut self) {
        if let Some(cancel) = self.list_cancel.take() {
            cancel.cancel();
        }
    }

    /// Shows `folder` without touching the history.
    pub fn show_folder(&mut self, folder: PathBuf, tasks: &Tasks) {
        self.end_search();
        self.stop_loading();
        self.search_text.clear();
        self.filter = None;
        self.path_text = display_path(&folder);
        self.current = folder;
        self.clear_items();
        self.select_when_listed.clear();
        self.list_error = None;
        self.scroll_to_row = None;
        self.scroll_to_top = true;
        self.forget_git();
        self.ask_view(tasks);
        self.reload(tasks);
    }

    pub fn navigate(&mut self, folder: PathBuf, tasks: &Tasks) {
        if folder == self.current {
            self.refresh(tasks);
            return;
        }
        self.back.push(self.current.clone());
        self.forward.clear();
        self.show_folder(folder, tasks);
    }

    /// Back or forward through the history. Selects the folder just left, if it is listed here.
    pub fn travel(&mut self, backwards: bool, tasks: &Tasks) {
        let history = if backwards {
            &mut self.back
        } else {
            &mut self.forward
        };
        let Some(folder) = history.pop() else {
            return;
        };
        let left = self.current.clone();
        if backwards {
            self.forward.push(left.clone());
        } else {
            self.back.push(left.clone());
        }
        let child = location::parent(&left).as_deref() == Some(folder.as_path());
        self.show_folder(folder, tasks);
        if child {
            self.select_when_listed = vec![left];
        }
    }

    pub fn can_go_up(&self) -> bool {
        !self.is_home()
    }

    /// The parent folder; above a drive is Home.
    pub fn go_up(&mut self, tasks: &Tasks) {
        if !self.can_go_up() {
            return;
        }
        let child = self.current.clone();
        let parent = location::parent(&child)
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(home);
        self.navigate(parent, tasks);
        self.select_when_listed = vec![child];
    }

    pub fn end_search(&mut self) {
        if let Some(search) = self.search.take() {
            search.cancel.store(true, Ordering::Relaxed);
        }
        self.search_due = None;
        self.results_changed = None;
    }

    pub fn start_search(&mut self, tasks: &Tasks) {
        let query = self.search_text.trim().to_owned();
        if query.is_empty() {
            self.leave_search(tasks);
            return;
        }
        if let Some(name) = query.strip_prefix(TAG) {
            let folder = tag_folder(name.trim());
            self.search_text.clear();
            self.navigate(folder, tasks);
            return;
        }
        // Search walks the file system; the filter box still works here.
        if location::is_remote(&self.current) {
            return;
        }
        if self.is_virtual() {
            // Searching from Home looks through the user's own files.
            self.current = dirs::home_dir().unwrap_or_else(|| self.current.clone());
            self.path_text = display_path(&self.current);
        }
        self.end_search();
        // A listing that is still on its way must not replace the results.
        self.listing_id = tasks.next_id();
        self.loading = false;
        self.list_error = None;
        self.clear_items();
        self.scroll_to_top = true;
        let id = tasks.next_id();
        let cancel = tasks.search(id, self.current.clone(), query.clone());
        self.search = Some(Search {
            id,
            cancel,
            running: true,
            query,
        });
    }

    /// Goes back from search results to the folder.
    pub fn leave_search(&mut self, tasks: &Tasks) {
        let was_searching = self.search.is_some();
        self.end_search();
        if was_searching {
            self.clear_items();
            self.scroll_to_top = true;
            self.reload(tasks);
        }
    }

    pub fn refresh(&mut self, tasks: &Tasks) {
        self.columns.clear();
        if self.search.is_some() {
            self.start_search(tasks);
        } else {
            self.list_error = None;
            self.reload(tasks);
        }
    }

    pub fn lead_row(&self) -> Option<usize> {
        let lead = self.selection.lead()?;
        (0..self.visible.len()).find(|&row| self.entry(row).path == lead)
    }

    pub fn click(&mut self, row: usize, ctrl: bool, shift: bool) {
        let rows: Vec<&Path> = self
            .visible
            .iter()
            .map(|&i| self.entries[i].path.as_path())
            .collect();
        self.selection.click(&rows, row, ctrl, shift);
    }

    pub fn select_all(&mut self) {
        let all: Vec<_> = (0..self.visible.len())
            .map(|row| self.entry(row).path.clone())
            .collect();
        self.selection.set(all);
    }

    pub fn invert_selection(&mut self) {
        let rest: Vec<_> = (0..self.visible.len())
            .map(|row| self.entry(row).path.clone())
            .filter(|path| !self.selection.contains(path))
            .collect();
        self.selection.set(rest);
    }

    /// Selects the first item whose name starts with `prefix`.
    pub fn type_ahead(&mut self, prefix: &str) {
        let prefix = prefix.to_lowercase();
        let found = (0..self.visible.len())
            .find(|&row| self.entry(row).name.to_lowercase().starts_with(&prefix));
        if let Some(row) = found {
            self.click(row, false, false);
            self.scroll_to_row = Some(row);
        }
    }

    pub fn select_listed(&mut self) {
        let wanted = std::mem::take(&mut self.select_when_listed);
        if wanted.is_empty() {
            return;
        }
        let rows: Vec<usize> = (0..self.visible.len())
            .filter(|&row| wanted.contains(&self.entry(row).path))
            .collect();
        if let Some(&first) = rows.first() {
            let paths: Vec<_> = rows.iter().map(|&r| self.entry(r).path.clone()).collect();
            self.selection.set(paths);
            self.scroll_to_row = Some(first);
            self.scroll_to_top = false;
        }
    }
}
