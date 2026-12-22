//! Application state and everything the user can do with it. Drawing lives in `views`.

mod extras;
pub mod pane;

use crate::data::Request;
use crate::jobs::{Ask, Job};
use crate::settings::{Layout, Settings, ThemeChoice};
use crate::shell::{Drive, IconStore};
use crate::tasks::{Message, Operation, Tasks};
use crate::{input, theme, views};
use eframe::egui::{self, ViewportCommand};
pub use extras::{ArchiveAction, CompressForm, ExtractForm, GitAction};
pub use pane::Pane;
use riles_core::{Entry, SortKey};
use riles_data::Store;
use riles_data::tags::Tag;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const SEARCH_DELAY: Duration = Duration::from_millis(300);
const RESULT_REFRESH: Duration = Duration::from_millis(200);
const TYPE_AHEAD_PAUSE: Duration = Duration::from_millis(1000);
const MAX_RESULTS: usize = 50_000;
const MAX_OPEN_AT_ONCE: usize = 15;
const MAX_CLOSED_TABS: usize = 20;

/// Something the user asked for. Views only collect these; `RilesApp::apply` carries them out.
pub enum Action {
    Navigate(PathBuf),
    Back,
    Forward,
    Up,
    Refresh,
    /// Text typed into the path box.
    GoToTypedPath,
    Click {
        row: usize,
        ctrl: bool,
        shift: bool,
    },
    /// Right click: select the row unless it is already part of the selection.
    ContextSelect(usize),
    ClearSelection,
    SelectAll,
    InvertSelection,
    MoveCursor {
        to: Cursor,
        extend: bool,
    },
    TypeAhead(String),
    Open,
    OpenPath(PathBuf),
    OpenRecycleBin,
    OpenLocation,
    /// A file clicked in one of the left columns: go there and select it.
    Reveal(PathBuf),
    AskRename,
    AskNewFolder,
    AskNewFile,
    Properties,
    /// Delete, after asking if the settings say so.
    Trash,
    Copy,
    Cut,
    Paste,
    PasteIntoSelection,
    /// Ctrl+V, with the text that is on the system clipboard.
    PasteShortcut(String),
    CopyPath,
    Sort(SortKey),
    SortDirection(bool),
    SetLayout(Layout),
    IconSize(i8),
    ToggleHidden,
    ToggleSidebar,
    ToggleToolbar,
    ToggleInfoPane,
    ToggleDualPane,
    ToggleFilter,
    ToggleTheme,
    ToggleFullScreen,
    CloseActivePane,
    FocusOtherPane,
    FocusPane(usize),
    SearchEdited,
    SearchNow,
    StopSearch,
    ClearSearch,
    EditPath,
    FocusSearch,
    CommandPalette,
    /// Back to the breadcrumbs.
    CloseOmnibar,
    NewTab,
    NewTabAt(PathBuf),
    OpenInOtherPane(PathBuf),
    CloseTab(usize),
    CloseCurrentTab,
    CloseOtherTabs(usize),
    CloseAllTabs,
    ReopenTab,
    DuplicateTab,
    SelectTab(usize),
    CycleTab(isize),
    NewWindow,
    OpenSettings,
    OpenTerminal,
    Pin(PathBuf),
    Unpin(PathBuf),
    ToggleSection(&'static str),
    Run(Operation),
    DismissError,
    Undo,
    Redo,
    Archive(ArchiveAction),
    Git(GitAction),
    /// The default layout in Settings.
    SetDefaultLayout(Layout),
    /// Puts a tag on the selection, or takes it off.
    SetTag {
        id: String,
        on: bool,
    },
    ClearTags,
    /// Opens a tagged or recent item: a folder here, a file with its app.
    OpenItem(PathBuf),
    RemoveRecent(PathBuf),
    ClearRecent,
    CancelJob(u64),
}

#[derive(Clone, Copy)]
pub enum Cursor {
    Up,
    Down,
    Left,
    Right,
    First,
    Last,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SettingsPage {
    General,
    Appearance,
    FilesFolders,
    About,
}

pub enum Dialog {
    NewFolder {
        name: String,
        fresh: bool,
    },
    NewFile {
        name: String,
        fresh: bool,
    },
    Rename {
        path: PathBuf,
        name: String,
        fresh: bool,
    },
    ConfirmDelete(Vec<PathBuf>),
    Properties(Entry),
    Settings(SettingsPage),
    Compress(CompressForm),
    Extract(ExtractForm),
    /// Something a job needs to know before it can go on.
    Job(Ask, String),
    Clone {
        url: String,
        folder: PathBuf,
    },
    NewBranch {
        repo: PathBuf,
        name: String,
        base: String,
        checkout: bool,
    },
    /// Switching with uncommitted changes.
    SwitchBranch {
        repo: PathBuf,
        branch: String,
    },
    DeleteBranch {
        repo: PathBuf,
        branch: String,
    },
}

/// What the address bar is showing.
pub enum Omnibar {
    Crumbs,
    Path { fresh: bool },
    Search { fresh: bool },
    Command { text: String, fresh: bool },
}

struct Clipboard {
    paths: Vec<PathBuf>,
    cut: bool,
}

impl Clipboard {
    fn as_text(&self) -> String {
        let lines: Vec<_> = self.paths.iter().map(|p| p.to_string_lossy()).collect();
        lines.join("\n")
    }
}

pub struct Tab {
    /// Keeps widget state (scrolling, column widths) with its tab.
    pub id: u64,
    pub panes: Vec<Pane>,
    pub focused: usize,
}

impl Tab {
    pub fn title(&self) -> String {
        pane::title(&self.panes[self.focused].current)
    }
}

pub struct RilesApp {
    ctx: egui::Context,
    tasks: Tasks,

    pub tabs: Vec<Tab>,
    pub active: usize,
    closed: Vec<Vec<PathBuf>>,

    pub settings: Settings,
    saved_settings: Settings,
    settings_file: Option<PathBuf>,
    applied_theme: Option<ThemeChoice>,

    clipboard: Option<Clipboard>,
    pub pending_operations: usize,
    pub dialog: Option<Dialog>,
    pub omnibar: Omnibar,
    pub error: Option<String>,

    pub drives: Vec<Drive>,
    pub wsl: Vec<String>,
    pub cloud: Vec<(&'static str, PathBuf)>,
    /// The files Windows lists as recently used.
    pub recent: Vec<Entry>,
    /// The files opened in Riles, newest first.
    pub recent_files: Vec<PathBuf>,
    pins: Vec<PathBuf>,
    pub tags: Vec<Tag>,
    /// Tag ids of each tagged file, by `key`.
    pub file_tags: HashMap<String, (PathBuf, Vec<String>)>,
    pub jobs: Vec<Job>,
    asks: VecDeque<(Ask, String)>,
    pub notice: Option<String>,
    pub icons: IconStore,
    /// The file in the details pane and, once read, the start of its text.
    pub preview: Option<(PathBuf, Option<String>)>,

    typed: (String, Instant),
}

/// Cloud storage folders that exist on this machine.
fn cloud_folders() -> Vec<(&'static str, PathBuf)> {
    let home = dirs::home_dir().unwrap_or_default();
    [
        ("OneDrive", std::env::var_os("OneDrive").map(PathBuf::from)),
        ("iCloud Drive", Some(home.join("iCloudDrive"))),
        ("Google Drive", Some(home.join("Google Drive"))),
        ("Dropbox", Some(home.join("Dropbox"))),
    ]
    .into_iter()
    .filter_map(|(name, path)| Some((name, path.filter(|p| p.is_dir())?)))
    .collect()
}

fn default_pinned() -> Vec<PathBuf> {
    [
        dirs::desktop_dir(),
        dirs::download_dir(),
        dirs::document_dir(),
        dirs::picture_dir(),
        dirs::audio_dir(),
        dirs::video_dir(),
    ]
    .into_iter()
    .flatten()
    .collect()
}

impl RilesApp {
    pub fn new(ctx: egui::Context, start: PathBuf) -> Self {
        theme::install(&ctx);
        let tasks = Tasks::new(ctx.clone());
        tasks.find_drives();
        tasks.find_recent();
        tasks.find_wsl();
        let settings = Settings::default();
        let first = Tab {
            id: tasks.next_id(),
            panes: vec![Pane::new(start, settings.layout, false, &tasks)],
            focused: 0,
        };
        Self {
            icons: IconStore::new(ctx.clone()),
            ctx,
            tasks,
            tabs: vec![first],
            active: 0,
            closed: Vec::new(),
            saved_settings: settings.clone(),
            settings,
            settings_file: None,
            applied_theme: None,
            clipboard: None,
            pending_operations: 0,
            dialog: None,
            omnibar: Omnibar::Crumbs,
            error: None,
            drives: Vec::new(),
            wsl: Vec::new(),
            cloud: cloud_folders(),
            recent: Vec::new(),
            recent_files: Vec::new(),
            pins: default_pinned(),
            tags: Vec::new(),
            file_tags: HashMap::new(),
            jobs: Vec::new(),
            asks: VecDeque::new(),
            notice: None,
            preview: None,
            typed: (String::new(), Instant::now()),
        }
    }

    /// Reads the preferences from `file` and writes later changes back to it.
    pub fn use_settings_file(&mut self, file: PathBuf) {
        if let Ok(text) = std::fs::read_to_string(&file) {
            self.settings = Settings::parse(&text);
        }
        self.saved_settings = self.settings.clone();
        self.settings_file = Some(file);
        if let Some(pinned) = &self.settings.pinned {
            self.pins.clone_from(pinned);
        }
        let (layout, show_hidden) = (self.settings.layout, self.settings.show_hidden);
        for pane in self.tabs.iter_mut().flat_map(|tab| &mut tab.panes) {
            pane.show_hidden = show_hidden;
            pane.set_layout(layout, &self.tasks);
        }
    }

    /// Keeps tags, pins, recents, folder layouts and the undo history in `store`.
    pub fn use_store(&mut self, store: Store) {
        self.tasks
            .open_store(store, self.pins.clone(), self.settings.layout);
        // Panes made before this asked for their layout too early.
        for pane in self.tabs.iter_mut().flat_map(|tab| &mut tab.panes) {
            pane.ask_view(&self.tasks);
            pane.refresh(&self.tasks);
        }
    }

    fn save_settings(&mut self) {
        // Not while dragging, which changes the sidebar width every frame.
        if self.settings == self.saved_settings || self.ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        self.saved_settings = self.settings.clone();
        let Some(file) = &self.settings_file else {
            return;
        };
        let written = file
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(file, self.settings.to_text()));
        if let Err(error) = written {
            self.error = Some(format!("Could not save the settings: {error}"));
        }
    }

    pub fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }

    pub fn pane(&self) -> &Pane {
        let tab = self.tab();
        &tab.panes[tab.focused]
    }

    pub fn pane_mut(&mut self) -> &mut Pane {
        let tab = &mut self.tabs[self.active];
        &mut tab.panes[tab.focused]
    }

    /// The focused pane together with the workers, which its methods need.
    fn focused(&mut self) -> (&mut Pane, &Tasks) {
        let tab = &mut self.tabs[self.active];
        (&mut tab.panes[tab.focused], &self.tasks)
    }

    pub fn pinned(&self) -> Vec<PathBuf> {
        self.pins.clone()
    }

    pub fn can_paste(&self) -> bool {
        self.clipboard.is_some()
    }

    pub fn is_cut(&self, path: &Path) -> bool {
        self.clipboard
            .as_ref()
            .is_some_and(|c| c.cut && c.paths.iter().any(|p| p == path))
    }

    /// The name as shown, which may leave out the extension.
    pub fn display_name<'a>(&self, entry: &'a Entry) -> &'a str {
        if self.settings.show_extensions || entry.is_dir {
            return &entry.name;
        }
        Path::new(&entry.name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&entry.name)
    }

    fn new_pane(&self, folder: PathBuf) -> Pane {
        Pane::new(
            folder,
            self.settings.layout,
            self.settings.show_hidden,
            &self.tasks,
        )
    }

    fn add_tab(&mut self, folders: Vec<PathBuf>) {
        let panes = folders.into_iter().map(|f| self.new_pane(f)).collect();
        self.tabs.push(Tab {
            id: self.tasks.next_id(),
            panes,
            focused: 0,
        });
        self.select_tab(self.tabs.len() - 1);
    }

    fn select_tab(&mut self, index: usize) {
        if index < self.tabs.len() {
            self.active = index;
            self.omnibar = Omnibar::Crumbs;
        }
    }

    fn remember_closed(&mut self, tab: Tab) {
        let mut folders = Vec::new();
        for mut pane in tab.panes {
            pane.end_search();
            folders.push(pane.current);
        }
        self.closed.push(folders);
        if self.closed.len() > MAX_CLOSED_TABS {
            self.closed.remove(0);
        }
    }

    /// Closing the last tab closes the window.
    fn close_tab(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        if self.tabs.len() == 1 {
            self.ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        let tab = self.tabs.remove(index);
        self.remember_closed(tab);
        if self.active > index || self.active == self.tabs.len() {
            self.active -= 1;
        }
        self.omnibar = Omnibar::Crumbs;
    }

    fn refresh_all(&mut self) {
        self.tasks.find_drives();
        self.tasks.find_recent();
        self.icons.refresh();
        self.preview = None;
        {
            let (pane, tasks) = self.focused();
            pane.refresh(tasks)
        };
    }

    fn open_selected(&mut self) {
        let items: Vec<(PathBuf, bool)> = self
            .pane()
            .selected()
            .map(|entry| (entry.path.clone(), entry.is_dir))
            .collect();
        if let [(folder, true)] = items.as_slice() {
            let folder = folder.clone();
            {
                let (pane, tasks) = self.focused();
                pane.navigate(folder, tasks)
            };
            return;
        }
        let files: Vec<_> = items.into_iter().filter(|(_, is_dir)| !is_dir).collect();
        if files.len() > MAX_OPEN_AT_ONCE {
            self.error = Some(format!(
                "Select {MAX_OPEN_AT_ONCE} files or fewer to open them together"
            ));
            return;
        }
        for (file, _) in files {
            self.open_file(file);
        }
    }

    fn run(&mut self, operation: Operation) {
        self.pending_operations += 1;
        self.tasks.operate(operation);
    }

    fn copy(&mut self, cut: bool) {
        let paths = self.pane().selected_paths();
        if paths.is_empty() {
            return;
        }
        let clipboard = Clipboard { paths, cut };
        // Also needed for Ctrl+V: egui only reports it when the system clipboard holds text.
        self.ctx.copy_text(clipboard.as_text());
        self.clipboard = Some(clipboard);
    }

    fn paste_into(&mut self, folder: PathBuf) {
        if pane::is_virtual(&folder) {
            return;
        }
        let Some(clipboard) = &self.clipboard else {
            return;
        };
        let sources = clipboard.paths.clone();
        if clipboard.cut {
            self.clipboard = None;
            self.run(Operation::Move { sources, folder });
        } else {
            self.run(Operation::Copy { sources, folder });
        }
    }

    fn move_cursor(&mut self, to: Cursor, extend: bool) {
        let tab = &mut self.tabs[self.active];
        let pane = &mut tab.panes[tab.focused];
        let Some(last) = pane.visible.len().checked_sub(1) else {
            return;
        };
        let stride = pane.stride.get().max(1);
        // How far each arrow jumps depends on how the layout arranges the items.
        let step = match (pane.layout, to) {
            (Layout::Grid, Cursor::Up | Cursor::Down) => stride,
            (Layout::Grid, _) => 1,
            (Layout::List, Cursor::Left | Cursor::Right) => stride,
            (Layout::Columns, Cursor::Left) => {
                if pane.can_go_up() {
                    pane.go_up(&self.tasks);
                }
                return;
            }
            (Layout::Columns, Cursor::Right) => {
                if pane.selected().next().is_some_and(|e| e.is_dir) {
                    self.open_selected();
                }
                return;
            }
            (_, Cursor::Left | Cursor::Right) => return,
            _ => 1,
        };
        let row = match (to, pane.lead_row()) {
            (Cursor::First, _) => 0,
            (Cursor::Last, _) => last,
            (_, None) => 0,
            (Cursor::Down | Cursor::Right, Some(row)) => (row + step).min(last),
            (Cursor::Up | Cursor::Left, Some(row)) => row.saturating_sub(step),
        };
        pane.click(row, false, extend);
        pane.scroll_to_row = Some(row);
    }

    fn type_ahead(&mut self, text: &str) {
        if self.typed.1.elapsed() > TYPE_AHEAD_PAUSE {
            self.typed.0.clear();
        }
        self.typed.0.push_str(text);
        self.typed.1 = Instant::now();
        let prefix = self.typed.0.clone();
        self.pane_mut().type_ahead(&prefix);
    }

    pub fn apply(&mut self, action: Action) {
        if !matches!(action, Action::CancelJob(_)) {
            self.notice = None;
        }
        match action {
            Action::Navigate(folder) => {
                self.omnibar = Omnibar::Crumbs;
                {
                    let (pane, tasks) = self.focused();
                    pane.navigate(folder, tasks)
                };
            }
            Action::Back => {
                let (pane, tasks) = self.focused();
                pane.travel(true, tasks)
            }
            Action::Forward => {
                let (pane, tasks) = self.focused();
                pane.travel(false, tasks)
            }
            Action::Up => {
                let (pane, tasks) = self.focused();
                pane.go_up(tasks)
            }
            Action::Refresh => self.refresh_all(),
            Action::GoToTypedPath => {
                let pane = self.pane();
                if let Some(folder) = pane::typed_path(&pane.current, &pane.path_text) {
                    // A path to a file opens it.
                    if folder.is_file() {
                        self.open_file(folder);
                    } else {
                        {
                            let (pane, tasks) = self.focused();
                            pane.navigate(folder, tasks)
                        };
                    }
                }
                let pane = self.pane_mut();
                pane.path_text = pane::display_path(&pane.current);
                self.omnibar = Omnibar::Crumbs;
            }
            Action::Click { row, ctrl, shift } => self.pane_mut().click(row, ctrl, shift),
            Action::ContextSelect(row) => {
                let pane = self.pane_mut();
                if !pane.selection.contains(&pane.entry(row).path) {
                    pane.click(row, false, false);
                }
            }
            Action::ClearSelection => self.pane_mut().selection.clear(),
            Action::SelectAll => self.pane_mut().select_all(),
            Action::InvertSelection => self.pane_mut().invert_selection(),
            Action::MoveCursor { to, extend } => self.move_cursor(to, extend),
            Action::TypeAhead(text) => self.type_ahead(&text),
            Action::Open => self.open_selected(),
            Action::OpenPath(path) => self.open_file(path),
            Action::OpenRecycleBin => self.tasks.open_recycle_bin(),
            Action::OpenLocation => {
                let first = self.pane().selected().next().map(|e| e.path.clone());
                if let Some(path) = first {
                    self.apply(Action::ClearSearch);
                    self.apply(Action::Reveal(path));
                }
            }
            Action::Reveal(path) => {
                if let Some(parent) = path.parent() {
                    let (pane, tasks) = self.focused();
                    if parent == pane.current {
                        pane.select_when_listed = vec![path.clone()];
                        pane.select_listed();
                        if pane.loading {
                            pane.select_when_listed = vec![path];
                        }
                    } else {
                        pane.navigate(parent.to_path_buf(), tasks);
                        pane.select_when_listed = vec![path];
                    }
                }
            }
            Action::AskRename => {
                let first = self
                    .pane()
                    .selected()
                    .next()
                    .map(|entry| (entry.path.clone(), entry.name.clone()));
                if let Some((path, name)) = first {
                    self.dialog = Some(Dialog::Rename {
                        path,
                        name,
                        fresh: true,
                    });
                }
            }
            Action::AskNewFolder => {
                if !self.pane().is_virtual() {
                    self.dialog = Some(Dialog::NewFolder {
                        name: "New folder".to_owned(),
                        fresh: true,
                    });
                }
            }
            Action::AskNewFile => {
                if !self.pane().is_virtual() {
                    self.dialog = Some(Dialog::NewFile {
                        name: "New Text Document.txt".to_owned(),
                        fresh: true,
                    });
                }
            }
            Action::Properties => {
                let entry = self.pane().selected().next().cloned();
                self.dialog = entry.map(Dialog::Properties);
            }
            Action::Trash => {
                let paths = self.pane().selected_paths();
                if paths.is_empty() {
                } else if self.settings.confirm_delete {
                    self.dialog = Some(Dialog::ConfirmDelete(paths));
                } else {
                    self.run(Operation::Trash(paths));
                }
            }
            Action::Copy => self.copy(false),
            Action::Cut => self.copy(true),
            Action::Paste => self.paste_into(self.pane().current.clone()),
            Action::PasteIntoSelection => {
                let folder = self.pane().selected().find(|e| e.is_dir);
                if let Some(folder) = folder.map(|e| e.path.clone()) {
                    self.paste_into(folder);
                }
            }
            Action::PasteShortcut(text) => {
                // If something else was copied since, pasting our files would be a surprise.
                let ours = self
                    .clipboard
                    .as_ref()
                    .is_some_and(|c| c.as_text().trim_end() == text.trim_end());
                if ours {
                    self.apply(Action::Paste);
                }
            }
            Action::CopyPath => {
                let pane = self.pane();
                let mut paths = pane.selected_paths();
                if paths.is_empty() && !pane.is_virtual() {
                    paths.push(pane.current.clone());
                }
                if !paths.is_empty() {
                    let clipboard = Clipboard { paths, cut: false };
                    self.ctx.copy_text(clipboard.as_text());
                }
            }
            Action::Sort(key) => {
                let pane = self.pane_mut();
                pane.view_request = 0;
                pane.ascending = pane.sort_key != key || !pane.ascending;
                pane.sort_key = key;
                pane.sort();
                self.save_view();
            }
            Action::SortDirection(ascending) => {
                let pane = self.pane_mut();
                pane.view_request = 0;
                pane.ascending = ascending;
                pane.sort();
                self.save_view();
            }
            Action::SetLayout(layout) => {
                let (pane, tasks) = self.focused();
                pane.view_request = 0;
                pane.set_layout(layout, tasks);
                self.save_view();
            }
            Action::SetDefaultLayout(layout) => {
                self.settings.layout = layout;
                self.tasks.data(Request::DefaultLayout(layout));
                self.apply(Action::SetLayout(layout));
            }
            Action::IconSize(change) => {
                let size = self.settings.icon_size.saturating_add_signed(change);
                self.settings.icon_size = size.min(4);
            }
            Action::ToggleHidden => {
                self.settings.show_hidden = !self.settings.show_hidden;
                let show = self.settings.show_hidden;
                for pane in self.tabs.iter_mut().flat_map(|tab| &mut tab.panes) {
                    pane.show_hidden = show;
                    pane.update_visible();
                }
            }
            Action::ToggleSidebar => self.settings.show_sidebar ^= true,
            Action::ToggleToolbar => self.settings.show_toolbar ^= true,
            Action::ToggleInfoPane => self.settings.show_info_pane ^= true,
            Action::ToggleDualPane => {
                if self.tab().panes.len() > 1 {
                    self.apply(Action::CloseActivePane);
                } else {
                    let folder = self.pane().current.clone();
                    let pane = self.new_pane(folder);
                    let tab = &mut self.tabs[self.active];
                    tab.panes.push(pane);
                    tab.focused = 1;
                }
            }
            Action::CloseActivePane => {
                let tab = &mut self.tabs[self.active];
                if tab.panes.len() > 1 {
                    tab.panes.remove(tab.focused).end_search();
                    tab.focused = 0;
                }
            }
            Action::FocusOtherPane => {
                let tab = &mut self.tabs[self.active];
                tab.focused = (tab.focused + 1) % tab.panes.len();
                self.omnibar = Omnibar::Crumbs;
            }
            Action::FocusPane(index) => {
                let tab = &mut self.tabs[self.active];
                if index < tab.panes.len() {
                    tab.focused = index;
                }
            }
            Action::ToggleFilter => {
                let pane = self.pane_mut();
                pane.filter = match pane.filter {
                    Some(_) => None,
                    None => Some(String::new()),
                };
                pane.update_visible();
            }
            Action::ToggleTheme => {
                self.settings.theme = if self.ctx.global_style().visuals.dark_mode {
                    ThemeChoice::Light
                } else {
                    ThemeChoice::Dark
                };
            }
            Action::ToggleFullScreen => {
                let full = self.ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                self.ctx
                    .send_viewport_cmd(ViewportCommand::Fullscreen(!full));
            }
            Action::SearchEdited => {
                self.pane_mut().search_due = Some(Instant::now() + SEARCH_DELAY);
            }
            Action::SearchNow => {
                let tab = &mut self.tabs[self.active];
                let pane = &mut tab.panes[tab.focused];
                pane.search_due = None;
                let same = pane
                    .search
                    .as_ref()
                    .is_some_and(|s| s.query == pane.search_text.trim());
                if !same {
                    pane.start_search(&self.tasks);
                }
            }
            Action::StopSearch => {
                let pane = self.pane_mut();
                if let Some(search) = &mut pane.search {
                    search.cancel.store(true, Ordering::Relaxed);
                    search.running = false;
                    pane.sort();
                }
            }
            Action::ClearSearch => {
                self.omnibar = Omnibar::Crumbs;
                let tab = &mut self.tabs[self.active];
                let pane = &mut tab.panes[tab.focused];
                pane.search_text.clear();
                pane.leave_search(&self.tasks);
            }
            Action::EditPath => {
                let pane = self.pane_mut();
                pane.path_text = pane::display_path(&pane.current);
                self.omnibar = Omnibar::Path { fresh: true };
            }
            Action::FocusSearch => self.omnibar = Omnibar::Search { fresh: true },
            Action::CommandPalette => {
                self.omnibar = Omnibar::Command {
                    text: String::new(),
                    fresh: true,
                };
            }
            Action::CloseOmnibar => self.omnibar = Omnibar::Crumbs,
            Action::NewTab => self.add_tab(vec![pane::home()]),
            Action::NewTabAt(folder) => self.add_tab(vec![folder]),
            Action::OpenInOtherPane(folder) => {
                if self.tab().panes.len() == 1 {
                    self.apply(Action::ToggleDualPane);
                } else {
                    self.apply(Action::FocusOtherPane);
                }
                {
                    let (pane, tasks) = self.focused();
                    pane.navigate(folder, tasks)
                };
            }
            Action::CloseTab(index) => self.close_tab(index),
            Action::CloseCurrentTab => self.close_tab(self.active),
            Action::CloseOtherTabs(keep) => {
                if keep < self.tabs.len() {
                    let kept = self.tabs.remove(keep);
                    for tab in std::mem::take(&mut self.tabs) {
                        self.remember_closed(tab);
                    }
                    self.tabs.push(kept);
                    self.select_tab(0);
                }
            }
            Action::CloseAllTabs => self.ctx.send_viewport_cmd(ViewportCommand::Close),
            Action::ReopenTab => {
                if let Some(folders) = self.closed.pop() {
                    self.add_tab(folders);
                }
            }
            Action::DuplicateTab => {
                let folders = self.tab().panes.iter().map(|p| p.current.clone()).collect();
                self.add_tab(folders);
            }
            Action::SelectTab(index) => self.select_tab(index),
            Action::CycleTab(step) => {
                let count = self.tabs.len() as isize;
                self.select_tab((self.active as isize + step).rem_euclid(count) as usize);
            }
            Action::NewWindow => {
                let mut arguments = Vec::new();
                if !self.pane().is_virtual() {
                    arguments.push(self.pane().current.clone());
                }
                let started = std::env::current_exe()
                    .and_then(|exe| std::process::Command::new(exe).args(arguments).spawn());
                if let Err(error) = started {
                    self.error = Some(format!("Cannot open a new window: {error}"));
                }
            }
            Action::OpenSettings => {
                self.dialog = Some(Dialog::Settings(SettingsPage::General));
            }
            Action::OpenTerminal => {
                if !self.pane().is_virtual() {
                    self.tasks.open_terminal(self.pane().current.clone());
                }
            }
            Action::Pin(folder) => {
                if !pane::is_virtual(&folder) && !self.pins.contains(&folder) {
                    self.pins.push(folder.clone());
                    self.tasks.data(Request::Pin(folder));
                }
            }
            Action::Unpin(folder) => {
                self.pins.retain(|p| *p != folder);
                self.tasks.data(Request::Unpin(folder));
            }
            Action::ToggleSection(name) => {
                let collapsed = &mut self.settings.collapsed;
                match collapsed.iter().position(|c| c == name) {
                    Some(index) => drop(collapsed.remove(index)),
                    None => collapsed.push(name.to_owned()),
                }
            }
            Action::Run(operation) => {
                // The result should be visible, so leave the search results first.
                if matches!(
                    operation,
                    Operation::NewFolder { .. } | Operation::NewFile { .. }
                ) && self.pane().search.is_some()
                {
                    self.apply(Action::ClearSearch);
                }
                self.run(operation);
            }
            Action::DismissError => self.error = None,
            Action::Undo => self.run(Operation::Undo),
            Action::Redo => self.run(Operation::Redo),
            Action::Archive(action) => self.archive(action),
            Action::Git(action) => self.git(action),
            Action::SetTag { id, on } => {
                let paths = self.pane().selected_paths();
                self.tasks.data(Request::SetTag { paths, id, on });
            }
            Action::ClearTags => {
                let paths = self.pane().selected_paths();
                self.tasks.data(Request::ClearTags(paths));
            }
            Action::OpenItem(path) => self.tasks.open_item(path),
            Action::RemoveRecent(path) => self.tasks.data(Request::RemoveRecent(path)),
            Action::ClearRecent => self.tasks.data(Request::ClearRecent),
            Action::CancelJob(id) => {
                if let Some(job) = self.jobs.iter().find(|job| job.id == id) {
                    job.cancel.cancel();
                }
            }
        }
    }

    fn panes_mut(&mut self) -> impl Iterator<Item = &mut Pane> {
        self.tabs.iter_mut().flat_map(|tab| &mut tab.panes)
    }

    fn handle(&mut self, message: Message) {
        match message {
            // Answers for folders the user has already left match no pane.
            Message::Listed {
                id,
                sorted_by,
                result,
            } => {
                let Some(pane) = self.panes_mut().find(|p| p.listing_id == id) else {
                    return;
                };
                pane.loading = false;
                match result {
                    Ok(entries) => {
                        pane.list_error = None;
                        pane.entries = entries;
                        if sorted_by == (pane.sort_key, pane.ascending) {
                            pane.update_visible();
                        } else {
                            pane.sort();
                        }
                        pane.select_listed();
                        self.listed(id);
                    }
                    Err(error) => {
                        pane.entries.clear();
                        pane.update_visible();
                        pane.list_error = Some(format!("Cannot open this folder: {error}"));
                    }
                }
            }
            Message::ColumnListed { folder, entries } => {
                for pane in self.panes_mut() {
                    if pane.column_ancestors().contains(&folder) {
                        let mut entries = entries.clone();
                        riles_core::sort_entries(&mut entries, pane.sort_key, pane.ascending);
                        pane.columns.insert(folder.clone(), entries);
                    }
                }
            }
            Message::Found { id, batch } => {
                let mut too_many = false;
                for pane in self.panes_mut() {
                    let Some(search) = &mut pane.search else {
                        continue;
                    };
                    if search.id != id || !search.running {
                        continue;
                    }
                    pane.entries.extend(batch);
                    pane.results_changed.get_or_insert_with(Instant::now);
                    if pane.entries.len() >= MAX_RESULTS {
                        search.cancel.store(true, Ordering::Relaxed);
                        search.running = false;
                        too_many = true;
                        pane.sort();
                    }
                    break;
                }
                if too_many {
                    self.error = Some(format!(
                        "Search stopped at {MAX_RESULTS} results. Type more to narrow it."
                    ));
                }
            }
            Message::SearchDone { id } => {
                for pane in self.panes_mut() {
                    if let Some(search) = &mut pane.search
                        && search.id == id
                        && search.running
                    {
                        search.running = false;
                        pane.results_changed = None;
                        pane.sort();
                    }
                }
            }
            Message::OperationDone {
                folder,
                created,
                errors,
                changes,
            } => {
                if !changes.is_empty() {
                    self.tasks.data(Request::Changed(changes));
                }
                self.pending_operations -= 1;
                if !errors.is_empty() {
                    self.error = Some(errors.join("; "));
                }
                self.icons.refresh();
                self.preview = None;
                let focused = (self.active, self.tab().focused);
                for (t, tab) in self.tabs.iter_mut().enumerate() {
                    for (p, pane) in tab.panes.iter_mut().enumerate() {
                        // Other views may show the folder that changed.
                        pane.columns.clear();
                        if pane.search.is_some() {
                            if (t, p) == focused {
                                pane.start_search(&self.tasks);
                            }
                        } else {
                            if folder.as_ref() == Some(&pane.current)
                                && !created.is_empty()
                                && (t, p) == focused
                            {
                                pane.select_when_listed.clone_from(&created);
                            }
                            pane.reload(&self.tasks);
                        }
                    }
                }
            }
            Message::Drives(drives) => self.drives = drives,
            Message::Wsl(wsl) => self.wsl = wsl,
            Message::Recent(recent) => self.recent = recent,
            Message::Preview { path, text } => {
                if let Some((wanted, content)) = &mut self.preview
                    && *wanted == path
                {
                    *content = text;
                }
            }
            Message::Error(error) => self.error = Some(error),
            other => self.handle_extra(other),
        }
    }

    /// Asks for the text of the file the details pane shows.
    fn update_preview(&mut self) {
        if !self.settings.show_info_pane {
            self.preview = None;
            return;
        }
        let file = {
            let mut selected = self.pane().selected();
            match (selected.next(), selected.next()) {
                (Some(entry), None) if !entry.is_dir => Some(entry.path.clone()),
                _ => None,
            }
        };
        if file.as_ref() != self.preview.as_ref().map(|(path, _)| path) {
            self.preview = file.map(|path| {
                self.tasks.preview(path.clone());
                (path, None)
            });
        }
    }

    /// Takes in background results and starts work that was waiting for a delay.
    pub fn update_state(&mut self) {
        // A limit per frame keeps the window responsive during a flood of search results.
        for _ in 0..2_000 {
            let Some(message) = self.tasks.next_message() else {
                break;
            };
            self.handle(message);
        }
        self.icons.poll(&self.ctx);
        self.next_question();
        let now = Instant::now();
        let mut wake: Option<Duration> = None;
        for tab in &mut self.tabs {
            for pane in &mut tab.panes {
                if let Some(due) = pane.search_due {
                    if now >= due {
                        pane.search_due = None;
                        pane.start_search(&self.tasks);
                    } else {
                        wake = Some(wake.map_or(due - now, |w| w.min(due - now)));
                    }
                }
                if let Some(changed) = pane.results_changed {
                    let due = changed + RESULT_REFRESH;
                    if now >= due {
                        pane.results_changed = None;
                        pane.sort();
                    } else {
                        wake = Some(wake.map_or(due - now, |w| w.min(due - now)));
                    }
                }
            }
        }
        if let Some(wake) = wake {
            self.ctx.request_repaint_after(wake);
        }
    }

    pub fn draw(&mut self, ui: &mut egui::Ui) {
        if self.applied_theme != Some(self.settings.theme) {
            self.applied_theme = Some(self.settings.theme);
            ui.ctx().set_theme(match self.settings.theme {
                ThemeChoice::System => egui::ThemePreference::System,
                ThemeChoice::Light => egui::ThemePreference::Light,
                ThemeChoice::Dark => egui::ThemePreference::Dark,
            });
        }
        // Keys are read before any widget runs, while a text field that is about to lose focus
        // (on Enter or Escape) still has it.
        let mut actions = input::shortcuts(ui.ctx(), self.dialog.is_some());
        views::show(self, ui, &mut actions);
        for action in actions {
            // Rows can change between actions, so ignore ones that no longer exist.
            let stale = matches!(
                action,
                Action::Click { row, .. } | Action::ContextSelect(row)
                    if row >= self.pane().visible.len()
            );
            if !stale {
                self.apply(action);
            }
        }
        self.update_preview();
        self.save_settings();
    }
}

impl eframe::App for RilesApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.update_state();
        // Closing in the middle of a copy would leave half-written files.
        let busy = self.pending_operations > 0 || !self.jobs.is_empty();
        if busy && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.error = Some("Still working on files. Close again when it is done.".to_owned());
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        views::resize_borders(ui.ctx());
        self.draw(ui);
        // Actions applied during this frame show up in the next one.
        if ui.input(|i| !i.events.is_empty()) {
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests;
