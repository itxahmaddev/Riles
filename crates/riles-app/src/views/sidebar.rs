use crate::app::{Action, RilesApp};
use eframe::egui;
use std::path::Path;

pub fn show(app: &RilesApp, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.add_space(4.0);
            for (name, path) in &app.places {
                place(app, ui, actions, name, path);
            }
            ui.separator();
            ui.weak("Drives");
            for drive in &app.drives {
                place(app, ui, actions, &drive.display().to_string(), drive);
            }
        });
}

fn place(app: &RilesApp, ui: &mut egui::Ui, actions: &mut Vec<Action>, name: &str, path: &Path) {
    let button = egui::Button::selectable(app.current == path, name)
        .min_size(egui::vec2(ui.available_width(), 22.0))
        .right_text("");
    if ui.add(button).clicked() {
        actions.push(Action::Navigate(path.to_path_buf()));
    }
}
