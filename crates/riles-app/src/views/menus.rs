//! Context menus and the menus behind toolbar buttons.

use super::features;
use super::widgets::{menu_check, menu_item};
use crate::app::{Action, Pane, RilesApp};
use crate::settings::Layout;
use eframe::egui;
use riles_core::{Entry, SortKey};

pub fn item_menu(
    app: &RilesApp,
    pane: &Pane,
    entry: &Entry,
    ui: &mut egui::Ui,
    actions: &mut Vec<Action>,
) {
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
    if pane.is_virtual() {
        return;
    }
    ui.menu_button("New", |ui| new_menu(ui, actions));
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
}

pub fn new_menu(ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    if menu_item(ui, "Folder", "Ctrl+Shift+N", true) {
        actions.push(Action::AskNewFolder);
    }
    if menu_item(ui, "Text document", "", true) {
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
