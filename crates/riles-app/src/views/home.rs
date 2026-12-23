//! The Home page: quick access, drives, network locations and recent files.

use super::features;
use super::widgets::{self, highlight, icon_at, menu_item};
use crate::app::{Action, RilesApp, pane};
use crate::dnd::Target;
use crate::icons::own;
use crate::shell::Drive;
use crate::{format, icon_data, theme};
use eframe::egui::{self, Align2, CornerRadius, Rect, Response, RichText, Sense, pos2, vec2};
use riles_core::Entry;
use std::path::Path;

const RECENT_SHOWN: usize = 20;

pub fn show(app: &RilesApp, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| {
            egui::Frame::new()
                .inner_margin(egui::Margin::same(12))
                .show(ui, |ui| widgets_list(app, ui, actions));
        });
}

fn widgets_list(app: &RilesApp, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    ui.set_min_width(ui.available_width());
    if header(app, ui, actions, "Quick access") {
        ui.horizontal_wrapped(|ui| {
            for folder in app.pinned() {
                let response = folder_card(app, ui, &folder);
                open_folder(&response, &folder, actions);
                app.drop_zone(ui, response.rect, Target::Folder(folder.clone()));
                response.context_menu(|ui| {
                    if menu_item(ui, "Open in new tab", "", true) {
                        actions.push(Action::NewTabAt(folder.clone()));
                    }
                    if menu_item(ui, "Unpin from Quick access", "", true) {
                        actions.push(Action::Unpin(folder.clone()));
                    }
                });
            }
        });
    }
    let (local, network): (Vec<_>, Vec<_>) = app.drives.iter().partition(|d| !d.network);
    for (title, drives) in [("Drives", local), ("Network locations", network)] {
        if drives.is_empty() || !header(app, ui, actions, title) {
            continue;
        }
        ui.horizontal_wrapped(|ui| {
            for drive in drives {
                let response = drive_card(app, ui, drive);
                open_folder(&response, &drive.path, actions);
                app.drop_zone(ui, response.rect, Target::Folder(drive.path.clone()));
                response.context_menu(|ui| {
                    if menu_item(ui, "Open in new tab", "", true) {
                        actions.push(Action::NewTabAt(drive.path.clone()));
                    }
                });
            }
        });
    }
    tag_cards(app, ui, actions);
    let windows: Vec<&Entry> = app
        .recent
        .iter()
        .filter(|entry| {
            let name = shortcut_name(entry);
            !app.recent_files
                .iter()
                .any(|p| p.file_name().is_some_and(|n| n.to_string_lossy() == name))
        })
        .collect();
    if (!app.recent_files.is_empty() || !windows.is_empty())
        && header(app, ui, actions, "Recent files")
    {
        for path in app.recent_files.iter().take(RECENT_SHOWN) {
            riles_recent_row(app, ui, path, actions);
        }
        let room = RECENT_SHOWN.saturating_sub(app.recent_files.len());
        for entry in windows.into_iter().take(room) {
            recent_row(app, ui, entry, actions);
        }
    }
}

fn shortcut_name(entry: &Entry) -> &str {
    entry.name.strip_suffix(".lnk").unwrap_or(&entry.name)
}

fn riles_recent_row(app: &RilesApp, ui: &mut egui::Ui, path: &Path, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
        match app.icons.for_path(path, 32) {
            Some(texture) => super::info_pane::picture(ui, &texture, rect),
            None => icon_at(ui, &icon_data::FILE, rect.center(), 16.0),
        }
        let response = ui.add(egui::Button::new(pane::title(path)).frame_when_inactive(false));
        if response.clicked() {
            actions.push(Action::OpenItem(path.to_path_buf()));
        }
        if let Some(folder) = path.parent() {
            ui.label(RichText::new(folder.display().to_string()).small().weak());
        }
        response.context_menu(|ui| {
            if menu_item(ui, "Open file location", "", true) {
                actions.push(Action::Reveal(path.to_path_buf()));
            }
            if menu_item(ui, "Remove from list", "", true) {
                actions.push(Action::RemoveRecent(path.to_path_buf()));
            }
            if menu_item(ui, "Clear recent files", "", true) {
                actions.push(Action::ClearRecent);
            }
        });
    });
}

/// The "File tags" widget: a card for each tag that is on something.
fn tag_cards(app: &RilesApp, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    let used: Vec<_> = app
        .tags
        .iter()
        .map(|tag| (tag, app.files_with_tag(&tag.id)))
        .filter(|(_, files)| !files.is_empty())
        .collect();
    if used.is_empty() || !header(app, ui, actions, "File tags") {
        return;
    }
    let colors = theme::colors(ui.visuals());
    ui.horizontal_wrapped(|ui| {
        for (tag, files) in used {
            widgets::card(colors.card, colors.stroke)
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.allocate_ui(vec2(220.0, 150.0), |ui| {
                        ui.set_min_size(vec2(220.0, 150.0));
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                features::dot(ui, tag);
                                ui.strong(&tag.name);
                                if ui.small_button("View all").clicked() {
                                    let folder = pane::tag_folder(&tag.name);
                                    actions.push(Action::Navigate(folder));
                                }
                            });
                            for path in files.into_iter().take(4) {
                                let button = egui::Button::new(pane::title(path))
                                    .frame_when_inactive(false)
                                    .truncate();
                                let response = ui.add(button);
                                if response.clicked() {
                                    actions.push(Action::OpenItem(path.clone()));
                                }
                                response.on_hover_text(path.display().to_string());
                            }
                        });
                    });
                });
        }
    });
}

fn open_folder(response: &Response, folder: &Path, actions: &mut Vec<Action>) {
    if response.clicked() {
        actions.push(Action::Navigate(folder.to_path_buf()));
    }
    if response.middle_clicked() {
        actions.push(Action::NewTabAt(folder.to_path_buf()));
    }
}

/// A collapsible widget title. Returns whether the widget is open.
fn header(
    app: &RilesApp,
    ui: &mut egui::Ui,
    actions: &mut Vec<Action>,
    name: &'static str,
) -> bool {
    // Kept apart from the sidebar sections of the same name.
    let key: &'static str = match name {
        "Quick access" => "home:quick",
        "Drives" => "home:drives",
        "Network locations" => "home:network",
        "File tags" => "home:tags",
        _ => "home:recent",
    };
    let open = !app.settings.collapsed.iter().any(|c| c == key);
    ui.add_space(8.0);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    highlight(ui, rect, &response);
    let chevron = if open {
        &own::CHEVRON_DOWN
    } else {
        &own::CHEVRON_RIGHT
    };
    icon_at(ui, chevron, pos2(rect.left() + 12.0, rect.center().y), 10.0);
    widgets::text_at(
        ui,
        pos2(rect.left() + 28.0, rect.center().y),
        Align2::LEFT_CENTER,
        name,
        egui::FontId::proportional(15.0),
        theme::colors(ui.visuals()).text,
        rect.width() - 40.0,
    );
    if response.clicked() {
        actions.push(Action::ToggleSection(key));
    }
    ui.add_space(4.0);
    open
}

fn card_background(ui: &egui::Ui, rect: Rect, response: &Response) {
    let colors = theme::colors(ui.visuals());
    ui.painter().rect(
        rect,
        CornerRadius::same(8),
        colors.card,
        egui::Stroke::new(1.0, colors.stroke),
        egui::StrokeKind::Inside,
    );
    highlight(ui, rect, response);
}

fn folder_card(app: &RilesApp, ui: &mut egui::Ui, folder: &Path) -> Response {
    let colors = theme::colors(ui.visuals());
    let (rect, response) = ui.allocate_exact_size(vec2(112.0, 108.0), Sense::click());
    card_background(ui, rect, &response);
    let picture =
        Rect::from_center_size(pos2(rect.center().x, rect.top() + 44.0), vec2(56.0, 56.0));
    match app.icons.for_path(folder, 96) {
        Some(texture) => super::info_pane::picture(ui, &texture, picture),
        None => icon_at(ui, &icon_data::FOLDER, picture.center(), 48.0),
    }
    widgets::text_at(
        ui,
        pos2(rect.center().x, rect.bottom() - 16.0),
        Align2::CENTER_CENTER,
        &pane::title(folder),
        widgets::small(ui),
        colors.text,
        rect.width() - 12.0,
    );
    response.on_hover_text(folder.display().to_string())
}

fn drive_card(app: &RilesApp, ui: &mut egui::Ui, drive: &Drive) -> Response {
    let colors = theme::colors(ui.visuals());
    let (rect, response) = ui.allocate_exact_size(vec2(280.0, 80.0), Sense::click());
    card_background(ui, rect, &response);
    let picture =
        Rect::from_center_size(pos2(rect.left() + 36.0, rect.center().y), vec2(40.0, 40.0));
    match app.icons.for_path(&drive.path, 64) {
        Some(texture) => super::info_pane::picture(ui, &texture, picture),
        None => icon_at(ui, &own::DRIVE, picture.center(), 40.0),
    }
    let left = rect.left() + 68.0;
    let width = rect.right() - 12.0 - left;
    widgets::text_at(
        ui,
        pos2(left, rect.top() + 20.0),
        Align2::LEFT_CENTER,
        &drive.label,
        widgets::body(ui),
        colors.text,
        width,
    );
    if drive.total > 0 {
        let used = 1.0 - drive.free as f32 / drive.total as f32;
        let bar = Rect::from_min_size(pos2(left, rect.top() + 36.0), vec2(width, 5.0));
        ui.painter().rect_filled(bar, 3.0, colors.stroke);
        let mut filled = bar;
        filled.set_width(width * used.clamp(0.0, 1.0));
        let color = if used > 0.9 {
            colors.critical
        } else {
            colors.accent
        };
        ui.painter().rect_filled(filled, 3.0, color);
        let space = format!(
            "{} free of {}",
            format::size(drive.free),
            format::size(drive.total)
        );
        widgets::text_at(
            ui,
            pos2(left, rect.top() + 58.0),
            Align2::LEFT_CENTER,
            &space,
            widgets::small(ui),
            colors.text_secondary,
            width,
        );
    }
    response
}

fn recent_row(app: &RilesApp, ui: &mut egui::Ui, entry: &Entry, actions: &mut Vec<Action>) {
    // These are shortcuts named after what they point to.
    let name = shortcut_name(entry);
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
        match app.icons.get(entry, 32) {
            Some(texture) => super::info_pane::picture(ui, &texture, rect),
            None => icon_at(ui, &icon_data::FILE, rect.center(), 16.0),
        }
        let button = egui::Button::new(name).frame_when_inactive(false);
        if ui.add(button).clicked() {
            actions.push(Action::OpenPath(entry.path.clone()));
        }
        ui.label(RichText::new(format::date(entry.modified)).small().weak());
    });
}
