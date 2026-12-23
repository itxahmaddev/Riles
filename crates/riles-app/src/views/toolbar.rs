//! The command toolbar above the files.

use super::menus;
use super::widgets::{self, icon_button, menu_button, menu_check, menu_item};
use crate::app::{Action, RilesApp};
use crate::location;
use crate::settings::Layout;
use crate::{icon_data, theme};
use eframe::egui::{self, Align, Popup, vec2};

pub fn show(app: &RilesApp, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    let colors = theme::colors(ui.visuals());
    let frame =
        widgets::card(colors.card, colors.stroke).inner_margin(egui::Margin::symmetric(6, 6));
    frame.show(ui, |ui| {
        let size = vec2(ui.available_width(), theme::TOOLBAR_HEIGHT - 14.0);
        let layout = egui::Layout::left_to_right(Align::Center);
        ui.allocate_ui_with_layout(size, layout, |ui| {
            ui.set_min_size(size);
            ui.spacing_mut().item_spacing.x = 4.0;
            commands(app, ui, actions);
        });
    });
}

fn commands(app: &RilesApp, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    let pane = app.pane();
    let folder = !pane.is_virtual();
    let selected = pane.selection.len();
    let server = location::is_ftp(&pane.current);
    // Cutting, renaming and deleting do not work inside an archive.
    let changeable = location::in_archive(&pane.current).is_none();

    ui.add_enabled_ui(folder || server, |ui| {
        let new = menu_button(ui, &icon_data::NEW_ITEM, "New", "New item");
        Popup::menu(&new).show(|ui| menus::new_menu(ui, server, actions));
    });
    ui.separator();
    for (icon, hint, enabled, action) in [
        (
            &icon_data::CUT,
            "Cut (Ctrl+X)",
            selected > 0 && changeable && !server,
            Action::Cut,
        ),
        (
            &icon_data::COPY,
            "Copy (Ctrl+C)",
            selected > 0,
            Action::Copy,
        ),
        (
            &icon_data::PASTE,
            "Paste (Ctrl+V)",
            (folder || server) && app.can_paste(),
            Action::Paste,
        ),
        (
            &icon_data::RENAME,
            "Rename (F2)",
            selected == 1 && changeable,
            Action::AskRename,
        ),
        (
            &icon_data::DELETE,
            "Delete (Del)",
            selected > 0 && changeable,
            Action::Trash,
        ),
        (
            &icon_data::PROPERTIES,
            "Properties (Alt+Enter)",
            selected == 1,
            Action::Properties,
        ),
        (
            &icon_data::OPENINTERMINAL,
            "Open terminal (Ctrl+`)",
            folder,
            Action::OpenTerminal,
        ),
    ] {
        if icon_button(ui, icon, hint, enabled).clicked() {
            actions.push(action);
        }
    }

    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
        let hint = "Details pane (Ctrl+Alt+I)";
        if icon_button(ui, &icon_data::PANELRIGHT, hint, true).clicked() {
            actions.push(Action::ToggleInfoPane);
        }
        let dual = "Dual pane (Ctrl+Shift+S)";
        if icon_button(ui, &icon_data::OPENINPANEVERTICAL, dual, true).clicked() {
            actions.push(Action::ToggleDualPane);
        }
        ui.add_enabled_ui(folder, |ui| {
            let icon = match pane.layout {
                Layout::Details => &icon_data::ICONLAYOUT_DETAILS,
                Layout::List => &icon_data::ICONLAYOUT_LIST,
                Layout::Grid => &icon_data::ICONLAYOUT_GRID,
                Layout::Columns => &icon_data::ICONLAYOUT_COLUMNS,
            };
            let layout = menu_button(ui, icon, "", "Layout");
            Popup::menu(&layout).show(|ui| menus::layout_menu(app, pane, ui, actions));
            let sort = menu_button(ui, &icon_data::SORTING, "", "Sort");
            Popup::menu(&sort).show(|ui| menus::sort_menu(pane, ui, actions));
            let select = menu_button(ui, &icon_data::SELECTMODE, "", "Selection");
            Popup::menu(&select).show(|ui| {
                if menu_item(ui, "Select all", "Ctrl+A", true) {
                    actions.push(Action::SelectAll);
                }
                if menu_item(ui, "Invert selection", "", true) {
                    actions.push(Action::InvertSelection);
                }
                if menu_item(ui, "Clear selection", "Esc", selected > 0) {
                    actions.push(Action::ClearSelection);
                }
                ui.separator();
                if menu_check(ui, app.settings.show_hidden, "Show hidden items", "Ctrl+H") {
                    actions.push(Action::ToggleHidden);
                }
            });
            let filter = "Filter (Ctrl+Shift+F)";
            if icon_button(ui, &icon_data::FILTER, filter, true).clicked() {
                actions.push(Action::ToggleFilter);
            }
        });
    });
}
