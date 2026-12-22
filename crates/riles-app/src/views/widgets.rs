//! Small pieces shared by the views.

use crate::icons::{self, Icon};
use crate::theme;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Response, Sense, Stroke, StrokeKind,
    Ui, Vec2, pos2, vec2,
};

/// A rounded panel with a thin border.
pub fn card(fill: Color32, stroke: Color32) -> egui::Frame {
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, stroke))
        .corner_radius(CornerRadius::same(8))
}

/// An icon centered at `center`.
pub fn icon_at(ui: &Ui, icon: &Icon, center: Pos2, size: f32) {
    let rect = Rect::from_center_size(center, Vec2::splat(size));
    icons::paint(ui, icon, rect, 1.0);
}

/// Takes space for an icon in the current layout.
pub fn icon(ui: &mut Ui, icon: &Icon, size: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    icons::paint(ui, icon, rect, 1.0);
    response
}

/// Fills `rect` according to whether the pointer is on it.
pub fn highlight(ui: &Ui, rect: Rect, response: &Response) {
    let colors = theme::colors(ui.visuals());
    if response.hovered() && ui.is_enabled() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), colors.hover);
    }
}

/// A square button showing only an icon.
pub fn icon_button(ui: &mut Ui, icon: &Icon, hint: &str, enabled: bool) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(34.0, 32.0), sense);
    if enabled {
        highlight(ui, rect, &response);
    }
    let strength = if enabled { 1.0 } else { 0.35 };
    let inner = Rect::from_center_size(rect.center(), Vec2::splat(16.0));
    icons::paint(ui, icon, inner, strength);
    response.on_hover_text(hint)
}

/// A button with an icon, maybe a label, and a chevron that opens a menu.
pub fn menu_button(ui: &mut Ui, icon: &Icon, label: &str, hint: &str) -> Response {
    let colors = theme::colors(ui.visuals());
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        egui::TextStyle::Button.resolve(ui.style()),
        colors.text,
    );
    let text_width = if label.is_empty() {
        0.0
    } else {
        galley.size().x + 8.0
    };
    let (rect, response) = ui.allocate_exact_size(vec2(44.0 + text_width, 32.0), Sense::click());
    highlight(ui, rect, &response);
    icon_at(ui, icon, pos2(rect.left() + 16.0, rect.center().y), 16.0);
    if !label.is_empty() {
        let at = pos2(rect.left() + 32.0, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(at, galley, colors.text);
    }
    let chevron = pos2(rect.right() - 10.0, rect.center().y);
    icon_at(ui, &icons::own::CHEVRON_DOWN, chevron, 9.0);
    response.on_hover_text(hint)
}

/// Text cut off with "…" at `width`, anchored at `at`.
pub fn text_at(
    ui: &Ui,
    at: Pos2,
    anchor: Align2,
    text: &str,
    font: FontId,
    color: Color32,
    width: f32,
) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
    let galley = ui.painter().layout_job(job);
    let rect = anchor.anchor_size(at, galley.size());
    ui.painter().galley(rect.min, galley, color);
}

pub fn body(ui: &Ui) -> FontId {
    egui::TextStyle::Body.resolve(ui.style())
}

pub fn small(ui: &Ui) -> FontId {
    egui::TextStyle::Small.resolve(ui.style())
}

/// The frame around a selected item: an accent border over a light fill, as Files draws it.
pub fn selection_frame(ui: &Ui, rect: Rect, selected: bool, response: &Response) {
    let colors = theme::colors(ui.visuals());
    if selected {
        ui.painter().rect(
            rect,
            CornerRadius::same(4),
            colors.selected,
            Stroke::new(1.5, colors.accent),
            StrokeKind::Inside,
        );
    } else {
        highlight(ui, rect, response);
    }
}

/// A menu entry that closes the menu when chosen.
pub fn menu_item(ui: &mut Ui, text: &str, shortcut: &str, enabled: bool) -> bool {
    let button = egui::Button::new(text)
        .shortcut_text(shortcut)
        .frame_when_inactive(false)
        .min_size(vec2(200.0, 28.0));
    let clicked = ui.add_enabled(enabled, button).clicked();
    if clicked {
        ui.close();
    }
    clicked
}

/// A menu entry with a check mark.
pub fn menu_check(ui: &mut Ui, checked: bool, text: &str, shortcut: &str) -> bool {
    let mark = if checked { "• " } else { "   " };
    menu_item(ui, &format!("{mark}{text}"), shortcut, true)
}
