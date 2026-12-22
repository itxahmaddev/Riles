use super::features;
use crate::app::{Action, RilesApp};
use crate::{format, theme};
use eframe::egui::{self, Align, Label, Layout, RichText};

pub fn show(app: &RilesApp, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    let colors = theme::colors(ui.visuals());
    let pane = app.pane();
    let plain = |text: String| RichText::new(text).small().color(colors.text_secondary);
    ui.horizontal_centered(|ui| {
        ui.add_space(12.0);
        if !pane.is_home() {
            let count = pane.visible.len();
            let noun = match (&pane.search, count) {
                (None, 1) => "item",
                (None, _) => "items",
                (Some(_), 1) => "result",
                (Some(_), _) => "results",
            };
            ui.label(plain(format!("{count} {noun}")));
        }
        let selected = pane.selection.len();
        if selected > 0 {
            ui.separator();
            let noun = if selected == 1 { "item" } else { "items" };
            let mut text = format!("{selected} {noun} selected");
            if !pane.selected().any(|entry| entry.is_dir) {
                let size: u64 = pane.selected().map(|entry| entry.size).sum();
                text = format!("{text}  {}", format::size(size));
            }
            ui.label(plain(text));
        }
        if pane.search.as_ref().is_some_and(|search| search.running) {
            ui.separator();
            ui.spinner();
            ui.label(plain("Searching…".to_owned()));
            if ui.small_button("Stop").clicked() {
                actions.push(Action::StopSearch);
            }
        }
        if app.pending_operations > 0 {
            ui.separator();
            ui.spinner();
            ui.label(plain("Working on files…".to_owned()));
        }
        if let Some(notice) = &app.notice {
            ui.separator();
            ui.label(plain(notice.clone()));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            features::git_controls(app, ui, actions);
            if let Some(error) = &app.error {
                ui.add_space(8.0);
                if ui.small_button("✖").on_hover_text("Dismiss").clicked() {
                    actions.push(Action::DismissError);
                }
                let text = RichText::new(error).small().color(colors.critical);
                ui.add(Label::new(text).truncate())
                    .on_hover_text(error.as_str());
            }
        });
    });
}
