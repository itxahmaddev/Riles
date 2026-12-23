//! Context menus and the menus behind toolbar buttons.

use super::features;
use super::widgets::{menu_check, menu_item};
use crate::app::{Action, Pane, RilesApp, pane};
use crate::location;
use crate::settings::Layout;
use crate::shell_menu::{About, Entries, Item, ShellMenu};
use eframe::egui;
use riles_core::{Entry, SortKey};

pub fn item_menu(
    app: &RilesApp,
    pane: &Pane,
    entry: &Entry,
    ui: &mut egui::Ui,
    actions: &mut Vec<Action>,
) {
    if location::is_remote(&entry.path) {
        remote_item_menu(app, pane, entry, ui, actions);
        return;
    }
    if menu_item(ui, "Open", "Enter", true) {
        actions.push(Action::Open);
    }
    if entry.is_dir {
        if menu_item(ui, "Open in new tab", "", true) {
            actions.push(Action::NewTabAt(entry.path.clone()));
        }
        if menu_item(ui, "Open in other pane", "", true) {
            actions.push(Action::OpenInOtherPane(entry.path.clone()));
        }
        if app.pinned().contains(&entry.path) {
            if menu_item(ui, "Unpin from sidebar", "", true) {
                actions.push(Action::Unpin(entry.path.clone()));
            }
        } else if menu_item(ui, "Pin to sidebar", "", true) {
            actions.push(Action::Pin(entry.path.clone()));
        }
    }
    if (pane.search.is_some() || pane.is_virtual()) && menu_item(ui, "Open file location", "", true)
    {
        actions.push(Action::OpenLocation);
    }
    ui.separator();
    if menu_item(ui, "Cut", "Ctrl+X", true) {
        actions.push(Action::Cut);
    }
    if menu_item(ui, "Copy", "Ctrl+C", true) {
        actions.push(Action::Copy);
    }
    if menu_item(ui, "Copy path", "Ctrl+Shift+C", true) {
        actions.push(Action::CopyPath);
    }
    if entry.is_dir && menu_item(ui, "Paste into folder", "Ctrl+Shift+V", app.can_paste()) {
        actions.push(Action::PasteIntoSelection);
    }
    if menu_item(ui, "Rename", "F2", pane.selection.len() == 1) {
        actions.push(Action::AskRename);
    }
    if menu_item(ui, "Delete", "Del", true) {
        actions.push(Action::Trash);
    }
    ui.separator();
    features::archive_entries(app, pane, ui, actions);
    features::tag_entries(app, pane, ui, actions);
    ui.separator();
    if menu_item(ui, "Properties", "Alt+Enter", true) {
        actions.push(Action::Properties);
    }
    // The shell menu is for items of one folder, as search results need not be.
    let selected = pane.selected_paths();
    let parent = selected.first().and_then(|path| path.parent());
    if selected.iter().all(|path| path.parent() == parent) && !selected.is_empty() {
        shell_entries(app, About::Items(selected), ui, actions);
    }
}

/// The menu of an item on a server or in an archive.
fn remote_item_menu(
    app: &RilesApp,
    pane: &Pane,
    entry: &Entry,
    ui: &mut egui::Ui,
    actions: &mut Vec<Action>,
) {
    let server = location::is_ftp(&entry.path);
    if menu_item(ui, "Open", "Enter", true) {
        actions.push(Action::Open);
    }
    if entry.is_dir {
        if menu_item(ui, "Open in new tab", "", true) {
            actions.push(Action::NewTabAt(entry.path.clone()));
        }
        if menu_item(ui, "Open in other pane", "", true) {
            actions.push(Action::OpenInOtherPane(entry.path.clone()));
        }
    }
    ui.separator();
    if menu_item(ui, "Copy", "Ctrl+C", true) {
        actions.push(Action::Copy);
    }
    if menu_item(ui, "Copy path", "Ctrl+Shift+C", true) {
        actions.push(Action::CopyPath);
    }
    let out = if server {
        "Download..."
    } else {
        "Extract to..."
    };
    if menu_item(ui, out, "", true) {
        actions.push(Action::CopyOut(pane.selected_paths()));
    }
    if server {
        if entry.is_dir && menu_item(ui, "Paste into folder", "Ctrl+Shift+V", app.can_paste()) {
            actions.push(Action::PasteIntoSelection);
        }
        if menu_item(ui, "Rename", "F2", pane.selection.len() == 1) {
            actions.push(Action::AskRename);
        }
        if menu_item(ui, "Delete", "Del", true) {
            actions.push(Action::Trash);
        }
    }
    ui.separator();
    if menu_item(ui, "Properties", "Alt+Enter", true) {
        actions.push(Action::Properties);
    }
}

/// What Explorer's extensions offer, loaded when the submenu is opened.
fn shell_entries(app: &RilesApp, about: About, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    ui.separator();
    ui.menu_button("Show more options", |ui| {
        let Some(menu) = app.shell_menu.as_ref().filter(|m| m.about == about) else {
            actions.push(Action::ShellOpen(about.clone()));
            ui.spinner();
            return;
        };
        shell_list(menu, &menu.entries, ui, actions);
    });
}

fn shell_list(menu: &ShellMenu, entries: &Entries, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    match entries {
        Entries::Loading => {
            ui.spinner();
        }
        Entries::Failed(error) => {
            ui.weak(error);
        }
        Entries::Ready(items) if items.is_empty() => {
            ui.weak("No more options");
        }
        Entries::Ready(items) => {
            egui::ScrollArea::vertical()
                .max_height(480.0)
                .show(ui, |ui| {
                    for (index, item) in items.iter().enumerate() {
                        ui.push_id(index, |ui| shell_item(menu, item, ui, actions));
                    }
                });
        }
    }
}

fn shell_item(menu: &ShellMenu, item: &Item, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    let data = &item.data;
    if data.separator {
        ui.separator();
        return;
    }
    let mark = if data.checked { "• " } else { "" };
    let text = format!("{mark}{}", data.label);
    let text = if data.default {
        egui::RichText::new(text).strong()
    } else {
        egui::RichText::new(text)
    };
    ui.horizontal(|ui| {
        match &item.icon {
            Some(icon) => ui.image(egui::load::SizedTexture::new(icon, egui::vec2(16.0, 16.0))),
            None => ui.allocate_response(egui::vec2(16.0, 16.0), egui::Sense::hover()),
        };
        if let Some(id) = data.submenu {
            ui.add_enabled_ui(data.enabled, |ui| {
                ui.menu_button(text, |ui| match menu.submenu(id) {
                    Some(entries) => shell_list(menu, entries, ui, actions),
                    None => {
                        actions.push(Action::ShellSubmenu(id));
                        ui.spinner();
                    }
                });
            });
        } else {
            let button = egui::Button::new(text)
                .frame_when_inactive(false)
                .min_size(egui::vec2(200.0, 24.0));
            if ui
                .add_enabled(data.enabled && data.id.is_some(), button)
                .clicked()
                && let Some(id) = data.id
            {
                actions.push(Action::ShellInvoke(id));
                ui.close();
            }
        }
    });
}

pub fn folder_menu(app: &RilesApp, pane: &Pane, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    ui.menu_button("Layout", |ui| layout_menu(app, pane, ui, actions));
    ui.menu_button("Sort by", |ui| sort_menu(pane, ui, actions));
    if menu_item(ui, "Refresh", "F5", true) {
        actions.push(Action::Refresh);
    }
    if menu_item(ui, "Undo", "Ctrl+Z", true) {
        actions.push(Action::Undo);
    }
    if menu_item(ui, "Redo", "Ctrl+Y", true) {
        actions.push(Action::Redo);
    }
    ui.separator();
    if location::is_ftp(&pane.current) {
        if menu_item(ui, "New folder", "Ctrl+Shift+N", true) {
            actions.push(Action::AskNewFolder);
        }
        if menu_item(ui, "Paste", "Ctrl+V", app.can_paste()) {
            actions.push(Action::Paste);
        }
    }
    if location::is_remote(&pane.current)
        && menu_item(ui, "Select all", "Ctrl+A", !pane.visible.is_empty())
    {
        actions.push(Action::SelectAll);
    }
    if pane.is_virtual() {
        return;
    }
    ui.menu_button("New", |ui| new_menu(ui, false, actions));
    if menu_item(ui, "Paste", "Ctrl+V", app.can_paste()) {
        actions.push(Action::Paste);
    }
    if menu_item(ui, "Select all", "Ctrl+A", !pane.visible.is_empty()) {
        actions.push(Action::SelectAll);
    }
    ui.separator();
    if menu_item(ui, "Open terminal here", "Ctrl+`", true) {
        actions.push(Action::OpenTerminal);
    }
    features::git_menu(pane, ui, actions);
    if !app.pinned().contains(&pane.current) && menu_item(ui, "Pin folder to sidebar", "", true) {
        actions.push(Action::Pin(pane.current.clone()));
    }
    if pane.current != pane::home() {
        let about = About::Folder(pane.current.clone());
        shell_entries(app, about, ui, actions);
    }
}

pub fn new_menu(ui: &mut egui::Ui, server: bool, actions: &mut Vec<Action>) {
    if menu_item(ui, "Folder", "Ctrl+Shift+N", true) {
        actions.push(Action::AskNewFolder);
    }
    if !server && menu_item(ui, "Text document", "", true) {
        actions.push(Action::AskNewFile);
    }
}

pub fn sort_menu(pane: &Pane, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    for (name, key) in [
        ("Name", SortKey::Name),
        ("Date modified", SortKey::Modified),
        ("Type", SortKey::Kind),
        ("Size", SortKey::Size),
    ] {
        if menu_check(ui, pane.sort_key == key, name, "") && pane.sort_key != key {
            actions.push(Action::Sort(key));
        }
    }
    ui.separator();
    for (name, ascending) in [("Ascending", true), ("Descending", false)] {
        if menu_check(ui, pane.ascending == ascending, name, "") {
            actions.push(Action::SortDirection(ascending));
        }
    }
}

pub fn layout_menu(app: &RilesApp, pane: &Pane, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    for (layout, name) in Layout::ALL {
        let shortcut = match layout {
            Layout::Details => "Ctrl+Shift+1",
            Layout::List => "Ctrl+Shift+2",
            Layout::Grid => "Ctrl+Shift+4",
            Layout::Columns => "Ctrl+Shift+5",
        };
        if menu_check(ui, pane.layout == layout, name, shortcut) {
            actions.push(Action::SetLayout(layout));
        }
    }
    ui.separator();
    let size = app.settings.icon_size;
    if menu_item(ui, "Larger", "Ctrl++", size < 4) {
        actions.push(Action::IconSize(1));
    }
    if menu_item(ui, "Smaller", "Ctrl+-", size > 0) {
        actions.push(Action::IconSize(-1));
    }
}
