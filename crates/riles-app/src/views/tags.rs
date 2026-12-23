//! The Tags page of Settings: create, rename, recolor and delete tags.

use crate::app::{Action, RilesApp};
use eframe::egui::{self, TextEdit, Ui};

/// What is being typed, kept by egui while the page is open.
#[derive(Clone)]
struct Draft {
    name: String,
    color: [u8; 3],
}

fn hex(color: [u8; 3]) -> String {
    let [r, g, b] = color;
    format!("#{r:02X}{g:02X}{b:02X}")
}

pub fn show(app: &mut RilesApp, ui: &mut Ui, actions: &mut Vec<Action>) {
    if app.tags.is_empty() {
        ui.weak("No tags yet.");
    }
    egui::ScrollArea::vertical()
        .max_height(240.0)
        .show(ui, |ui| {
            for tag in &app.tags {
                ui.push_id(&tag.id, |ui| row(app, ui, tag, actions));
            }
        });
    ui.separator();
    ui.label("New tag");
    let id = ui.scope_id().with("new");
    let mut draft = ui.data_mut(|d| d.get_temp::<Draft>(id)).unwrap_or(Draft {
        name: String::new(),
        color: [0x00, 0x72, 0xBD],
    });
    ui.horizontal(|ui| {
        ui.color_edit_button_srgb(&mut draft.color);
        ui.add(
            TextEdit::singleline(&mut draft.name)
                .hint_text("Name")
                .desired_width(220.0),
        );
        let name = draft.name.trim();
        let ready = !name.is_empty() && app.tag_named(name, "").is_none();
        if ui.add_enabled(ready, egui::Button::new("Create")).clicked() {
            actions.push(Action::CreateTag {
                name: name.to_owned(),
                color: hex(draft.color),
            });
            draft.name.clear();
        }
    });
    ui.data_mut(|d| d.insert_temp(id, draft));
}

fn row(app: &RilesApp, ui: &mut Ui, tag: &riles_data::tags::Tag, actions: &mut Vec<Action>) {
    let id = ui.scope_id().with("draft");
    let shown = super::features::tag_color(tag);
    let saved = [shown.r(), shown.g(), shown.b()];
    let mut draft = ui.data_mut(|d| d.get_temp::<Draft>(id)).unwrap_or(Draft {
        name: tag.name.clone(),
        color: saved,
    });
    let asking = ui.scope_id().with("delete");
    let mut confirm = ui.data_mut(|d| d.get_temp::<bool>(asking)).unwrap_or(false);
    let mut keep = true;
    ui.horizontal(|ui| {
        ui.color_edit_button_srgb(&mut draft.color);
        ui.add(TextEdit::singleline(&mut draft.name).desired_width(160.0));
        if confirm {
            ui.label("Delete and remove from files?");
            if ui.button("Delete").clicked() {
                actions.push(Action::DeleteTag(tag.id.clone()));
                confirm = false;
                keep = false;
            }
            if ui.button("Keep").clicked() {
                confirm = false;
            }
            return;
        }
        let name = draft.name.trim();
        let changed = name != tag.name || draft.color != saved;
        let valid = !name.is_empty() && app.tag_named(name, &tag.id).is_none();
        if ui
            .add_enabled(changed && valid, egui::Button::new("Save"))
            .clicked()
        {
            actions.push(Action::EditTag {
                id: tag.id.clone(),
                name: name.to_owned(),
                color: hex(draft.color),
            });
            keep = false;
        }
        if ui.button("Delete").clicked() {
            confirm = true;
        }
    });
    ui.data_mut(|d| {
        d.insert_temp(asking, confirm);
        // An unchanged row follows the saved tag.
        if keep && (draft.name != tag.name || draft.color != saved) {
            d.insert_temp(id, draft);
        } else {
            d.remove::<Draft>(id);
        }
    });
}
