//! The clipboard, drag and drop, FTP, archive folders, tag settings and shell menu entries.

use super::{Action, Dialog, RilesApp, pane};
use crate::clipboard::{Clipboard, Files};
use crate::data::Request;
use crate::dnd::{self, Dropped, Target};
use crate::location;
use crate::remote::Locked;
use crate::shell_menu::{About, ShellMenu};
use crate::tasks::Operation;
use eframe::egui::{self, Pos2, Rect, Ui};
use riles_data::tags::Tag;
use riles_ftp::{Credentials, FtpUrl};
use riles_shell::DropEffect;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long a drag rests on a tab before the tab is shown.
const TAB_SWITCH: Duration = Duration::from_millis(700);

/// Files from an archive that are opened straight away. Anything that could run is only
/// extracted where the user asks.
const SAFE_TO_OPEN: &[&str] = &[
    "txt", "md", "log", "csv", "json", "xml", "ini", "jpg", "jpeg", "png", "gif", "bmp", "webp",
    "pdf", "mp3", "wav", "mp4",
];

/// A rectangle being dragged over the items to select them.
pub struct Band {
    pub origin: Pos2,
    /// Kept selected, when started with Ctrl.
    pub base: Vec<PathBuf>,
}

impl RilesApp {
    /// Switches to the Windows clipboard, drag and drop and menus of this window.
    pub fn use_window(&mut self, hwnd: isize) {
        self.clipboard = Clipboard::System(hwnd);
        match crate::native::Window::new(hwnd, self.dnd.clone(), self.ctx.clone()) {
            Ok(window) => self.window = Some(window),
            Err(error) => self.error = Some(format!("Drag and drop is unavailable: {error}")),
        }
    }

    /// Notes that files dropped on `rect` go to `target`.
    pub fn drop_zone(&self, ui: &Ui, rect: Rect, target: Target) {
        self.zone(rect.intersect(ui.clip_rect()), target, None);
    }

    pub fn zone(&self, rect: Rect, target: Target, tab: Option<usize>) {
        if rect.is_positive() {
            let zone = dnd::Zone { rect, target, tab };
            self.dnd.borrow_mut().zones.push(zone);
        }
    }

    pub fn can_paste(&self) -> bool {
        self.held().is_some() || self.clipboard.has_files()
    }

    /// Items copied inside a server or archive, which the Windows clipboard cannot hold.
    /// They give way to anything copied later.
    fn held(&self) -> Option<&Vec<PathBuf>> {
        self.held
            .as_ref()
            .filter(|(_, sequence)| *sequence == self.clipboard.sequence())
            .map(|(paths, _)| paths)
    }

    pub fn is_cut(&self, path: &Path) -> bool {
        self.cut
            .as_ref()
            .is_some_and(|(paths, _)| paths.iter().any(|p| p == path))
    }

    pub(super) fn copy(&mut self, cut: bool) {
        let paths = self.pane().selected_paths();
        if paths.is_empty() {
            return;
        }
        if paths.iter().any(|path| location::is_remote(path)) {
            if cut {
                self.notice = Some("Items here can be copied, not cut".to_owned());
            } else {
                self.cut = None;
                self.held = Some((paths, self.clipboard.sequence()));
            }
            return;
        }
        self.held = None;
        self.cut = cut.then(|| (paths.clone(), None));
        self.awaiting += 1;
        self.tasks.copy_files(self.clipboard.clone(), paths, cut);
    }

    pub(super) fn copy_path(&mut self) {
        let pane = self.pane();
        let mut paths = pane.selected_paths();
        if paths.is_empty() && (!pane.is_virtual() || location::is_remote(&pane.current)) {
            paths.push(pane.current.clone());
        }
        if paths.is_empty() {
            return;
        }
        let lines: Vec<String> = paths.iter().map(|p| location::display(p)).collect();
        self.ctx.copy_text(lines.join("\n"));
        self.clipboard.replaced_by_text();
    }

    pub(super) fn written(&mut self, result: Result<u32, String>) {
        match result {
            Ok(sequence) => {
                if let Some((_, written)) = &mut self.cut {
                    *written = Some(sequence);
                }
            }
            Err(error) => {
                self.cut = None;
                self.error = Some(format!("Cannot use the clipboard: {error}"));
            }
        }
    }

    pub(super) fn paste_into(&mut self, folder: PathBuf) {
        if location::in_archive(&folder).is_some() {
            self.error = Some("Files cannot be added to an archive".to_owned());
        } else if pane::is_virtual(&folder) && !location::is_ftp(&folder) {
        } else if let Some(items) = self.held().cloned() {
            self.transfer(items, folder);
        } else {
            self.awaiting += 1;
            self.tasks.read_clipboard(self.clipboard.clone(), folder);
        }
    }

    pub(super) fn pasted(&mut self, folder: PathBuf, result: Result<Option<Files>, String>) {
        let files = match result {
            Ok(Some(files)) if !files.paths.is_empty() => files,
            Ok(_) => return,
            Err(error) => {
                self.error = Some(format!("Cannot read the clipboard: {error}"));
                return;
            }
        };
        if location::is_ftp(&folder) {
            // Nothing local is removed after an upload.
            if files.cut {
                self.notice = Some("Uploading; the originals are kept".to_owned());
            }
            self.transfer(files.paths, folder);
        } else if !files.cut {
            self.run(Operation::Copy {
                sources: files.paths,
                folder,
            });
        } else if self.consumed != Some(files.sequence) {
            // A second Ctrl+V before the move is done must not start it again.
            self.consumed = Some(files.sequence);
            self.run(Operation::Move {
                sources: files.paths,
                folder,
                cut: Some(files.sequence),
            });
        }
    }

    /// After a move of cut items: empties the clipboard if all of them arrived.
    pub(super) fn moved_cut(&mut self, sequence: u32, succeeded: bool) {
        if succeeded {
            self.awaiting += 1;
            self.tasks.clear_clipboard(self.clipboard.clone(), sequence);
        } else {
            self.consumed = None;
        }
    }

    /// Copies items into a folder, to or from a server or out of an archive as needed.
    pub(super) fn transfer(&mut self, items: Vec<PathBuf>, folder: PathBuf) {
        if items.is_empty() {
            return;
        }
        let local = !items.iter().any(|item| location::is_remote(item));
        if location::is_ftp(&folder) && local {
            let job = self.tasks.upload(items, folder);
            self.jobs.push(job);
        } else if pane::is_virtual(&folder) {
            self.error = Some("Copy it to a folder on this computer first".to_owned());
        } else if local {
            self.run(Operation::Copy {
                sources: items,
                folder,
            });
        } else if items.iter().all(|item| location::is_ftp(item)) {
            let job = self.tasks.download(items, folder);
            self.jobs.push(job);
        } else if items
            .iter()
            .all(|item| location::in_archive(item).is_some())
        {
            let job = self.tasks.extract_entries(items, folder, false);
            self.jobs.push(job);
        }
    }

    /// Asks where to put items of a server or archive.
    pub(super) fn ask_copy_out(&mut self, items: Vec<PathBuf>) {
        if items.is_empty() {
            return;
        }
        let tab = self.tab();
        let other = tab
            .panes
            .iter()
            .enumerate()
            .find(|(index, pane)| *index != tab.focused && !pane.is_virtual())
            .map(|(_, pane)| pane.current.clone());
        let destination = other
            .or_else(dirs::download_dir)
            .map(|folder| folder.display().to_string())
            .unwrap_or_default();
        self.dialog = Some(Dialog::CopyOut { items, destination });
    }

    /// Opens files of a server or archive.
    pub(super) fn open_remote(&mut self, files: Vec<PathBuf>) {
        let safe = |path: &PathBuf| {
            location::in_archive(path).is_some()
                && path.extension().is_some_and(|extension| {
                    SAFE_TO_OPEN
                        .iter()
                        .any(|safe| extension.eq_ignore_ascii_case(safe))
                })
        };
        match files.as_slice() {
            [one] if safe(one) => {
                let folder = std::env::temp_dir().join("Riles").join(format!(
                    "{}-{}",
                    std::process::id(),
                    self.tasks.next_id()
                ));
                let job = self.tasks.extract_entries(files, folder, true);
                self.jobs.push(job);
            }
            _ => self.ask_copy_out(files),
        }
    }

    pub(super) fn trash(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
        } else if paths.iter().any(|p| location::in_archive(p).is_some()) {
            self.error = Some("Items in an archive cannot be deleted".to_owned());
        } else if paths.iter().any(|p| location::is_ftp(p)) {
            // A server has no Recycle Bin, so this always asks.
            self.dialog = Some(Dialog::ConfirmRemoteDelete(paths));
        } else if self.settings.confirm_delete {
            self.dialog = Some(Dialog::ConfirmDelete(paths));
        } else {
            self.run(Operation::Trash(paths));
        }
    }

    pub fn go_to_server(&mut self, address: &str) {
        match FtpUrl::parse(address.trim().trim_matches('"')) {
            Ok((url, login)) => {
                if let Some(login) = login {
                    self.tasks.remote.logins.set(&url, login);
                }
                // The address without the login is what tabs and history keep.
                self.apply(Action::Navigate(url.to_string().into()));
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    pub(super) fn log_in(&mut self, url: &str, user: String, password: String) {
        let Ok((url, _)) = FtpUrl::parse(url) else {
            return;
        };
        let login = if user.is_empty() {
            Credentials::anonymous()
        } else {
            Credentials::new(user, password)
        };
        self.tasks.remote.logins.set(&url, login);
        self.reload_where(|folder| {
            location::is_ftp(folder)
                && FtpUrl::parse(&folder.to_string_lossy())
                    .is_ok_and(|(other, _)| other.host == url.host && other.port == url.port)
        });
    }

    pub(super) fn unlock(&mut self, archive: PathBuf, password: String) {
        self.tasks.remote.set_password(archive.clone(), password);
        self.reload_where(|folder| {
            location::in_archive(folder).is_some_and(|(of, _)| of == archive)
        });
    }

    fn reload_where(&mut self, matches: impl Fn(&Path) -> bool) {
        for pane in self.tabs.iter_mut().flat_map(|tab| &mut tab.panes) {
            if matches(&pane.current) {
                pane.refresh(&self.tasks);
            }
        }
    }

    pub(super) fn locked(&mut self, id: u64, locked: Locked) {
        let Some(pane) = self
            .tabs
            .iter_mut()
            .flat_map(|tab| &mut tab.panes)
            .find(|pane| pane.listing_id == id)
        else {
            return;
        };
        pane.loading = false;
        pane.entries.clear();
        pane.update_visible();
        pane.list_error = Some("Signing in is needed. Press F5 to try again.".to_owned());
        if self.dialog.is_some() {
            return;
        }
        self.dialog = Some(match locked {
            Locked::Login { url, wrong } => Dialog::FtpLogin {
                url,
                user: String::new(),
                password: String::new(),
                wrong,
            },
            Locked::Password { archive, wrong } => Dialog::ArchivePassword {
                archive,
                password: String::new(),
                wrong,
            },
        });
    }

    pub(super) fn start_drag(&mut self, row: usize) {
        let pane = self.pane_mut();
        if row >= pane.visible.len() {
            return;
        }
        if !pane.selection.contains(&pane.entry(row).path) {
            pane.click(row, false, false);
        }
        let paths = pane.selected_paths();
        if paths.iter().any(|path| location::is_remote(path)) {
            // These are not files Windows knows, so the drag stays inside the app.
            self.inner_drag = paths;
        } else if let Some(window) = &self.window {
            self.dnd.borrow_mut().outgoing = paths;
            window.start_drag();
        }
    }

    /// Follows a drag of server or archive items, and copies them where they are let go.
    pub(super) fn inner_drag(&mut self, ctx: &egui::Context) {
        if self.inner_drag.is_empty() {
            return;
        }
        let (at, down) = ctx.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
        let target = at.and_then(|at| {
            let state = self.dnd.borrow();
            match &state.zone_at(at)?.target {
                Target::Folder(folder) if !pane::is_virtual(folder) => Some(folder.clone()),
                _ => None,
            }
        });
        if !down {
            let items = std::mem::take(&mut self.inner_drag);
            if let Some(folder) = target {
                self.transfer(items, folder);
            }
            return;
        }
        if let Some(at) = at {
            let text = match &target {
                Some(folder) => format!("Copy to {}", pane::title(folder)),
                None => format!("{} items", self.inner_drag.len()),
            };
            egui::Area::new(egui::Id::unique("inner-drag"))
                .order(egui::Order::Tooltip)
                .fixed_pos(at + egui::vec2(16.0, 8.0))
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.add(egui::Label::new(text).extend());
                    });
                });
        }
    }

    fn dropped(&mut self, dropped: Dropped) {
        let Dropped {
            paths,
            target,
            effect,
            ask,
        } = dropped;
        match target {
            Target::Folder(folder) if ask => {
                if self.dialog.is_none() {
                    self.dialog = Some(Dialog::DropChoice { paths, folder });
                }
            }
            Target::Folder(folder) if location::is_ftp(&folder) => self.transfer(paths, folder),
            Target::Folder(folder) => match effect {
                DropEffect::Move => self.run(Operation::Move {
                    sources: paths,
                    folder,
                    cut: None,
                }),
                DropEffect::Copy => self.transfer(paths, folder),
                DropEffect::Link | DropEffect::None => {}
            },
            Target::Tag(id) => self.tasks.data(Request::SetTag {
                paths,
                id,
                on: true,
            }),
            Target::RecycleBin => self.trash(paths),
        }
    }

    /// What came of drags, context menu entries and the clipboard since the last frame.
    pub(super) fn update_shell(&mut self) {
        if let Some((_, Some(sequence))) = &self.cut
            && *sequence != self.clipboard.sequence()
        {
            self.cut = None;
        }
        let (dropped, finished, failed, hover_tab) = {
            let mut state = self.dnd.borrow_mut();
            (
                std::mem::take(&mut state.dropped),
                std::mem::take(&mut state.finished),
                state.failed.take(),
                state.hover_tab,
            )
        };
        for drop in dropped {
            self.dropped(drop);
        }
        if finished {
            // Another program may have moved the files away.
            for pane in self.tabs.iter_mut().flat_map(|tab| &mut tab.panes) {
                pane.columns.clear();
                if pane.search.is_none() && !location::is_remote(&pane.current) {
                    pane.reload(&self.tasks);
                }
            }
        }
        if failed.is_some() {
            self.error = failed;
        }
        if let Some((tab, since)) = hover_tab
            && tab != self.active
        {
            let now = Instant::now();
            if now >= since + TAB_SWITCH {
                self.select_tab(tab);
            } else {
                self.ctx.request_repaint_after(since + TAB_SWITCH - now);
            }
        }
        if let Some(menu) = &mut self.shell_menu
            && menu.poll(&self.ctx)
        {
            self.ctx.request_repaint_after(Duration::from_millis(50));
        }
        let mut ran = false;
        let mut failure = None;
        self.shell_running
            .retain_mut(|command| match command.poll() {
                Some(result) => {
                    ran = true;
                    failure = result.err().map(|e| format!("The command failed: {e}"));
                    false
                }
                None => true,
            });
        if ran {
            self.apply(Action::Refresh);
        }
        if failure.is_some() {
            self.error = failure;
        }
        if !self.shell_running.is_empty() {
            self.ctx.request_repaint_after(Duration::from_millis(200));
        }
    }

    pub(super) fn open_shell_menu(&mut self, about: About) {
        let extended = self.ctx.input(|i| i.modifiers.shift);
        self.shell_menu = Some(ShellMenu::open(about, extended));
    }

    pub(super) fn invoke_shell(&mut self, id: u32) {
        if let Some(command) = self.shell_menu.as_ref().and_then(|menu| menu.invoke(id)) {
            self.shell_running.push(command);
        }
    }

    /// The tag with that name, other than `id`.
    pub fn tag_named(&self, name: &str, id: &str) -> Option<&Tag> {
        let name = name.trim().to_lowercase();
        self.tags
            .iter()
            .find(|tag| tag.id != id && tag.name.to_lowercase() == name)
    }

    pub(super) fn create_tag(&mut self, name: &str, color: String) {
        let name = name.trim().to_owned();
        if !name.is_empty() && self.tag_named(&name, "").is_none() {
            self.tasks.data(Request::CreateTag { name, color });
        }
    }

    pub(super) fn edit_tag(&mut self, id: String, name: &str, color: String) {
        let name = name.trim().to_owned();
        if name.is_empty() || self.tag_named(&name, &id).is_some() {
            return;
        }
        // Views of the tag follow its new name.
        if let Some(old) = self.tags.iter().find(|tag| tag.id == id) {
            let (old, new) = (pane::tag_folder(&old.name), pane::tag_folder(&name));
            for pane in self.tabs.iter_mut().flat_map(|tab| &mut tab.panes) {
                if pane.current == old {
                    pane.current = new.clone();
                    pane.path_text = pane::display_path(&new);
                }
            }
        }
        self.tasks.data(Request::EditTag { id, name, color });
    }
}
