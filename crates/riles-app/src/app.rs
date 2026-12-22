//! Application state and everything the user can do with it. Drawing lives in `views`.

use crate::selection::Selection;
use crate::tasks::{Message, Operation, Tasks};
use crate::{input, views};
use eframe::egui;
use riles_core::{Entry, SortKey};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const SEARCH_DELAY: Duration = Duration::from_millis(300);
const RESULT_REFRESH: Duration = Duration::from_millis(200);
const MAX_RESULTS: usize = 50_000;
const MAX_OPEN_AT_ONCE: usize = 15;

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
    MoveCursor {
        to: Cursor,
        extend: bool,
    },
    Open,
    OpenLocation,
    AskRename,
    AskNewFolder,
    Trash,
    Copy,
    Cut,
    Paste,
    /// Ctrl+V, with the text that is on the system clipboard.
    PasteShortcut(String),
    Sort(SortKey),
    ToggleHidden,
    SearchEdited,
    SearchNow,
    StopSearch,
    ClearSearch,
    Run(Operation),
    DismissError,
}

#[derive(Clone, Copy)]
pub enum Cursor {
    Up,
    Down,
    First,
    Last,
}

pub enum Dialog {
    NewFolder {
        name: String,
        fresh: bool,
    },
    Rename {
        path: PathBuf,
        name: String,
        fresh: bool,
    },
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

pub struct Search {
    id: u64,
    cancel: Arc<AtomicBool>,
    pub running: bool,
    query: String,
}

pub struct RilesApp {
    ctx: egui::Context,
    tasks: Tasks,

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

    /// Identifies the newest listing or search; answers to older ones are ignored.
    request_id: u64,
    listing_id: u64,
    pub loading: bool,
    pub list_error: Option<String>,

    pub search_text: String,
    pub search: Option<Search>,
    search_due: Option<Instant>,
    results_changed: Option<Instant>,

    clipboard: Option<Clipboard>,
    pub pending_operations: usize,
    pub dialog: Option<Dialog>,
    pub error: Option<String>,

    pub places: Vec<(&'static str, PathBuf)>,
    pub drives: Vec<PathBuf>,

    /// Items to select once they show up in a listing.
    select_when_listed: Vec<PathBuf>,
    pub scroll_to_row: Option<usize>,
    pub scroll_to_top: bool,
}

fn places() -> Vec<(&'static str, PathBuf)> {
    [
        ("Home", dirs::home_dir()),
        ("Desktop", dirs::desktop_dir()),
        ("Documents", dirs::document_dir()),
        ("Downloads", dirs::download_dir()),
        ("Pictures", dirs::picture_dir()),
    ]
    .into_iter()
    .filter_map(|(name, path)| Some((name, path?)))
    .collect()
}

/// Turns path box text into a path. Relative paths start at `current`.
fn typed_path(current: &Path, text: &str) -> Option<PathBuf> {
    let text = text.trim().trim_matches('"');
    if text.is_empty() {
        return None;
    }
    // "C:" alone means "the current folder on C", which is never what the user wants here.
    let path = if cfg!(windows) && text.len() == 2 && text.ends_with(':') {
        PathBuf::from(format!("{text}\\"))
    } else {
        current.join(text)
    };
    Some(std::path::absolute(&path).unwrap_or(path))
}

impl RilesApp {
    pub fn new(ctx: egui::Context, start: PathBuf) -> Self {
        // Otherwise clicks on a file name would select its text instead of the row.
        ctx.all_styles_mut(|style| style.interaction.selectable_labels = false);
        let tasks = Tasks::new(ctx.clone());
        tasks.find_drives();
        let mut app = Self {
            ctx,
            tasks,
            path_text: start.display().to_string(),
            current: start,
            back: Vec::new(),
            forward: Vec::new(),
            entries: Vec::new(),
            visible: Vec::new(),
            selection: Selection::default(),
            sort_key: SortKey::Name,
            ascending: true,
            show_hidden: false,
            request_id: 0,
            listing_id: 0,
            loading: false,
            list_error: None,
            search_text: String::new(),
            search: None,
            search_due: None,
            results_changed: None,
            clipboard: None,
            pending_operations: 0,
            dialog: None,
            error: None,
            places: places(),
            drives: Vec::new(),
            select_when_listed: Vec::new(),
            scroll_to_row: None,
            scroll_to_top: false,
        };
        app.reload();
        app
    }

    pub fn entry(&self, row: usize) -> &Entry {
        &self.entries[self.visible[row]]
    }

    pub fn can_paste(&self) -> bool {
        self.clipboard.is_some()
    }

    /// The selected items in the order shown.
    pub fn selected(&self) -> impl Iterator<Item = &Entry> {
        self.visible
            .iter()
            .map(|&i| &self.entries[i])
            .filter(|entry| self.selection.contains(&entry.path))
    }

    fn selected_paths(&self) -> Vec<PathBuf> {
        self.selected().map(|entry| entry.path.clone()).collect()
    }

    /// Recomputes the shown rows. Hidden items that are not shown cannot stay selected.
    fn update_visible(&mut self) {
        self.visible = (0..self.entries.len())
            .filter(|&i| self.show_hidden || !self.entries[i].is_hidden)
            .collect();
        let shown: std::collections::HashSet<&Path> = self
            .visible
            .iter()
            .map(|&i| self.entries[i].path.as_path())
            .collect();
        self.selection.retain(|path| shown.contains(path));
    }

    fn sort(&mut self) {
        riles_core::sort_entries(&mut self.entries, self.sort_key, self.ascending);
        self.update_visible();
    }

    fn next_id(&mut self) -> u64 {
        self.request_id += 1;
        self.request_id
    }

    /// Lists the current folder again, keeping what is on screen until the answer arrives.
    fn reload(&mut self) {
        self.listing_id = self.next_id();
        self.loading = true;
        self.tasks.list(
            self.listing_id,
            self.current.clone(),
            (self.sort_key, self.ascending),
        );
    }

    /// Shows `folder` without touching the history.
    fn show_folder(&mut self, folder: PathBuf) {
        self.end_search();
        self.search_text.clear();
        self.path_text = folder.display().to_string();
        self.current = folder;
        self.entries.clear();
        self.visible.clear();
        self.selection.clear();
        self.select_when_listed.clear();
        self.list_error = None;
        self.scroll_to_row = None;
        self.scroll_to_top = true;
        self.reload();
    }

    fn navigate(&mut self, folder: PathBuf) {
        if folder == self.current {
            self.refresh();
            return;
        }
        self.back.push(self.current.clone());
        self.forward.clear();
        self.show_folder(folder);
    }

    fn go_up(&mut self) {
        if let Some(parent) = self.current.parent().map(Path::to_path_buf) {
            let child = self.current.clone();
            self.navigate(parent);
            self.select_when_listed = vec![child];
        }
    }

    fn end_search(&mut self) {
        if let Some(search) = self.search.take() {
            search.cancel.store(true, Ordering::Relaxed);
        }
        self.search_due = None;
        self.results_changed = None;
    }

    fn start_search(&mut self) {
        let query = self.search_text.trim().to_owned();
        if query.is_empty() {
            self.leave_search();
            return;
        }
        self.end_search();
        // A listing that is still on its way must not replace the results.
        self.listing_id = self.next_id();
        self.loading = false;
        self.list_error = None;
        self.entries.clear();
        self.visible.clear();
        self.selection.clear();
        self.scroll_to_top = true;
        let id = self.next_id();
        let cancel = self.tasks.search(id, self.current.clone(), query.clone());
        self.search = Some(Search {
            id,
            cancel,
            running: true,
            query,
        });
    }

    /// Goes back from search results to the folder.
    fn leave_search(&mut self) {
        let was_searching = self.search.is_some();
        self.end_search();
        if was_searching {
            self.entries.clear();
            self.visible.clear();
            self.selection.clear();
            self.scroll_to_top = true;
            self.reload();
        }
    }

    fn refresh(&mut self) {
        self.tasks.find_drives();
        if self.search.is_some() {
            self.start_search();
        } else {
            self.list_error = None;
            self.reload();
        }
    }

    fn open_selected(&mut self) {
        let items: Vec<(PathBuf, bool)> = self
            .selected()
            .map(|entry| (entry.path.clone(), entry.is_dir))
            .collect();
        if let [(folder, true)] = items.as_slice() {
            self.navigate(folder.clone());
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
            self.tasks.open(file);
        }
    }

    fn run(&mut self, operation: Operation) {
        self.pending_operations += 1;
        self.tasks.operate(operation);
    }

    fn copy(&mut self, cut: bool) {
        let paths = self.selected_paths();
        if paths.is_empty() {
            return;
        }
        let clipboard = Clipboard { paths, cut };
        // Also needed for Ctrl+V: egui only reports it when the system clipboard holds text.
        self.ctx.copy_text(clipboard.as_text());
        self.clipboard = Some(clipboard);
    }

    fn paste(&mut self) {
        let Some(clipboard) = &self.clipboard else {
            return;
        };
        let sources = clipboard.paths.clone();
        let folder = self.current.clone();
        if clipboard.cut {
            self.clipboard = None;
            self.run(Operation::Move { sources, folder });
        } else {
            self.run(Operation::Copy { sources, folder });
        }
    }

    fn move_cursor(&mut self, to: Cursor, extend: bool) {
        let Some(last) = self.visible.len().checked_sub(1) else {
            return;
        };
        let lead = self
            .selection
            .lead()
            .and_then(|lead| (0..=last).find(|&row| self.entry(row).path == lead));
        let row = match (to, lead) {
            (Cursor::First, _) | (Cursor::Down | Cursor::Up, None) => 0,
            (Cursor::Last, _) => last,
            (Cursor::Down, Some(row)) => (row + 1).min(last),
            (Cursor::Up, Some(row)) => row.saturating_sub(1),
        };
        self.click(row, false, extend);
        self.scroll_to_row = Some(row);
    }

    fn click(&mut self, row: usize, ctrl: bool, shift: bool) {
        let rows: Vec<&Path> = self
            .visible
            .iter()
            .map(|&i| self.entries[i].path.as_path())
            .collect();
        self.selection.click(&rows, row, ctrl, shift);
    }

    pub fn apply(&mut self, action: Action) {
        match action {
            Action::Navigate(folder) => self.navigate(folder),
            Action::Back => {
                if let Some(folder) = self.back.pop() {
                    self.forward.push(self.current.clone());
                    self.show_folder(folder);
                }
            }
            Action::Forward => {
                if let Some(folder) = self.forward.pop() {
                    self.back.push(self.current.clone());
                    self.show_folder(folder);
                }
            }
            Action::Up => self.go_up(),
            Action::Refresh => self.refresh(),
            Action::GoToTypedPath => {
                if let Some(folder) = typed_path(&self.current, &self.path_text) {
                    self.navigate(folder);
                }
                self.path_text = self.current.display().to_string();
            }
            Action::Click { row, ctrl, shift } => self.click(row, ctrl, shift),
            Action::ContextSelect(row) => {
                if !self.selection.contains(&self.entry(row).path) {
                    self.click(row, false, false);
                }
            }
            Action::ClearSelection => self.selection.clear(),
            Action::SelectAll => {
                let all: Vec<_> = (0..self.visible.len())
                    .map(|row| self.entry(row).path.clone())
                    .collect();
                self.selection.set(all);
            }
            Action::MoveCursor { to, extend } => self.move_cursor(to, extend),
            Action::Open => self.open_selected(),
            Action::OpenLocation => {
                let first = self.selected().next().map(|entry| entry.path.clone());
                if let Some(path) = first
                    && let Some(parent) = path.parent()
                {
                    self.apply(Action::ClearSearch);
                    if parent != self.current {
                        self.navigate(parent.to_path_buf());
                    }
                    self.select_when_listed = vec![path];
                }
            }
            Action::AskRename => {
                let first = self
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
                self.dialog = Some(Dialog::NewFolder {
                    name: "New folder".to_owned(),
                    fresh: true,
                });
            }
            Action::Trash => {
                let paths = self.selected_paths();
                if !paths.is_empty() {
                    self.run(Operation::Trash(paths));
                }
            }
            Action::Copy => self.copy(false),
            Action::Cut => self.copy(true),
            Action::Paste => self.paste(),
            Action::PasteShortcut(text) => {
                // If something else was copied since, pasting our files would be a surprise.
                let ours = self
                    .clipboard
                    .as_ref()
                    .is_some_and(|c| c.as_text().trim_end() == text.trim_end());
                if ours {
                    self.paste();
                }
            }
            Action::Sort(key) => {
                self.ascending = self.sort_key != key || !self.ascending;
                self.sort_key = key;
                self.sort();
            }
            Action::ToggleHidden => {
                self.show_hidden = !self.show_hidden;
                self.update_visible();
            }
            Action::SearchEdited => self.search_due = Some(Instant::now() + SEARCH_DELAY),
            Action::SearchNow => {
                self.search_due = None;
                let same = self
                    .search
                    .as_ref()
                    .is_some_and(|s| s.query == self.search_text.trim());
                if !same {
                    self.start_search();
                }
            }
            Action::StopSearch => {
                if let Some(search) = &mut self.search {
                    search.cancel.store(true, Ordering::Relaxed);
                    search.running = false;
                    self.sort();
                }
            }
            Action::ClearSearch => {
                self.search_text.clear();
                self.leave_search();
            }
            Action::Run(operation) => {
                // The result should be visible, so leave the search results first.
                if matches!(operation, Operation::NewFolder { .. }) && self.search.is_some() {
                    self.apply(Action::ClearSearch);
                }
                self.run(operation);
            }
            Action::DismissError => self.error = None,
        }
    }

    fn handle(&mut self, message: Message) {
        match message {
            Message::Listed {
                id,
                sorted_by,
                result,
            } if id == self.listing_id => {
                self.loading = false;
                match result {
                    Ok(entries) => {
                        self.list_error = None;
                        self.entries = entries;
                        if sorted_by == (self.sort_key, self.ascending) {
                            self.update_visible();
                        } else {
                            self.sort();
                        }
                        self.select_listed();
                    }
                    Err(error) => {
                        self.entries.clear();
                        self.update_visible();
                        self.list_error = Some(format!("Cannot open this folder: {error}"));
                    }
                }
            }
            Message::Found { id, batch } => {
                if let Some(search) = &mut self.search
                    && search.id == id
                    && search.running
                {
                    self.entries.extend(batch);
                    self.results_changed.get_or_insert_with(Instant::now);
                    if self.entries.len() >= MAX_RESULTS {
                        search.cancel.store(true, Ordering::Relaxed);
                        search.running = false;
                        self.error = Some(format!(
                            "Search stopped at {MAX_RESULTS} results. Type more to narrow it."
                        ));
                        self.sort();
                    }
                }
            }
            Message::SearchDone { id } => {
                if let Some(search) = &mut self.search
                    && search.id == id
                    && search.running
                {
                    search.running = false;
                    self.results_changed = None;
                    self.sort();
                }
            }
            Message::OperationDone {
                folder,
                created,
                errors,
            } => {
                self.pending_operations -= 1;
                if !errors.is_empty() {
                    self.error = Some(errors.join("; "));
                }
                if self.search.is_some() {
                    self.start_search();
                } else {
                    if folder.as_ref() == Some(&self.current) && !created.is_empty() {
                        self.select_when_listed = created;
                    }
                    self.reload();
                }
            }
            Message::Drives(drives) => self.drives = drives,
            Message::Error(error) => self.error = Some(error),
            // An answer for a folder the user has already left.
            Message::Listed { .. } => {}
        }
    }

    fn select_listed(&mut self) {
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

    /// Takes in background results and starts work that was waiting for a delay.
    pub fn update_state(&mut self) {
        // A limit per frame keeps the window responsive during a flood of search results.
        for _ in 0..2_000 {
            let Some(message) = self.tasks.next_message() else {
                break;
            };
            self.handle(message);
        }
        let now = Instant::now();
        if let Some(due) = self.search_due {
            if now >= due {
                self.search_due = None;
                self.start_search();
            } else {
                self.ctx.request_repaint_after(due - now);
            }
        }
        if let Some(changed) = self.results_changed {
            if now >= changed + RESULT_REFRESH {
                self.results_changed = None;
                self.sort();
            } else {
                self.ctx
                    .request_repaint_after(changed + RESULT_REFRESH - now);
            }
        }
    }

    pub fn draw(&mut self, ui: &mut egui::Ui) {
        // Keys are read before any widget runs, while a text field that is about to lose focus
        // (on Enter or Escape) still has it.
        let mut actions = input::shortcuts(ui.ctx(), self.dialog.is_some());
        views::show(self, ui, &mut actions);
        for action in actions {
            // Rows can change between actions, so ignore ones that no longer exist.
            let stale = matches!(
                action,
                Action::Click { row, .. } | Action::ContextSelect(row) if row >= self.visible.len()
            );
            if !stale {
                self.apply(action);
            }
        }
    }
}

impl eframe::App for RilesApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.update_state();
        // Closing in the middle of a copy would leave half-written files.
        if self.pending_operations > 0 && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.error = Some("Still working on files. Close again when it is done.".to_owned());
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.draw(ui);
        // Actions applied during this frame show up in the next one.
        if ui.input(|i| !i.events.is_empty()) {
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests;
