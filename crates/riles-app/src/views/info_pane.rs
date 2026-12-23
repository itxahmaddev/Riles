//! The details and preview pane.

use super::features;
use super::widgets::{self, icon_at};
use crate::app::{Action, RilesApp, pane};
use crate::location;
use crate::{format, icon_data, theme};
use eframe::egui::{self, Label, RichText, Sense, TextureHandle, vec2};
use riles_core::Entry;

pub fn show(app: &RilesApp, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    let pane = app.pane();
    ui.set_min_size(ui.available_size());
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.add_space(12.0);
            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(12, 0))
                .show(ui, |ui| {
                    let mut selected = pane.selected();
                    match (selected.next(), selected.next()) {
                        (Some(entry), None) => item(app, ui, entry, actions),
                        (Some(_), Some(_)) => {
                            let count = pane.selection.len();
                            ui.heading(format!("{count} items selected"));
                        }
                        _ => {
                            ui.heading(pane::title(&pane.current));
                            if !pane.is_home() {
                                ui.weak(format!("{} items", pane.visible.len()));
                            }
                        }
                    }
                });
        });
}

fn item(app: &RilesApp, ui: &mut egui::Ui, entry: &Entry, actions: &mut Vec<Action>) {
    let colors = theme::colors(ui.visuals());
    let width = ui.available_width();
    let text = app
        .preview
        .as_ref()
        .filter(|(path, _)| *path == entry.path)
        .and_then(|(_, text)| text.as_deref());
    match text {
        Some(text) => {
            widgets::card(colors.file_area, colors.stroke)
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    egui::ScrollArea::vertical()
                        .id_salt("preview")
                        .max_height(260.0)
                        .show(ui, |ui| {
                            ui.add(Label::new(RichText::new(text).monospace().size(11.0)).wrap());
                        });
                });
        }
        None => {
            let (rect, _) = ui.allocate_exact_size(vec2(width, 220.0), Sense::hover());
            // Windows thumbnails cover images, videos and documents alike.
            let shell = (!location::is_remote(&entry.path))
                .then(|| app.icons.for_path(&entry.path, 512))
                .flatten();
            match shell {
                Some(texture) => picture(ui, &texture, rect),
                None => {
                    let icon = if entry.is_dir {
                        &icon_data::FOLDER
                    } else {
                        &icon_data::FILE
                    };
                    icon_at(ui, icon, rect.center(), 96.0);
                }
            }
        }
    }
    ui.add_space(12.0);
    ui.add(Label::new(RichText::new(&entry.name).heading()).wrap());
    ui.add_space(8.0);
    details(ui, entry);
    if app.tags.is_empty() || location::is_remote(&entry.path) {
        return;
    }
    ui.label(RichText::new("Tags").small().weak());
    let tags = app.tags_of(&entry.path);
    for tag in &app.tags {
        let mut on = tags.iter().any(|t| t.id == tag.id);
        ui.horizontal(|ui| {
            features::dot(ui, tag);
            if ui.checkbox(&mut on, &tag.name).changed() {
                actions.push(Action::SetTag {
                    id: tag.id.clone(),
                    on,
                });
            }
        });
    }
}

/// Draws `texture` centered in `rect` without enlarging or distorting it.
pub fn picture(ui: &egui::Ui, texture: &TextureHandle, rect: egui::Rect) {
    let size = texture.resolution_vec2();
    let scale = (rect.width() / size.x).min(rect.height() / size.y).min(1.0);
    let target = egui::Rect::from_center_size(rect.center(), size * scale);
    let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
    ui.painter()
        .image(texture.id(), target, uv, egui::Color32::WHITE);
}

/// The name and value rows, also used by the properties dialog.
pub fn details(ui: &mut egui::Ui, entry: &Entry) {
    let size =
        (!entry.is_dir).then(|| format!("{} ({} bytes)", format::size(entry.size), entry.size));
    let location = location::parent(&entry.path).map(|p| location::display(&p));
    let created = (!location::is_remote(&entry.path))
        .then(|| std::fs::metadata(&entry.path).ok()?.created().ok())
        .flatten();
    for (name, value) in [
        ("Item type", Some(format::kind(entry))),
        ("Size", size),
        ("Date modified", Some(format::date(entry.modified))),
        ("Date created", created.map(|c| format::date(Some(c)))),
        ("Location", location),
    ] {
        let Some(value) = value.filter(|v| !v.is_empty()) else {
            continue;
        };
        ui.label(RichText::new(name).small().weak());
        ui.add(Label::new(value).wrap());
        ui.add_space(6.0);
    }
}
