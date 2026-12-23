//! One column per folder level, as in Files' columns layout.

use super::{View, divider};
use crate::app::{Action, pane};
use crate::icons::own;
use crate::views::widgets::{self, icon_at};
use eframe::egui::{self, Align, Align2, Rect, Sense, pos2, vec2};
use riles_core::Entry;

const WIDTH: f32 = 240.0;
const ROW: f32 = 30.0;

pub fn show(view: &View, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    let ancestors = view.pane.column_ancestors();
    let height = ui.available_height();
    egui::ScrollArea::horizontal()
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for (depth, folder) in ancestors.iter().enumerate() {
                    let child = ancestors.get(depth + 1).unwrap_or(&view.pane.current);
                    column(ui, ("column", depth), height, |ui| {
                        parent_column(view, ui, folder, child, actions);
                    });
                }
                let last = column(ui, "current", height, |ui| {
                    current_column(view, ui, actions);
                });
                // A folder just opened adds a column; keep it in view.
                if view.scroll_top {
                    ui.scroll_to_rect(last, Some(Align::Max));
                }
            });
        });
}

fn column(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    height: f32,
    content: impl FnOnce(&mut egui::Ui),
) -> Rect {
    let (rect, _) = ui.allocate_exact_size(vec2(WIDTH, height), Sense::hover());
    let builder = egui::UiBuilder::new().max_rect(rect).id_salt(salt);
    ui.scope_builder(builder, |ui| {
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        content(ui);
    });
    divider(ui, rect.right() + 4.0, rect);
    rect
}

/// Draws the visible part of `count` rows.
fn rows(
    ui: &mut egui::Ui,
    count: usize,
    scroll_row: Option<usize>,
    mut row: impl FnMut(&mut egui::Ui, usize, Rect),
) {
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show_viewport(ui, |ui, viewport| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let size = vec2(ui.available_width(), count as f32 * ROW);
            let (space, _) = ui.allocate_exact_size(size, Sense::hover());
            let place = |index: usize| {
                Rect::from_min_size(
                    space.min + vec2(0.0, index as f32 * ROW),
                    vec2(space.width(), ROW),
                )
            };
            if let Some(index) = scroll_row {
                ui.scroll_to_rect(place(index), None);
            }
            let first = (viewport.top() / ROW).max(0.0) as usize;
            let end = (viewport.bottom() / ROW).ceil() as usize;
            for index in first..end.min(count) {
                row(ui, index, place(index));
            }
        });
}

fn label(view: &View, ui: &egui::Ui, entry: &Entry, rect: Rect) {
    let picture =
        Rect::from_center_size(pos2(rect.left() + 16.0, rect.center().y), vec2(18.0, 18.0));
    view.picture(ui, entry, picture);
    widgets::text_at(
        ui,
        pos2(rect.left() + 34.0, rect.center().y),
        Align2::LEFT_CENTER,
        view.app.display_name(entry),
        widgets::body(ui),
        view.color(ui, entry),
        rect.width() - 56.0,
    );
    if entry.is_dir {
        let chevron = pos2(rect.right() - 12.0, rect.center().y);
        icon_at(ui, &own::CHEVRON_RIGHT, chevron, 10.0);
    }
}

fn parent_column(
    view: &View,
    ui: &mut egui::Ui,
    folder: &std::path::Path,
    child: &std::path::Path,
    actions: &mut Vec<Action>,
) {
    let Some(entries) = view.pane.columns.get(folder) else {
        ui.spinner();
        return;
    };
    let shown: Vec<&Entry> = entries
        .iter()
        .filter(|e| view.pane.show_hidden || !e.is_hidden)
        .collect();
    rows(ui, shown.len(), None, |ui, index, rect| {
        let entry = shown[index];
        let response = ui.interact(rect, ui.scope_id().with(&entry.path), Sense::click());
        widgets::selection_frame(ui, rect.shrink(1.0), entry.path == child, &response);
        label(view, ui, entry, rect);
        if response.clicked() {
            actions.push(if entry.is_dir {
                Action::Navigate(entry.path.clone())
            } else {
                Action::Reveal(entry.path.clone())
            });
        }
        response.on_hover_text(pane::title(&entry.path));
    });
}

fn current_column(view: &View, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    let pane = view.pane;
    pane.stride.set(1);
    if pane.visible.is_empty() && !pane.loading {
        ui.weak("This folder is empty");
    }
    rows(ui, pane.visible.len(), view.scroll_row, |ui, row, rect| {
        let entry = pane.entry(row);
        let response = ui.interact(
            rect,
            ui.scope_id().with(&entry.path),
            Sense::click_and_drag(),
        );
        let selected = pane.selection.contains(&entry.path);
        widgets::selection_frame(ui, rect.shrink(1.0), selected, &response);
        label(view, ui, entry, rect);
        view.interact(row, &response, actions);
        // A plain click on a folder opens its column.
        let plain = ui.input(|i| !i.modifiers.command && !i.modifiers.shift);
        if response.clicked() && plain && entry.is_dir {
            actions.push(Action::Open);
        }
    });
}
