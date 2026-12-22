//! The details table. Only the rows on screen are built, so huge folders stay fast.

use super::View;
use crate::app::Action;
use crate::views::widgets;
use crate::{format, theme};
use eframe::egui::{self, Align, Label, Layout, RichText, Sense, vec2};
use egui_extras::{Column, TableBuilder};
use riles_core::SortKey;

pub fn show(view: &View, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    let pane = view.pane;
    let size = view.app.settings.icon_size;
    let row_height = [24.0, 28.0, 32.0, 40.0, 48.0][usize::from(size)];
    pane.stride.set(1);
    // Files marks selected rows with a neutral fill, not the accent color.
    ui.visuals_mut().selection.bg_fill = theme::colors(ui.visuals()).selected;
    ui.visuals_mut().selection.stroke.color = theme::colors(ui.visuals()).text;

    let mut table = TableBuilder::new(ui)
        .resizable(true)
        .striped(false)
        .sense(Sense::click())
        .auto_shrink(false)
        .cell_layout(Layout::left_to_right(Align::Center))
        .column(Column::remainder().at_least(160.0).clip(true))
        .column(Column::initial(140.0).at_least(60.0).clip(true))
        .column(Column::initial(110.0).at_least(50.0).clip(true))
        .column(Column::initial(90.0).at_least(50.0).clip(true));
    if view.scroll_top {
        table = table.vertical_scroll_offset(0.0);
    }
    if let Some(row) = view.scroll_row {
        table = table.scroll_to_row(row, None);
    }

    table
        .header(30.0, |mut header| {
            for (title, key) in [
                ("Name", SortKey::Name),
                ("Date modified", SortKey::Modified),
                ("Type", SortKey::Kind),
                ("Size", SortKey::Size),
            ] {
                header.col(|ui| {
                    let arrow = match (pane.sort_key == key, pane.ascending) {
                        (false, _) => "",
                        (true, true) => " ▲",
                        (true, false) => " ▼",
                    };
                    let color = theme::colors(ui.visuals()).text_secondary;
                    let text = RichText::new(format!("{title}{arrow}"))
                        .small()
                        .color(color);
                    if ui.add(egui::Button::new(text).frame(false)).clicked() {
                        actions.push(Action::Sort(key));
                    }
                });
            }
        })
        .body(|body| {
            body.rows(row_height, pane.visible.len(), |mut row| {
                let index = row.index();
                let entry = pane.entry(index);
                row.set_selected(pane.selection.contains(&entry.path));
                row.col(|ui| {
                    ui.add_space(6.0);
                    let icon = (row_height - 8.0).min(32.0);
                    let (rect, _) = ui.allocate_exact_size(vec2(icon, icon), Sense::hover());
                    view.picture(ui, entry, rect);
                    let name = view.app.display_name(entry);
                    let name = RichText::new(name).color(view.color(ui, entry));
                    // Search results also show which folder they are in.
                    let folder = pane
                        .search
                        .as_ref()
                        .and_then(|_| entry.path.parent()?.strip_prefix(&pane.current).ok())
                        .filter(|folder| !folder.as_os_str().is_empty());
                    match folder {
                        Some(folder) => {
                            ui.add(Label::new(name));
                            let folder = RichText::new(folder.display().to_string()).weak();
                            ui.add(Label::new(folder).truncate());
                        }
                        None => {
                            ui.add(Label::new(name).truncate());
                        }
                    }
                });
                row.col(|ui| cell(ui, format::date(entry.modified)));
                row.col(|ui| cell(ui, format::kind(entry)));
                row.col(|ui| {
                    if !entry.is_dir {
                        cell(ui, format::size(entry.size));
                    }
                });
                view.interact(index, &row.response(), actions);
            });
        });
}

fn cell(ui: &mut egui::Ui, text: String) {
    let color = theme::colors(ui.visuals()).text_secondary;
    let text = RichText::new(text).font(widgets::small(ui)).color(color);
    ui.add(Label::new(text).truncate());
}
