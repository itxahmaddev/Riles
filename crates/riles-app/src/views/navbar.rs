//! Back, forward, up, refresh and the address bar with its path, search and command modes.

use super::widgets::{self, highlight, icon_at, icon_button};
use crate::app::{Action, Omnibar, RilesApp, pane};
use crate::commands;
use crate::dnd::Target;
use crate::icons::own;
use crate::location;
use crate::{icon_data, theme};
use eframe::egui::{
    self, Align2, CornerRadius, Key, Rect, Sense, Stroke, StrokeKind, TextEdit, pos2, vec2,
};
use std::path::PathBuf;

pub fn show(app: &mut RilesApp, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    let bar = ui.max_rect();
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(bar.shrink2(vec2(8.0, 8.0))),
        |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let pane = app.pane();
                let buttons = [
                    (
                        &icon_data::NAVBACK,
                        "Back (Alt+Left)",
                        !pane.back.is_empty(),
                        Action::Back,
                    ),
                    (
                        &icon_data::NAVFORWARD,
                        "Forward (Alt+Right)",
                        !pane.forward.is_empty(),
                        Action::Forward,
                    ),
                    (
                        &icon_data::NAVUP,
                        "Up (Alt+Up)",
                        pane.can_go_up(),
                        Action::Up,
                    ),
                    (&icon_data::REFRESH, "Refresh (F5)", true, Action::Refresh),
                ];
                for (icon, hint, enabled, action) in buttons {
                    if icon_button(ui, icon, hint, enabled).clicked() {
                        actions.push(action);
                    }
                }
                ui.add_space(4.0);
                let rest = ui.available_width() - 40.0;
                let (rect, _) = ui.allocate_exact_size(vec2(rest.max(100.0), 32.0), Sense::hover());
                address_bar(app, ui, rect, actions);
                let hint = "Details pane (Ctrl+Alt+I)";
                if icon_button(ui, &icon_data::PANELRIGHT, hint, true).clicked() {
                    actions.push(Action::ToggleInfoPane);
                }
            });
        },
    );
}

fn address_bar(app: &mut RilesApp, ui: &mut egui::Ui, rect: Rect, actions: &mut Vec<Action>) {
    let colors = theme::colors(ui.visuals());
    let editing = !matches!(app.omnibar, Omnibar::Crumbs);
    let stroke = if editing {
        colors.accent
    } else {
        colors.stroke
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(16),
        colors.file_area,
        Stroke::new(1.0, stroke),
        StrokeKind::Inside,
    );

    // The two mode buttons at the right end.
    let search_rect =
        Rect::from_center_size(pos2(rect.right() - 22.0, rect.center().y), vec2(32.0, 26.0));
    let command_rect = search_rect.translate(vec2(-42.0, 0.0));
    ui.painter().vline(
        search_rect.left() - 5.0,
        rect.shrink(8.0).y_range(),
        Stroke::new(1.0, colors.stroke),
    );
    let inner = Rect::from_min_max(
        rect.min + vec2(12.0, 2.0),
        pos2(command_rect.left() - 8.0, rect.bottom() - 2.0),
    );
    // Registered before the crumbs, so they lie on top of it.
    let empty = ui.interact(inner, ui.scope_id().with("address"), Sense::click());

    let searching = !app.pane().search_text.is_empty();
    match &app.omnibar {
        Omnibar::Path { .. } => path_box(app, ui, inner, actions),
        Omnibar::Command { .. } => command_box(app, ui, rect, inner, actions),
        Omnibar::Search { .. } => search_box(app, ui, inner, actions),
        Omnibar::Crumbs if searching => search_box(app, ui, inner, actions),
        Omnibar::Crumbs => {
            if empty.clicked() {
                actions.push(Action::EditPath);
            }
            breadcrumbs(app, ui, inner, actions);
        }
    }

    for (mode_rect, icon, hint, action) in [
        (
            command_rect,
            &icon_data::OMNIBAR_COMMANDS,
            "Command palette (Ctrl+Shift+P)",
            Action::CommandPalette,
        ),
        (
            search_rect,
            &icon_data::OMNIBAR_SEARCH,
            "Search (Ctrl+F)",
            Action::FocusSearch,
        ),
    ] {
        let response = ui.interact(mode_rect, ui.scope_id().with(hint), Sense::click());
        highlight(ui, mode_rect, &response);
        icon_at(ui, icon, mode_rect.center(), 16.0);
        if response.on_hover_text(hint).clicked() {
            actions.push(action);
        }
    }
}

fn breadcrumbs(app: &RilesApp, ui: &mut egui::Ui, rect: Rect, actions: &mut Vec<Action>) {
    let colors = theme::colors(ui.visuals());
    let current = app.pane().current.clone();
    let y = rect.center().y;

    let home = Rect::from_min_size(pos2(rect.left(), y - 13.0), vec2(28.0, 26.0));
    let response = ui.interact(home, ui.scope_id().with("crumb-home"), Sense::click());
    highlight(ui, home, &response);
    icon_at(ui, &own::HOME, home.center(), 16.0);
    if response.on_hover_text("Home").clicked() {
        actions.push(Action::Navigate(pane::home()));
    }
    if pane::is_virtual(&current) && !location::is_remote(&current) {
        widgets::text_at(
            ui,
            pos2(home.right() + 8.0, y),
            Align2::LEFT_CENTER,
            &pane::title(&current),
            widgets::body(ui),
            colors.text,
            rect.width(),
        );
        return;
    }

    let folders: Vec<PathBuf> = location::ancestors(&current);
    let font = widgets::body(ui);
    let labels: Vec<String> = folders.iter().map(|f| pane::title(f)).collect();
    let widths: Vec<f32> = labels
        .iter()
        .map(|label| {
            let galley = ui
                .painter()
                .layout_no_wrap(label.clone(), font.clone(), colors.text);
            galley.size().x.min(220.0) + 16.0
        })
        .collect();
    // Leave out the outer folders if the whole path does not fit.
    let mut first = folders.len().saturating_sub(1);
    let mut used = widths.last().copied().unwrap_or(0.0) + 52.0;
    while first > 0 && used + widths[first - 1] + 20.0 <= rect.width() {
        first -= 1;
        used += widths[first] + 20.0;
    }

    let mut x = home.right() + 2.0;
    for index in first..folders.len() {
        icon_at(ui, &own::CHEVRON_RIGHT, pos2(x + 9.0, y), 10.0);
        x += 20.0;
        let width = widths[index].min(rect.right() - x);
        let crumb = Rect::from_min_size(pos2(x, y - 13.0), vec2(width, 26.0));
        x += width;
        let response = ui.interact(crumb, ui.scope_id().with(("crumb", index)), Sense::click());
        highlight(ui, crumb, &response);
        widgets::text_at(
            ui,
            pos2(crumb.left() + 8.0, y),
            Align2::LEFT_CENTER,
            &labels[index],
            font.clone(),
            colors.text,
            width - 12.0,
        );
        if !pane::is_virtual(&folders[index]) || location::is_ftp(&folders[index]) {
            app.drop_zone(ui, crumb, Target::Folder(folders[index].clone()));
        }
        if response.clicked() {
            actions.push(Action::Navigate(folders[index].clone()));
        }
    }
}

fn text_box<'a>(text: &'a mut String, hint: &'a str) -> TextEdit<'a> {
    TextEdit::singleline(text)
        .hint_text(hint)
        .frame(egui::Frame::NONE)
        .align(egui::Align2::LEFT_CENTER)
        .desired_width(f32::INFINITY)
}

fn path_box(app: &mut RilesApp, ui: &mut egui::Ui, rect: Rect, actions: &mut Vec<Action>) {
    let fresh = matches!(app.omnibar, Omnibar::Path { fresh: true });
    app.omnibar = Omnibar::Path { fresh: false };
    let pane = app.pane_mut();
    let mut output = ui
        .scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
            text_box(&mut pane.path_text, "Enter a path")
                .min_size(rect.size())
                .show(ui)
        })
        .inner;
    if fresh {
        output.response.request_focus();
        let end = egui::text::CCursor::new(pane.path_text.chars().count());
        let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), end);
        output.state.cursor.set_char_range(Some(all));
        output.state.store(ui.ctx(), output.response.id);
    } else if output.response.lost_focus() {
        if ui.input(|i| i.key_pressed(Key::Enter)) {
            actions.push(Action::GoToTypedPath);
        } else {
            actions.push(Action::CloseOmnibar);
        }
    }
}

fn search_box(app: &mut RilesApp, ui: &mut egui::Ui, rect: Rect, actions: &mut Vec<Action>) {
    let focus = matches!(app.omnibar, Omnibar::Search { fresh: true });
    if focus {
        app.omnibar = Omnibar::Search { fresh: false };
    }
    let asked = matches!(app.omnibar, Omnibar::Search { .. });
    let pane = app.pane_mut();
    let hint = format!("Search {}", pane::title(&pane.current));
    let clear = Rect::from_min_size(pos2(rect.right() - 24.0, rect.top()), vec2(24.0, 28.0));
    let field = Rect::from_min_max(rect.min, pos2(clear.left(), rect.bottom()));
    let response = ui
        .scope_builder(egui::UiBuilder::new().max_rect(field), |ui| {
            ui.add(text_box(&mut pane.search_text, &hint).min_size(field.size()))
        })
        .inner;
    let empty = pane.search_text.is_empty();
    if focus {
        response.request_focus();
    }
    if response.changed() {
        actions.push(Action::SearchEdited);
    }
    if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
        actions.push(Action::SearchNow);
    } else if response.lost_focus()
        && (ui.input(|i| i.key_pressed(Key::Escape)) || (empty && asked))
    {
        actions.push(Action::ClearSearch);
    }
    let response = ui.interact(clear, ui.scope_id().with("clear"), Sense::click());
    highlight(ui, clear, &response);
    icon_at(ui, &own::CLOSE, clear.center(), 10.0);
    if response.on_hover_text("Clear search").clicked() {
        actions.push(Action::ClearSearch);
    }
}

fn command_box(
    app: &mut RilesApp,
    ui: &mut egui::Ui,
    bar: Rect,
    rect: Rect,
    actions: &mut Vec<Action>,
) {
    let Omnibar::Command { text, fresh } = &mut app.omnibar else {
        return;
    };
    let response = ui
        .scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
            ui.add(text_box(text, "Type a command").min_size(rect.size()))
        })
        .inner;
    if std::mem::take(fresh) {
        response.request_focus();
    }
    let matches = commands::matching(text);
    let id = ui.scope_id().with("chosen");
    let mut chosen: usize = ui.data(|d| d.get_temp(id)).unwrap_or(0);
    if response.changed() {
        chosen = 0;
    }
    let (up, down, enter, escape) = ui.input(|i| {
        (
            i.key_pressed(Key::ArrowUp),
            i.key_pressed(Key::ArrowDown),
            i.key_pressed(Key::Enter),
            i.key_pressed(Key::Escape),
        )
    });
    let last = matches.len().saturating_sub(1);
    if down {
        chosen = (chosen + 1).min(last);
    }
    if up {
        chosen = chosen.saturating_sub(1);
    }
    chosen = chosen.min(last);
    ui.data_mut(|d| d.insert_temp(id, chosen));

    let mut run = enter.then(|| matches.get(chosen)).flatten();
    let area = egui::Area::new(egui::Id::unique("palette"))
        .order(egui::Order::Foreground)
        .fixed_pos(bar.left_bottom() + vec2(8.0, 4.0))
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width(bar.width() - 32.0);
                egui::ScrollArea::vertical()
                    .max_height(360.0)
                    .show(ui, |ui| {
                        for (index, command) in matches.iter().enumerate() {
                            let button = egui::Button::selectable(index == chosen, command.name)
                                .shortcut_text(command.shortcut)
                                .min_size(vec2(ui.available_width(), 30.0));
                            let response = ui.add(button);
                            if (up || down) && index == chosen {
                                response.scroll_to_me(None);
                            }
                            if response.clicked() {
                                run = Some(command);
                            }
                        }
                    });
            });
        });
    let clicked_away = ui.input(|i| {
        i.pointer.any_pressed()
            && i.pointer
                .interact_pos()
                .is_some_and(|p| !bar.contains(p) && !area.response.rect.contains(p))
    });
    if let Some(command) = run {
        actions.push(Action::CloseOmnibar);
        actions.push((command.action)());
    } else if escape || clicked_away {
        actions.push(Action::CloseOmnibar);
    }
}
