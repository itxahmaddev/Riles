//! Small icons filling columns from top to bottom, scrolled sideways.

use super::View;
use crate::app::Action;
use crate::views::widgets;
use eframe::egui::{self, Align2, Rect, Sense, pos2, vec2};

pub fn show(view: &View, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    let pane = view.pane;
    let height = [24.0, 28.0, 32.0, 40.0, 48.0][usize::from(view.app.settings.icon_size)];
    let width = 260.0;

    // Lets an ordinary mouse wheel move sideways.
    ui.style_mut().always_scroll_the_only_direction = true;
    let mut area = egui::ScrollArea::horizontal().auto_shrink(false);
    if view.scroll_top {
        area = area.horizontal_scroll_offset(0.0);
    }
    area.show_viewport(ui, |ui, viewport| {
        let room = ui.available_height() - 12.0;
        let down = ((room / height) as usize).max(1);
        pane.stride.set(down);
        let columns = pane.visible.len().div_ceil(down);
        let size = vec2(columns as f32 * width, down as f32 * height);
        let (space, _) = ui.allocate_exact_size(size, Sense::hover());
        let place = |row: usize| {
            let at = vec2((row / down) as f32 * width, (row % down) as f32 * height);
            Rect::from_min_size(space.min + at, vec2(width - 8.0, height))
        };
        if let Some(row) = view.scroll_row {
            ui.scroll_to_rect(place(row), None);
        }
        let first = (viewport.left() / width).max(0.0) as usize * down;
        let end = ((viewport.right() / width).ceil() as usize).saturating_mul(down);
        for row in first..end.min(pane.visible.len()) {
            let entry = pane.entry(row);
            let rect = place(row);
            let response = ui.interact(
                rect,
                ui.scope_id().with(&entry.path),
                Sense::click_and_drag(),
            );
            widgets::selection_frame(ui, rect, pane.selection.contains(&entry.path), &response);
            let icon = (height - 8.0).min(32.0);
            let picture = Rect::from_center_size(
                pos2(rect.left() + 8.0 + icon / 2.0, rect.center().y),
                vec2(icon, icon),
            );
            view.picture(ui, entry, picture);
            widgets::text_at(
                ui,
                pos2(picture.right() + 8.0, rect.center().y),
                Align2::LEFT_CENTER,
                view.app.display_name(entry),
                widgets::body(ui),
                view.color(ui, entry),
                rect.right() - picture.right() - 14.0,
            );
            view.interact(row, &response, actions);
        }
    });
}
