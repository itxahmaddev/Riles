//! The file area: one or two panes, each in one of the four layouts.

mod columns;
mod details;
mod grid;
mod list;

use super::widgets::{self, icon_at};
use super::{home, menus};
use crate::app::{Action, Pane, RilesApp, pane};
use crate::dnd::Target;
use crate::location;
use crate::settings::Layout;
use crate::{icon_data, theme};
use eframe::egui::{self, Rect, Response, Sense, Stroke, TextEdit, Ui, vec2};
use riles_core::Entry;
use std::cell::RefCell;
use std::path::PathBuf;

pub fn show(app: &mut RilesApp, ui: &mut Ui, actions: &mut Vec<Action>) {
    let area = ui.available_rect_before_wrap();
    let count = app.tab().panes.len();
    let gap = 4.0;
    let width = (area.width() - gap * (count - 1) as f32) / count as f32;
    for index in 0..count {
        let min = area.min + vec2(index as f32 * (width + gap), 0.0);
        let rect = Rect::from_min_size(min, vec2(width, area.height()));
        // Anything pressed in a pane acts on that pane.
        let pressed = ui.input(|i| {
            i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| rect.contains(p))
        });
        if pressed && count > 1 && app.tab().focused != index && app.dialog.is_none() {
            actions.push(Action::FocusPane(index));
        }
        let builder = egui::UiBuilder::new()
            .max_rect(rect)
            .id_salt((app.tab().id, index));
        ui.scope_builder(builder, |ui| {
            ui.set_clip_rect(rect.intersect(ui.clip_rect()));
            let colors = theme::colors(ui.visuals());
            let border = if count > 1 && app.tab().focused == index {
                colors.accent
            } else {
                colors.stroke
            };
            widgets::card(colors.file_area, border)
                .inner_margin(egui::Margin::same(4))
                .show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    pane(app, index, ui, actions);
                });
        });
    }
}

fn pane(app: &mut RilesApp, index: usize, ui: &mut Ui, actions: &mut Vec<Action>) {
    let active = app.active;
    let tab = &mut app.tabs[active];
    let pane = &mut tab.panes[index];
    if pane.is_home() && pane.search.is_none() {
        home::show(app, ui, actions);
        return;
    }
    if let Some(filter) = &mut pane.filter {
        let edit = TextEdit::singleline(filter)
            .hint_text("Filter items in this folder")
            .desired_width(f32::INFINITY);
        if ui.add(edit).changed() {
            pane.update_visible();
        }
    }
    let scroll_row = pane.scroll_to_row.take();
    let scroll_top = std::mem::take(&mut pane.scroll_to_top);
    let app = &*app;
    let pane = &app.tabs[active].panes[index];
    let view = View {
        app,
        pane,
        scroll_row,
        scroll_top,
        rects: RefCell::default(),
    };
    let area = ui.available_rect_before_wrap();
    if pane.search.is_none() && (!pane.is_virtual() || location::is_ftp(&pane.current)) {
        app.drop_zone(ui, area, Target::Folder(pane.current.clone()));
    }

    // Registered before the items, so they lie on top and this only gets the empty space.
    let background = ui.interact(
        ui.available_rect_before_wrap(),
        ui.scope_id().with("background"),
        Sense::click_and_drag(),
    );
    if background.clicked() || background.secondary_clicked() {
        actions.push(Action::ClearSelection);
    }
    if background.secondary_clicked() {
        actions.push(Action::ForgetShellMenu);
    }
    let focused = app.tabs[active].focused == index;
    if background.drag_started_by(egui::PointerButton::Primary)
        && let Some(origin) = ui.input(|i| i.pointer.press_origin())
    {
        if !focused {
            actions.push(Action::FocusPane(index));
        }
        actions.push(Action::BandStart {
            origin,
            keep: ui.input(|i| i.modifiers.command),
        });
    }
    background.context_menu(|ui| menus::folder_menu(app, pane, ui, actions));
    let center = background.rect.center();

    match pane.layout {
        // Search results are a flat list, which columns cannot show.
        Layout::Columns if pane.search.is_none() => columns::show(&view, ui, actions),
        Layout::Details | Layout::Columns => details::show(&view, ui, actions),
        Layout::List => list::show(&view, ui, actions),
        Layout::Grid => grid::show(&view, ui, actions),
    }
    if focused {
        band(&view, ui, area, actions);
    }

    let searching = pane.search.as_ref().is_some_and(|search| search.running);
    let note = if let Some(error) = &pane.list_error {
        Some(error.as_str())
    } else if !pane.visible.is_empty() || pane.loading || searching {
        None
    } else if pane.search.is_some() {
        Some("Nothing found")
    } else if pane.layout != Layout::Columns {
        Some("This folder is empty")
    } else {
        None
    };
    if pane.loading && pane.visible.is_empty() {
        egui::Spinner::new().paint_at(ui, Rect::from_center_size(center, vec2(32.0, 32.0)));
        if location::is_ftp(&pane.current) {
            let at = Rect::from_center_size(center + vec2(0.0, 40.0), vec2(80.0, 24.0));
            if ui.put(at, egui::Button::new("Cancel")).clicked() {
                actions.push(Action::StopLoading);
            }
        }
    } else if let Some(note) = note {
        ui.painter().text(
            center,
            egui::Align2::CENTER_CENTER,
            note,
            widgets::body(ui),
            theme::colors(ui.visuals()).text_secondary,
        );
    }
}

/// Draws the selection rectangle and selects the items it touches.
fn band(view: &View, ui: &Ui, area: Rect, actions: &mut Vec<Action>) {
    let Some(band) = &view.app.band else {
        return;
    };
    let (at, down) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
    let Some(at) = at.filter(|_| down) else {
        actions.push(Action::BandEnd);
        return;
    };
    let rect = Rect::from_two_pos(band.origin, at).intersect(area);
    let colors = theme::colors(ui.visuals());
    ui.painter()
        .rect_filled(rect, 0.0, colors.accent.gamma_multiply(0.15));
    ui.painter().rect_stroke(
        rect,
        0.0,
        Stroke::new(1.0, colors.accent),
        egui::StrokeKind::Inside,
    );
    let mut selected: Vec<PathBuf> = band.base.clone();
    selected.extend(
        view.rects
            .borrow()
            .iter()
            .filter(|(_, item)| item.intersects(rect))
            .map(|&(row, _)| view.pane.entry(row).path.clone()),
    );
    actions.push(Action::BandSelect(selected));
}

/// What a layout needs to draw one pane.
pub struct View<'a> {
    pub app: &'a RilesApp,
    pub pane: &'a Pane,
    /// A row to bring into view this frame.
    pub scroll_row: Option<usize>,
    pub scroll_top: bool,
    /// Where the rows drawn this frame are, for the selection rectangle.
    rects: RefCell<Vec<(usize, Rect)>>,
}

impl View<'_> {
    /// Text color of an item: hidden and cut items are faded.
    pub fn color(&self, ui: &Ui, entry: &Entry) -> egui::Color32 {
        let colors = theme::colors(ui.visuals());
        if entry.is_hidden || self.app.is_cut(&entry.path) {
            colors.text_secondary
        } else {
            colors.text
        }
    }

    /// The Windows picture for `entry`, or a drawn one until it arrives.
    pub fn picture(&self, ui: &Ui, entry: &Entry, rect: Rect) {
        // Asking for one of a few sizes keeps the cache small while zooming.
        let wanted = rect.width() * ui.ctx().pixels_per_point();
        let pixels = [32, 64, 128, 256]
            .into_iter()
            .find(|&size| size as f32 >= wanted)
            .unwrap_or(256);
        // Windows has no picture for items on a server or in an archive.
        let shell = (!location::is_remote(&entry.path))
            .then(|| self.app.icons.get(entry, pixels))
            .flatten();
        match shell {
            Some(texture) => super::info_pane::picture(ui, &texture, rect),
            None => {
                let icon = if entry.is_dir {
                    &icon_data::FOLDER
                } else {
                    &icon_data::FILE
                };
                icon_at(ui, icon, rect.center(), rect.width() * 0.9);
            }
        }
        // The details layout has a column for tags; the others mark the picture.
        if self.pane.layout != Layout::Details {
            for (place, tag) in self.app.tags_of(&entry.path).iter().enumerate() {
                let at = rect.right_bottom() - vec2(3.0 + place as f32 * 6.0, 3.0);
                ui.painter()
                    .circle_filled(at, 4.0, super::features::tag_color(tag));
            }
        }
        if self.app.is_cut(&entry.path) || entry.is_hidden {
            let fade = theme::colors(ui.visuals()).file_area.gamma_multiply(0.5);
            ui.painter().rect_filled(rect, 0.0, fade);
        }
    }

    /// Clicks, double clicks and menus of the item in `row`.
    pub fn interact(&self, row: usize, response: &Response, actions: &mut Vec<Action>) {
        let entry = self.pane.entry(row);
        let shown = response.interact_rect;
        self.rects.borrow_mut().push((row, shown));
        let folder =
            entry.is_dir && (!pane::is_virtual(&entry.path) || location::is_ftp(&entry.path));
        if folder {
            self.app
                .zone(shown, Target::Folder(entry.path.clone()), None);
        }
        if response.drag_started_by(egui::PointerButton::Primary) {
            actions.push(Action::StartDrag(row));
        }
        if response.clicked() {
            let modifiers = response.ctx.input(|i| i.modifiers);
            actions.push(Action::Click {
                row,
                ctrl: modifiers.command,
                shift: modifiers.shift,
            });
        }
        if response.double_clicked() {
            // The first click may have toggled the row off (Ctrl), so select it again.
            actions.push(Action::ContextSelect(row));
            actions.push(Action::Open);
        }
        if response.secondary_clicked() {
            actions.push(Action::ContextSelect(row));
        }
        if response.middle_clicked() && entry.is_dir {
            actions.push(Action::NewTabAt(entry.path.clone()));
        }
        response.context_menu(|ui| menus::item_menu(self.app, self.pane, entry, ui, actions));
    }
}

/// A thin line between columns.
fn divider(ui: &Ui, x: f32, rect: Rect) {
    let stroke = Stroke::new(1.0, theme::colors(ui.visuals()).stroke);
    ui.painter().vline(x, rect.y_range(), stroke);
}
