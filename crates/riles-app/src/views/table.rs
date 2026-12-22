//! The details table. Only the rows on screen are built, so huge folders stay fast.

use crate::app::{Action, RilesApp};
use crate::format;
use eframe::egui::{self, Align, Color32, CornerRadius, Label, Layout, Rect, RichText, Sense};
use egui_extras::{Column, TableBuilder};
use riles_core::{Entry, SortKey};

const ROW_HEIGHT: f32 = 22.0;

pub fn show(app: &mut RilesApp, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    // Registered before the table, so rows lie on top and this only gets the empty space.
    let background = ui.interact(
        ui.available_rect_before_wrap(),
        ui.scope_id().with("background"),
        Sense::click(),
    );
    if background.clicked() || background.secondary_clicked() {
        actions.push(Action::ClearSelection);
    }
    background.context_menu(|ui| folder_menu(app, ui, actions));

    let mut table = TableBuilder::new(ui)
        .striped(true)
        .resizable(true)
        .sense(Sense::click())
        .auto_shrink(false)
        .cell_layout(Layout::left_to_right(Align::Center))
        .column(Column::remainder().at_least(200.0).clip(true))
        .column(Column::initial(130.0).at_least(60.0).clip(true))
        .column(Column::initial(100.0).at_least(50.0).clip(true))
        .column(Column::initial(90.0).at_least(50.0).clip(true));
    if std::mem::take(&mut app.scroll_to_top) {
        table = table.vertical_scroll_offset(0.0);
    }
    if let Some(row) = app.scroll_to_row.take() {
        table = table.scroll_to_row(row, None);
    }
    let app = &*app;

    table
        .header(ROW_HEIGHT, |mut header| {
            for (title, key) in [
                ("Name", SortKey::Name),
                ("Date modified", SortKey::Modified),
                ("Type", SortKey::Kind),
                ("Size", SortKey::Size),
            ] {
                header.col(|ui| {
                    let arrow = match (app.sort_key == key, app.ascending) {
                        (false, _) => "",
                        (true, true) => " ▲",
                        (true, false) => " ▼",
                    };
                    let text = RichText::new(format!("{title}{arrow}")).strong();
                    if ui.add(egui::Button::new(text).frame(false)).clicked() {
                        actions.push(Action::Sort(key));
                    }
                });
            }
        })
        .body(|body| {
            body.rows(ROW_HEIGHT, app.visible.len(), |mut row| {
                let index = row.index();
                let entry = app.entry(index);
                row.set_selected(app.selection.contains(&entry.path));
                row.col(|ui| name_cell(app, ui, entry));
                row.col(|ui| cell(ui, format::date(entry.modified)));
                row.col(|ui| cell(ui, format::kind(entry)));
                row.col(|ui| {
                    if !entry.is_dir {
                        cell(ui, format::size(entry.size));
                    }
                });

                let response = row.response();
                if response.clicked() {
                    let modifiers = response.ctx.input(|i| i.modifiers);
                    actions.push(Action::Click {
                        row: index,
                        ctrl: modifiers.command,
                        shift: modifiers.shift,
                    });
                }
                if response.double_clicked() {
                    // The first click may have toggled the row off (Ctrl), so select it again.
                    actions.push(Action::ContextSelect(index));
                    actions.push(Action::Open);
                }
                if response.secondary_clicked() {
                    actions.push(Action::ContextSelect(index));
                }
                response.context_menu(|ui| item_menu(app, ui, actions));
            });
        });

    let note = if let Some(error) = &app.list_error {
        Some(error.as_str())
    } else if !app.visible.is_empty()
        || app.loading
        || app.search.as_ref().is_some_and(|search| search.running)
    {
        None
    } else if app.search.is_some() {
        Some("Nothing found")
    } else {
        Some("This folder is empty")
    };
    let center = background.rect.center();
    if app.loading && app.visible.is_empty() {
        egui::Spinner::new().paint_at(ui, Rect::from_center_size(center, egui::vec2(32.0, 32.0)));
    } else if let Some(note) = note {
        ui.painter().text(
            center,
            egui::Align2::CENTER_CENTER,
            note,
            egui::TextStyle::Body.resolve(ui.style()),
            ui.visuals().weak_text_color(),
        );
    }
}

fn cell(ui: &mut egui::Ui, text: String) {
    ui.add(Label::new(text).truncate());
}

fn name_cell(app: &RilesApp, ui: &mut egui::Ui, entry: &Entry) {
    icon(ui, entry.is_dir);
    let mut name = RichText::new(&entry.name);
    if entry.is_hidden {
        name = name.weak();
    }
    // Search results also show which folder they are in.
    let folder = app
        .search
        .as_ref()
        .and_then(|_| entry.path.parent()?.strip_prefix(&app.current).ok())
        .filter(|folder| !folder.as_os_str().is_empty());
    match folder {
        Some(folder) => {
            ui.add(Label::new(name));
            let folder = RichText::new(folder.display().to_string()).weak();
            ui.add(Label::new(folder).truncate());
        }
        None => {
            ui.add(Label::new(name).truncate());
        }
    }
}

/// A small folder or file picture, painted so it does not depend on any font.
fn icon(ui: &mut egui::Ui, is_dir: bool) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), Sense::hover());
    let painter = ui.painter();
    let part = |x: f32, y: f32, width: f32, height: f32| {
        Rect::from_min_size(rect.min + egui::vec2(x, y), egui::vec2(width, height))
    };
    let round = CornerRadius::same(2);
    if is_dir {
        painter.rect_filled(
            part(1.0, 2.0, 7.0, 5.0),
            round,
            Color32::from_rgb(214, 158, 46),
        );
        painter.rect_filled(
            part(1.0, 4.0, 14.0, 10.0),
            round,
            Color32::from_rgb(240, 190, 80),
        );
    } else {
        painter.rect_filled(part(3.0, 1.0, 10.0, 14.0), round, Color32::from_gray(150));
        painter.rect_filled(part(4.0, 2.0, 8.0, 12.0), round, Color32::from_gray(235));
    }
}

/// A menu entry that closes the menu when chosen.
fn entry(ui: &mut egui::Ui, text: &str, shortcut: &str, enabled: bool) -> bool {
    let button = egui::Button::new(text).shortcut_text(shortcut);
    let clicked = ui.add_enabled(enabled, button).clicked();
    if clicked {
        ui.close();
    }
    clicked
}

fn item_menu(app: &RilesApp, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    if entry(ui, "Open", "Enter", true) {
        actions.push(Action::Open);
    }
    if app.search.is_some() && entry(ui, "Open file location", "", true) {
        actions.push(Action::OpenLocation);
    }
    ui.separator();
    if entry(ui, "Cut", "Ctrl+X", true) {
        actions.push(Action::Cut);
    }
    if entry(ui, "Copy", "Ctrl+C", true) {
        actions.push(Action::Copy);
    }
    if entry(ui, "Rename", "F2", app.selection.len() == 1) {
        actions.push(Action::AskRename);
    }
    if entry(ui, "Delete", "Del", true) {
        actions.push(Action::Trash);
    }
}

fn folder_menu(app: &RilesApp, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    if entry(ui, "New folder", "Ctrl+Shift+N", true) {
        actions.push(Action::AskNewFolder);
    }
    if entry(ui, "Paste", "Ctrl+V", app.can_paste()) {
        actions.push(Action::Paste);
    }
    if entry(ui, "Select all", "Ctrl+A", !app.visible.is_empty()) {
        actions.push(Action::SelectAll);
    }
    ui.separator();
    if entry(ui, "Refresh", "F5", true) {
        actions.push(Action::Refresh);
    }
}
