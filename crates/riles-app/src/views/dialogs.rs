//! Boxes that need an answer: names, delete confirmation, properties and settings.

use super::{feature_dialogs, info_pane};
use crate::app::{Action, Dialog, RilesApp, SettingsPage};
use crate::icon_data;
use crate::location;
use crate::settings::{Layout, ThemeChoice};
use crate::tasks::Operation;
use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::{self, Key, RichText, TextEdit, vec2};
use std::path::Path;

pub fn show(app: &mut RilesApp, ctx: &egui::Context, actions: &mut Vec<Action>) {
    match &app.dialog {
        None => {}
        Some(Dialog::Settings(page)) => settings(app, ctx, *page, actions),
        Some(Dialog::ConfirmDelete(_)) => confirm_delete(app, ctx, actions),
        Some(Dialog::Properties(_)) => properties(app, ctx),
        Some(Dialog::NewFolder { .. } | Dialog::NewFile { .. } | Dialog::Rename { .. }) => {
            name(app, ctx, actions)
        }
        Some(_) => feature_dialogs::show(app, ctx, actions),
    }
}

fn modal<R>(
    ctx: &egui::Context,
    width: f32,
    content: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::ModalResponse<R> {
    egui::Modal::new(egui::Id::unique("dialog")).show(ctx, |ui| {
        ui.set_width(width);
        content(ui)
    })
}

fn name(app: &mut RilesApp, ctx: &egui::Context, actions: &mut Vec<Action>) {
    let Some(dialog) = &mut app.dialog else {
        return;
    };
    let (title, confirm, name, fresh) = match dialog {
        Dialog::NewFolder { name, fresh } => ("New folder", "Create", name, fresh),
        Dialog::NewFile { name, fresh } => ("New text document", "Create", name, fresh),
        Dialog::Rename { name, fresh, .. } => ("Rename", "Rename", name, fresh),
        _ => return,
    };
    let mut accepted = false;
    let mut cancelled = false;
    let modal = modal(ctx, 320.0, |ui| {
        ui.heading(title);
        let mut output = TextEdit::singleline(name)
            .desired_width(f32::INFINITY)
            .show(ui);
        if std::mem::take(fresh) {
            output.response.request_focus();
            // Select the name without the extension, so typing keeps the file type.
            let stem = Path::new(name.as_str())
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or(name);
            let range = CCursorRange::two(CCursor::new(0), CCursor::new(stem.chars().count()));
            output.state.cursor.set_char_range(Some(range));
            output.state.store(ui.ctx(), output.response.id);
        }
        accepted = output.response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        cancelled = output.response.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape));
        ui.horizontal(|ui| {
            accepted |= ui.button(confirm).clicked();
            cancelled |= ui.button("Cancel").clicked();
        });
    });
    cancelled |= modal.should_close();

    if accepted {
        let parent = app.pane().current.clone();
        if location::is_ftp(&parent) {
            actions.extend(match app.dialog.take() {
                Some(Dialog::NewFolder { name, .. }) => {
                    Some(Action::RemoteNewFolder { parent, name })
                }
                Some(Dialog::Rename { path, name, .. }) => {
                    let unchanged = location::name(&path) == name;
                    (!unchanged).then_some(Action::RemoteRename { path, name })
                }
                _ => None,
            });
            return;
        }
        let operation = match app.dialog.take() {
            Some(Dialog::NewFolder { name, .. }) => Some(Operation::NewFolder { parent, name }),
            Some(Dialog::NewFile { name, .. }) => Some(Operation::NewFile { parent, name }),
            Some(Dialog::Rename { path, name, .. }) => {
                let unchanged = path.file_name().is_some_and(|old| old == name.as_str());
                (!unchanged).then_some(Operation::Rename { path, name })
            }
            _ => None,
        };
        actions.extend(operation.map(Action::Run));
    } else if cancelled {
        app.dialog = None;
    }
}

fn confirm_delete(app: &mut RilesApp, ctx: &egui::Context, actions: &mut Vec<Action>) {
    let Some(Dialog::ConfirmDelete(paths)) = &app.dialog else {
        return;
    };
    let mut accepted = false;
    let mut cancelled = false;
    let modal = modal(ctx, 360.0, |ui| {
        ui.heading("Delete");
        let what = match paths.as_slice() {
            [one] => one
                .file_name()
                .unwrap_or(one.as_os_str())
                .to_string_lossy()
                .into_owned(),
            many => format!("{} items", many.len()),
        };
        ui.label(format!("Move {what} to the Recycle Bin?"));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            accepted = ui.button("Delete").clicked();
            cancelled = ui.button("Cancel").clicked();
        });
        accepted |= ui.input(|i| i.key_pressed(Key::Enter));
    });
    // The key press that opened this box must not also answer it.
    let fresh = ctx.input(|i| i.key_pressed(Key::Delete) || i.key_pressed(Key::D));
    if accepted && !fresh {
        if let Some(Dialog::ConfirmDelete(paths)) = app.dialog.take() {
            actions.push(Action::Run(Operation::Trash(paths)));
        }
    } else if cancelled || modal.should_close() {
        app.dialog = None;
    }
}

fn properties(app: &mut RilesApp, ctx: &egui::Context) {
    let Some(Dialog::Properties(entry)) = &app.dialog else {
        return;
    };
    let mut close = false;
    let modal = modal(ctx, 360.0, |ui| {
        ui.heading(&entry.name);
        ui.separator();
        info_pane::details(ui, entry);
        if entry.is_hidden {
            ui.weak("Hidden");
        }
        close = ui.button("Close").clicked();
    });
    if close || modal.should_close() {
        app.dialog = None;
    }
}

fn settings(
    app: &mut RilesApp,
    ctx: &egui::Context,
    mut page: SettingsPage,
    actions: &mut Vec<Action>,
) {
    let mut close = false;
    let modal = modal(ctx, 640.0, |ui| {
        ui.horizontal(|ui| {
            ui.heading("Settings");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                close = ui.button("Close").clicked();
            });
        });
        ui.separator();
        ui.horizontal_top(|ui| {
            ui.set_min_height(340.0);
            ui.vertical(|ui| {
                ui.set_width(170.0);
                for (value, name, icon) in [
                    (
                        SettingsPage::General,
                        "General",
                        &icon_data::SETTINGS_GENERAL,
                    ),
                    (
                        SettingsPage::Appearance,
                        "Appearance",
                        &icon_data::SETTINGS_APPEARANCE,
                    ),
                    (
                        SettingsPage::FilesFolders,
                        "Files & folders",
                        &icon_data::SETTINGS_FILESFOLDERS,
                    ),
                    (SettingsPage::Tags, "Tags", &icon_data::SETTINGS_TAGS),
                    (SettingsPage::About, "About", &icon_data::SETTINGS_ABOUT),
                ] {
                    ui.horizontal(|ui| {
                        super::widgets::icon(ui, icon, 16.0);
                        let button = egui::Button::selectable(page == value, name)
                            .right_text("")
                            .min_size(vec2(140.0, 30.0));
                        if ui.add(button).clicked() {
                            page = value;
                        }
                    });
                }
            });
            ui.separator();
            ui.vertical(|ui| settings_page(app, ui, page, actions));
        });
    });
    if close || modal.should_close() {
        app.dialog = None;
    } else {
        app.dialog = Some(Dialog::Settings(page));
    }
}

fn settings_page(
    app: &mut RilesApp,
    ui: &mut egui::Ui,
    page: SettingsPage,
    actions: &mut Vec<Action>,
) {
    ui.spacing_mut().item_spacing.y = 10.0;
    match page {
        SettingsPage::General => {
            ui.label("Default layout");
            ui.horizontal(|ui| {
                for (layout, name) in Layout::ALL {
                    if ui.radio(app.settings.layout == layout, name).clicked() {
                        actions.push(Action::SetDefaultLayout(layout));
                    }
                }
            });
            ui.checkbox(&mut app.settings.confirm_delete, "Ask before deleting");
        }
        SettingsPage::Appearance => {
            ui.label("Theme");
            ui.horizontal(|ui| {
                for (theme, name) in ThemeChoice::ALL {
                    ui.radio_value(&mut app.settings.theme, theme, name);
                }
            });
            ui.checkbox(&mut app.settings.show_sidebar, "Show sidebar");
            ui.checkbox(&mut app.settings.show_toolbar, "Show toolbar");
            ui.checkbox(&mut app.settings.show_status_bar, "Show status bar");
            ui.checkbox(&mut app.settings.show_info_pane, "Show details pane");
        }
        SettingsPage::FilesFolders => {
            let mut hidden = app.settings.show_hidden;
            if ui.checkbox(&mut hidden, "Show hidden items").changed() {
                actions.push(Action::ToggleHidden);
            }
            ui.checkbox(&mut app.settings.show_extensions, "Show file extensions");
        }
        SettingsPage::Tags => super::tags::show(app, ui, actions),
        SettingsPage::About => {
            ui.label(RichText::new("Riles").heading());
            ui.label(concat!("Version ", env!("CARGO_PKG_VERSION")));
            ui.label("A fast file manager written in Rust.");
            ui.weak("Includes icon shapes from the Files project, MIT License.");
            ui.weak("See THIRD_PARTY_NOTICES.md.");
        }
    }
}
