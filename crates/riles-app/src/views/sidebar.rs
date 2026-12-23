//! The sidebar: Home, then the sections Files shows, then Settings.

use super::features;
use super::widgets::{self, highlight, icon_at, menu_item};
use crate::app::{Action, RilesApp, pane};
use crate::dnd::Target;
use crate::icons::{Icon, own};
use crate::{icon_data, theme};
use eframe::egui::{
    self, Align2, CornerRadius, Rect, Response, Sense, Stroke, StrokeKind, pos2, vec2,
};
use std::path::{Path, PathBuf};

pub fn show(app: &RilesApp, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    let colors = theme::colors(ui.visuals());
    let whole = ui.max_rect();
    let footer = Rect::from_min_max(pos2(whole.left(), whole.bottom() - 40.0), whole.max);
    let list = Rect::from_min_max(whole.min, pos2(whole.right(), footer.top()));

    ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| {
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                sections(app, ui, actions);
            });
    });

    ui.painter().hline(
        footer.shrink(8.0).x_range(),
        footer.top(),
        Stroke::new(1.0, colors.stroke),
    );
    ui.scope_builder(egui::UiBuilder::new().max_rect(footer), |ui| {
        ui.add_space(4.0);
        let response = item(ui, &icon_data::SETTINGS, "Settings", false);
        if response.on_hover_text("Settings (Ctrl+,)").clicked() {
            actions.push(Action::OpenSettings);
        }
    });
}

fn sections(app: &RilesApp, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    let current = &app.pane().current;
    ui.add_space(4.0);
    place(app, ui, actions, &own::HOME, "Home", &pane::home());

    if section(app, ui, actions, "Pinned") {
        for folder in app.pinned() {
            let response = place(
                app,
                ui,
                actions,
                folder_icon(&folder),
                &pane::title(&folder),
                &folder,
            );
            let pin = pos2(response.rect.right() - 16.0, response.rect.center().y);
            icon_at(ui, &icon_data::ACTIONS_PINNED_12, pin, 12.0);
            response.context_menu(|ui| {
                folder_entries(ui, actions, &folder);
                if menu_item(ui, "Unpin from sidebar", "", true) {
                    actions.push(Action::Unpin(folder.clone()));
                }
            });
        }
        let response = item(ui, &own::RECYCLE, "Recycle Bin", false);
        app.drop_zone(ui, response.rect, Target::RecycleBin);
        if response.clicked() {
            actions.push(Action::OpenRecycleBin);
        }
    }

    if !app.tags.is_empty() && section(app, ui, actions, "Tags") {
        for tag in &app.tags {
            let folder = pane::tag_folder(&tag.name);
            // No picture; the tag's color is drawn in its place.
            let response = item(ui, &BLANK, &tag.name, *current == folder);
            app.drop_zone(ui, response.rect, Target::Tag(tag.id.clone()));
            ui.painter().circle_filled(
                pos2(response.rect.left() + 26.0, response.rect.center().y),
                6.0,
                features::tag_color(tag),
            );
            if response.clicked() {
                actions.push(Action::Navigate(folder.clone()));
            }
            if response.middle_clicked() {
                actions.push(Action::NewTabAt(folder));
            }
        }
    }

    let local: Vec<_> = app.drives.iter().filter(|d| !d.network).collect();
    if section(app, ui, actions, "Drives") {
        for drive in local {
            let response = place(app, ui, actions, &own::DRIVE, &drive.label, &drive.path);
            response.context_menu(|ui| folder_entries(ui, actions, &drive.path));
        }
    }

    if !app.cloud.is_empty() && section(app, ui, actions, "Cloud Storage") {
        for drive in &app.cloud {
            // The provider's own picture, once Windows has delivered it.
            let picture = drive
                .icon
                .as_ref()
                .and_then(|icon| app.icons.for_path(icon, 32));
            let icon = if picture.is_some() {
                &BLANK
            } else {
                &own::CLOUD
            };
            let response = place(app, ui, actions, icon, &drive.name, &drive.path);
            if let Some(texture) = picture {
                let center = pos2(response.rect.left() + 26.0, response.rect.center().y);
                let rect = Rect::from_center_size(center, vec2(16.0, 16.0));
                super::info_pane::picture(ui, &texture, rect);
            }
            response.context_menu(|ui| folder_entries(ui, actions, &drive.path));
        }
    }

    let network: Vec<_> = app.drives.iter().filter(|d| d.network).collect();
    if !network.is_empty() && section(app, ui, actions, "Network") {
        for drive in network {
            place(app, ui, actions, &own::NETWORK, &drive.label, &drive.path);
        }
    }

    if !app.wsl.is_empty() && section(app, ui, actions, "WSL") {
        for name in &app.wsl {
            let path = PathBuf::from(format!(r"\\wsl.localhost\{name}\"));
            let response = item(ui, &own::TERMINAL, name, current == &path);
            app.drop_zone(ui, response.rect, Target::Folder(path.clone()));
            if response.clicked() {
                actions.push(Action::Navigate(path));
            }
        }
    }
}

fn folder_icon(folder: &Path) -> &'static Icon {
    let known: [(Option<PathBuf>, &'static Icon); 6] = [
        (dirs::desktop_dir(), &own::DESKTOP),
        (dirs::download_dir(), &own::DOWNLOADS),
        (dirs::document_dir(), &own::DOCUMENTS),
        (dirs::picture_dir(), &own::PICTURES),
        (dirs::audio_dir(), &own::MUSIC),
        (dirs::video_dir(), &own::VIDEOS),
    ];
    known
        .iter()
        .find(|(path, _)| path.as_deref() == Some(folder))
        .map_or(&icon_data::FOLDER, |(_, icon)| icon)
}

fn folder_entries(ui: &mut egui::Ui, actions: &mut Vec<Action>, folder: &Path) {
    if menu_item(ui, "Open in new tab", "", true) {
        actions.push(Action::NewTabAt(folder.to_path_buf()));
    }
    if menu_item(ui, "Open in other pane", "", true) {
        actions.push(Action::OpenInOtherPane(folder.to_path_buf()));
    }
}

const BLANK: Icon = Icon {
    size: 16.0,
    layers: &[],
};

/// A sidebar row that leads to a folder.
fn place(
    app: &RilesApp,
    ui: &mut egui::Ui,
    actions: &mut Vec<Action>,
    icon: &Icon,
    name: &str,
    path: &Path,
) -> Response {
    let response = item(ui, icon, name, app.pane().current == path);
    if !pane::is_virtual(path) {
        app.drop_zone(ui, response.rect, Target::Folder(path.to_path_buf()));
    }
    if response.clicked() {
        actions.push(Action::Navigate(path.to_path_buf()));
    }
    if response.middle_clicked() {
        actions.push(Action::NewTabAt(path.to_path_buf()));
    }
    response
}

fn item(ui: &mut egui::Ui, icon: &Icon, name: &str, selected: bool) -> Response {
    let colors = theme::colors(ui.visuals());
    let (row, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), theme::SIDEBAR_ITEM_HEIGHT),
        Sense::click(),
    );
    let rect = row.shrink2(vec2(6.0, 1.0));
    if selected {
        ui.painter().rect(
            rect,
            CornerRadius::same(4),
            colors.file_area,
            Stroke::new(1.0, colors.stroke),
            StrokeKind::Inside,
        );
        let pill =
            Rect::from_center_size(pos2(rect.left() + 1.5, rect.center().y), vec2(3.0, 16.0));
        ui.painter().rect_filled(pill, 2.0, colors.accent);
    } else {
        highlight(ui, rect, &response);
    }
    icon_at(ui, icon, pos2(rect.left() + 20.0, rect.center().y), 16.0);
    widgets::text_at(
        ui,
        pos2(rect.left() + 40.0, rect.center().y),
        Align2::LEFT_CENTER,
        name,
        widgets::body(ui),
        colors.text,
        rect.width() - 66.0,
    );
    response
}

/// A collapsible section title. Returns whether its items should be shown.
fn section(
    app: &RilesApp,
    ui: &mut egui::Ui,
    actions: &mut Vec<Action>,
    name: &'static str,
) -> bool {
    let colors = theme::colors(ui.visuals());
    ui.add_space(8.0);
    let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    let rect = row.shrink2(vec2(6.0, 1.0));
    highlight(ui, rect, &response);
    widgets::text_at(
        ui,
        pos2(rect.left() + 12.0, rect.center().y),
        Align2::LEFT_CENTER,
        name,
        widgets::small(ui),
        colors.text_secondary,
        rect.width() - 40.0,
    );
    let open = !app.settings.collapsed.iter().any(|c| c == name);
    let chevron = if open {
        &own::CHEVRON_UP
    } else {
        &own::CHEVRON_DOWN
    };
    icon_at(
        ui,
        chevron,
        pos2(rect.right() - 16.0, rect.center().y),
        10.0,
    );
    if response.clicked() {
        actions.push(Action::ToggleSection(name));
    }
    open
}
