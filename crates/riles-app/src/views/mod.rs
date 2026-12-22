//! Draws the window. Views read the state and collect `Action`s.

mod dialogs;
mod sidebar;
mod status;
mod table;
mod toolbar;

use crate::app::{Action, RilesApp};
use eframe::egui;

pub fn show(app: &mut RilesApp, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    egui::Panel::top("toolbar").show(ui, |ui| toolbar::show(app, ui, actions));
    egui::Panel::bottom("status").show(ui, |ui| status::show(app, ui, actions));
    egui::Panel::left("sidebar")
        .default_size(160.0)
        .show(ui, |ui| sidebar::show(app, ui, actions));
    egui::CentralPanel::default().show(ui, |ui| table::show(app, ui, actions));
    dialogs::show(app, ui.ctx(), actions);
}
