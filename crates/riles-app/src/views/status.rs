use crate::app::{Action, RilesApp};
use crate::format;
use eframe::egui::{self, Align, Label, Layout};

pub fn show(app: &RilesApp, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        let count = app.visible.len();
        let noun = match (&app.search, count) {
            (None, 1) => "item",
            (None, _) => "items",
            (Some(_), 1) => "result",
            (Some(_), _) => "results",
        };
        ui.label(format!("{count} {noun}"));

        if app.selection.len() > 0 {
            ui.separator();
            let size: u64 = app.selected().map(|entry| entry.size).sum();
            let folders = app.selected().any(|entry| entry.is_dir);
            let mut text = format!("{} selected", app.selection.len());
            if !folders {
                text = format!("{text} ({})", format::size(size));
            }
            ui.label(text);
        }
        if app.search.as_ref().is_some_and(|search| search.running) {
            ui.separator();
            ui.spinner();
            ui.label("Searching…");
            if ui.small_button("Stop").clicked() {
                actions.push(Action::StopSearch);
            }
        }
        if app.pending_operations > 0 {
            ui.separator();
            ui.spinner();
            ui.label("Working on files…");
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let mut show_hidden = app.show_hidden;
            if ui.checkbox(&mut show_hidden, "Hidden files").changed() {
                actions.push(Action::ToggleHidden);
            }
            if let Some(error) = &app.error {
                ui.separator();
                if ui.small_button("✖").on_hover_text("Dismiss").clicked() {
                    actions.push(Action::DismissError);
                }
                let text = egui::RichText::new(error).color(ui.visuals().error_fg_color);
                ui.add(Label::new(text).truncate())
                    .on_hover_text(error.as_str());
            }
        });
    });
}
