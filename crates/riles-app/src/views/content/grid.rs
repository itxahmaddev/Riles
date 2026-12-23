//! Large icons in a grid.

use super::View;
use crate::app::Action;
use crate::views::widgets;
use eframe::egui::{self, Align2, Rect, Sense, pos2, vec2};

pub fn show(view: &View, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    let pane = view.pane;
    let icon = [48.0, 56.0, 72.0, 96.0, 128.0][usize::from(view.app.settings.icon_size)];
    let tile = vec2(icon + 46.0, icon + 52.0);
    let gap = 6.0;

    let mut area = egui::ScrollArea::vertical().auto_shrink(false);
    if view.scroll_top {
        area = area.vertical_scroll_offset(0.0);
    }
    area.show_viewport(ui, |ui, viewport| {
        let width = ui.available_width();
        let across = (((width - gap) / (tile.x + gap)) as usize).max(1);
        pane.stride.set(across);
        let line = tile.y + gap;
        let lines = pane.visible.len().div_ceil(across);
        let (space, _) = ui.allocate_exact_size(vec2(width, lines as f32 * line), Sense::hover());
        let place = |row: usize| {
            let at = vec2(
                gap + (row % across) as f32 * (tile.x + gap),
                gap / 2.0 + (row / across) as f32 * line,
            );
            Rect::from_min_size(space.min + at, tile)
        };
        if let Some(row) = view.scroll_row {
            ui.scroll_to_rect(place(row), None);
        }
        let first = (viewport.top() / line).max(0.0) as usize * across;
        let end = ((viewport.bottom() / line).ceil() as usize).saturating_mul(across);
        for row in first..end.min(pane.visible.len()) {
            let entry = pane.entry(row);
            let rect = place(row);
            let response = ui.interact(
                rect,
                ui.scope_id().with(&entry.path),
                Sense::click_and_drag(),
            );
            widgets::selection_frame(ui, rect, pane.selection.contains(&entry.path), &response);
            let picture = Rect::from_center_size(
                pos2(rect.center().x, rect.top() + 10.0 + icon / 2.0),
                vec2(icon, icon),
            );
            view.picture(ui, entry, picture);
            widgets::text_at(
                ui,
                pos2(rect.center().x, rect.bottom() - 18.0),
                Align2::CENTER_CENTER,
                view.app.display_name(entry),
                widgets::small(ui),
                view.color(ui, entry),
                tile.x - 10.0,
            );
            view.interact(row, &response, actions);
            response.on_hover_text(&entry.name);
        }
    });
}
