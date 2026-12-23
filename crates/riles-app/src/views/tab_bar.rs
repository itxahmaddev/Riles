//! The title bar: tabs, the new tab button and the window buttons.

use super::widgets::{self, highlight, icon_at, menu_item};
use crate::app::{Action, RilesApp, pane};
use crate::dnd::Target;
use crate::icons::{self, Icon, own};
use crate::theme;
use eframe::egui::{
    self, Align2, CornerRadius, PointerButton, Rect, Sense, ViewportCommand, pos2, vec2,
};

const TAB_WIDTH: f32 = 240.0;
const WINDOW_BUTTON: f32 = 46.0;

pub fn show(app: &RilesApp, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    let colors = theme::colors(ui.visuals());
    let bar = ui.max_rect();
    let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));

    // Registered first, so tabs and buttons lie on top of it.
    let drag = ui.interact(bar, ui.scope_id().with("drag"), Sense::click_and_drag());
    if drag.drag_started_by(PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
    if drag.double_clicked() {
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    }

    let room = bar.width() - 3.0 * WINDOW_BUTTON - 90.0;
    let width = (room / app.tabs.len() as f32).clamp(48.0, TAB_WIDTH);
    let mut x = bar.left() + 8.0;
    for (index, tab) in app.tabs.iter().enumerate() {
        let rect = Rect::from_min_size(pos2(x, bar.top() + 6.0), vec2(width, bar.height() - 6.0));
        x += width;
        let id = ui.scope_id().with(("tab", tab.id));
        let response = ui.interact(rect, id, Sense::click());
        let active = index == app.active;
        let top = CornerRadius {
            nw: 8,
            ne: 8,
            sw: 0,
            se: 0,
        };
        if active {
            ui.painter().rect_filled(rect, top, colors.chrome);
        } else {
            if response.hovered() {
                ui.painter().rect_filled(rect, top, colors.hover);
            }
            let line = rect.right() - 0.5;
            ui.painter().vline(
                line,
                rect.shrink(9.0).y_range(),
                egui::Stroke::new(1.0, colors.stroke),
            );
        }
        let folder = &tab.panes[tab.focused].current;
        // Virtual folders refuse the drop, but the tab is still switched to.
        app.zone(rect, Target::Folder(folder.clone()), Some(index));
        let icon: &Icon = if pane::is_home(folder) {
            &own::HOME
        } else {
            &crate::icon_data::FOLDER
        };
        icon_at(ui, icon, pos2(rect.left() + 19.0, rect.center().y), 16.0);
        let color = if active {
            colors.text
        } else {
            colors.text_secondary
        };
        widgets::text_at(
            ui,
            pos2(rect.left() + 34.0, rect.center().y),
            Align2::LEFT_CENTER,
            &tab.title(),
            widgets::small(ui),
            color,
            width - 66.0,
        );

        let close =
            Rect::from_center_size(pos2(rect.right() - 18.0, rect.center().y), vec2(24.0, 22.0));
        let close_response = ui.interact(close, id.with("close"), Sense::click());
        if active || width > 90.0 {
            highlight(ui, close, &close_response);
            icon_at(ui, &own::CLOSE, close.center(), 12.0);
        }

        if close_response.clicked() || response.clicked_by(PointerButton::Middle) {
            actions.push(Action::CloseTab(index));
        } else if response.clicked() {
            actions.push(Action::SelectTab(index));
        }
        let count = app.tabs.len();
        response
            .on_hover_text(pane::display_path(folder))
            .context_menu(|ui| {
                if menu_item(ui, "New tab", "Ctrl+T", true) {
                    actions.push(Action::NewTab);
                }
                if menu_item(ui, "Duplicate tab", "Ctrl+Shift+K", true) {
                    actions.push(Action::SelectTab(index));
                    actions.push(Action::DuplicateTab);
                }
                if menu_item(ui, "Close tab", "Ctrl+W", true) {
                    actions.push(Action::CloseTab(index));
                }
                if menu_item(ui, "Close other tabs", "", count > 1) {
                    actions.push(Action::CloseOtherTabs(index));
                }
                if menu_item(ui, "Reopen closed tab", "Ctrl+Shift+T", true) {
                    actions.push(Action::ReopenTab);
                }
            });
    }

    let add = Rect::from_min_size(pos2(x + 6.0, bar.top() + 8.0), vec2(32.0, 28.0));
    let response = ui.interact(add, ui.scope_id().with("add"), Sense::click());
    highlight(ui, add, &response);
    icon_at(ui, &own::PLUS, add.center(), 16.0);
    if response.on_hover_text("New tab (Ctrl+T)").clicked() {
        actions.push(Action::NewTab);
    }

    let middle = if maximized {
        &own::RESTORE
    } else {
        &own::MAXIMIZE
    };
    let buttons: [(&Icon, ViewportCommand); 3] = [
        (&own::CLOSE, ViewportCommand::Close),
        (middle, ViewportCommand::Maximized(!maximized)),
        (&own::MINIMIZE, ViewportCommand::Minimized(true)),
    ];
    for (position, (icon, command)) in buttons.into_iter().enumerate() {
        let right = bar.right() - position as f32 * WINDOW_BUTTON;
        let rect = Rect::from_min_max(
            pos2(right - WINDOW_BUTTON, bar.top()),
            pos2(right, bar.top() + 32.0),
        );
        let response = ui.interact(
            rect,
            ui.scope_id().with(("window", position)),
            Sense::click(),
        );
        let closing = position == 0 && response.hovered();
        if response.hovered() {
            let fill = if closing {
                egui::Color32::from_rgb(196, 43, 28)
            } else {
                colors.hover
            };
            ui.painter().rect_filled(rect, 0.0, fill);
        }
        let inner = Rect::from_center_size(rect.center(), vec2(12.0, 12.0));
        if closing {
            let stroke = egui::Stroke::new(1.0, egui::Color32::WHITE);
            let cross = inner.shrink(1.5);
            ui.painter().line_segment([cross.min, cross.max], stroke);
            ui.painter()
                .line_segment([cross.left_bottom(), cross.right_top()], stroke);
        } else {
            icons::paint(ui, icon, inner, 1.0);
        }
        if response.clicked() {
            ui.ctx().send_viewport_cmd(command);
        }
    }
}
