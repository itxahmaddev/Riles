use crate::app::{Action, RilesApp};
use eframe::egui::{self, Align, Key, Layout, Response, TextEdit, Vec2, vec2};

const BUTTON_SIZE: Vec2 = vec2(28.0, 22.0);

pub fn show(app: &mut RilesApp, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let buttons = [
            (
                vec2(-1.0, 0.0),
                "Back (Alt+Left)",
                !app.back.is_empty(),
                Action::Back,
            ),
            (
                vec2(1.0, 0.0),
                "Forward (Alt+Right)",
                !app.forward.is_empty(),
                Action::Forward,
            ),
            (
                vec2(0.0, -1.0),
                "Up (Backspace)",
                app.current.parent().is_some(),
                Action::Up,
            ),
        ];
        for (direction, hint, enabled, action) in buttons {
            if arrow_button(ui, direction, enabled)
                .on_hover_text(hint)
                .clicked()
            {
                actions.push(action);
            }
        }
        let refresh = egui::Button::new("⟳").min_size(BUTTON_SIZE);
        if ui.add(refresh).on_hover_text("Refresh (F5)").clicked() {
            actions.push(Action::Refresh);
        }

        // Right to left, so the search box keeps its width and the path box takes the rest.
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if !app.search_text.is_empty() && ui.button("✖").on_hover_text("Clear search").clicked()
            {
                actions.push(Action::ClearSearch);
            }
            let search = ui.add(
                TextEdit::singleline(&mut app.search_text)
                    .hint_text("Search this folder")
                    .desired_width(200.0),
            );
            if search.changed() {
                actions.push(Action::SearchEdited);
            }
            if search.lost_focus() {
                if ui.input(|i| i.key_pressed(Key::Enter)) {
                    actions.push(Action::SearchNow);
                } else if ui.input(|i| i.key_pressed(Key::Escape)) {
                    actions.push(Action::ClearSearch);
                }
            }

            let path = ui
                .add(TextEdit::singleline(&mut app.path_text).desired_width(ui.available_width()));
            if path.lost_focus() {
                if ui.input(|i| i.key_pressed(Key::Enter)) {
                    actions.push(Action::GoToTypedPath);
                } else {
                    app.path_text = app.current.display().to_string();
                }
            }
        });
    });
    ui.add_space(4.0);
}

/// A button with a painted arrow. Fonts draw some arrows as emoji and others as text.
fn arrow_button(ui: &mut egui::Ui, direction: Vec2, enabled: bool) -> Response {
    let button = egui::Button::new("").min_size(BUTTON_SIZE);
    let response = ui.add_enabled(enabled, button);
    let color = if enabled {
        ui.visuals().text_color()
    } else {
        ui.visuals().weak_text_color().gamma_multiply(0.5)
    };
    let stroke = egui::Stroke::new(1.5, color);
    let length = direction * 12.0;
    ui.painter()
        .arrow(response.rect.center() - length / 2.0, length, stroke);
    response
}
