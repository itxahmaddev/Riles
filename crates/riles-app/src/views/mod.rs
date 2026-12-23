//! Draws the window. Views read the state and collect `Action`s.

mod content;
mod dialogs;
mod feature_dialogs;
mod features;
mod home;
mod info_pane;
mod menus;
mod navbar;
mod sidebar;
mod status;
mod tab_bar;
mod tags;
mod toolbar;
mod widgets;

use crate::app::{Action, RilesApp};
use crate::theme;
use eframe::egui::{self, CursorIcon, ResizeDirection, ViewportCommand};

pub fn show(app: &mut RilesApp, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    let colors = theme::colors(ui.visuals());
    let bar = |fill| egui::Frame::new().fill(fill);

    egui::Panel::top("tabs")
        .exact_size(theme::TAB_BAR_HEIGHT)
        .frame(bar(colors.mica))
        .show_separator_line(false)
        .show(ui, |ui| tab_bar::show(app, ui, actions));
    egui::Panel::top("navigation")
        .exact_size(theme::NAV_BAR_HEIGHT)
        .frame(bar(colors.chrome))
        .show_separator_line(false)
        .show(ui, |ui| navbar::show(app, ui, actions));
    if app.settings.show_sidebar {
        let panel = egui::Panel::left("sidebar")
            .default_size(app.settings.sidebar_width)
            .size_range(180.0..=500.0)
            .frame(bar(colors.chrome))
            .show_separator_line(false)
            .show(ui, |ui| sidebar::show(app, ui, actions));
        app.settings.sidebar_width = panel.response.rect.width().round();
    }
    if app.settings.show_status_bar {
        egui::Panel::bottom("status")
            .exact_size(theme::STATUS_BAR_HEIGHT)
            .frame(bar(colors.chrome))
            .show_separator_line(false)
            .show(ui, |ui| status::show(app, ui, actions));
    }
    let margin = egui::Margin {
        left: 2,
        right: 8,
        top: 0,
        bottom: if app.settings.show_status_bar { 0 } else { 8 },
    };
    egui::CentralPanel::default()
        .frame(bar(colors.chrome).inner_margin(margin))
        .show(ui, |ui| {
            if app.settings.show_toolbar {
                toolbar::show(app, ui, actions);
                ui.add_space(2.0);
            }
            if app.settings.show_info_pane {
                egui::Panel::right("info")
                    .default_size(280.0)
                    .size_range(200.0..=500.0)
                    .frame(widgets::card(colors.card, colors.stroke))
                    .show_separator_line(false)
                    .show(ui, |ui| info_pane::show(app, ui, actions));
            }
            content::show(app, ui, actions);
        });
    features::status_center(app, ui.ctx(), actions);
    dialogs::show(app, ui.ctx(), actions);
}

/// The window has no system frame, so its edges are resized from here.
pub fn resize_borders(ctx: &egui::Context) {
    const EDGE: f32 = 5.0;
    let (fixed, pointer, screen, pressed) = ctx.input(|i| {
        let view = i.viewport();
        (
            view.maximized.unwrap_or(false) || view.fullscreen.unwrap_or(false),
            i.pointer.hover_pos(),
            i.content_rect(),
            i.pointer.primary_pressed(),
        )
    });
    let Some(pointer) = pointer.filter(|_| !fixed) else {
        return;
    };
    let west = pointer.x < screen.left() + EDGE;
    let east = pointer.x > screen.right() - EDGE;
    let north = pointer.y < screen.top() + EDGE;
    let south = pointer.y > screen.bottom() - EDGE;
    let (direction, cursor) = match (north, south, west, east) {
        (true, _, true, _) => (ResizeDirection::NorthWest, CursorIcon::ResizeNorthWest),
        (true, _, _, true) => (ResizeDirection::NorthEast, CursorIcon::ResizeNorthEast),
        (_, true, true, _) => (ResizeDirection::SouthWest, CursorIcon::ResizeSouthWest),
        (_, true, _, true) => (ResizeDirection::SouthEast, CursorIcon::ResizeSouthEast),
        (true, ..) => (ResizeDirection::North, CursorIcon::ResizeNorth),
        (_, true, ..) => (ResizeDirection::South, CursorIcon::ResizeSouth),
        (_, _, true, _) => (ResizeDirection::West, CursorIcon::ResizeWest),
        (.., true) => (ResizeDirection::East, CursorIcon::ResizeEast),
        _ => return,
    };
    ctx.set_cursor_icon(cursor);
    if pressed {
        ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
    }
}
