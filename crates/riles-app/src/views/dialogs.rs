//! The "New folder" and "Rename" boxes.

use crate::app::{Action, Dialog, RilesApp};
use crate::tasks::Operation;
use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::{self, Key, TextEdit};
use std::path::Path;

pub fn show(app: &mut RilesApp, ctx: &egui::Context, actions: &mut Vec<Action>) {
    let Some(dialog) = &mut app.dialog else {
        return;
    };
    let (title, confirm, name, fresh) = match dialog {
        Dialog::NewFolder { name, fresh } => ("New folder", "Create", name, fresh),
        Dialog::Rename { name, fresh, .. } => ("Rename", "Rename", name, fresh),
    };
    let mut accepted = false;
    let mut cancelled = false;
    let modal = egui::Modal::new(egui::Id::unique("dialog")).show(ctx, |ui| {
        ui.set_width(320.0);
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
        let operation = match app.dialog.take() {
            Some(Dialog::NewFolder { name, .. }) => Some(Operation::NewFolder {
                parent: app.current.clone(),
                name,
            }),
            Some(Dialog::Rename { path, name, .. }) => {
                let unchanged = path.file_name().is_some_and(|old| old == name.as_str());
                (!unchanged).then_some(Operation::Rename { path, name })
            }
            None => None,
        };
        actions.extend(operation.map(Action::Run));
    } else if cancelled {
        app.dialog = None;
    }
}
