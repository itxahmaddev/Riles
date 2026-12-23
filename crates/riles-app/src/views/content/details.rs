//! The details table. Only the rows on screen are built, so huge folders stay fast.

use super::View;
use crate::app::Action;
use crate::views::{features, widgets};
use crate::{format, git, theme};
use eframe::egui::{self, Align, Label, Layout, RichText, Sense, vec2};
use egui_extras::{Column, TableBuilder};
use riles_core::SortKey;
use std::time::Duration;

pub fn show(view: &View, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    let pane = view.pane;
    let size = view.app.settings.icon_size;
    let row_height = [24.0, 28.0, 32.0, 40.0, 48.0][usize::from(size)];
    pane.stride.set(1);
    // Files marks selected rows with a neutral fill, not the accent color.
    ui.visuals_mut().selection.bg_fill = theme::colors(ui.visuals()).selected;
    ui.visuals_mut().selection.stroke.color = theme::colors(ui.visuals()).text;

    let git = pane.git.as_ref();
    // Looks through the tagged files, not the folder, which can be huge.
    let tagged = !view.app.file_tags.is_empty()
        && (pane.search.is_some()
            || pane.is_virtual()
            || view
                .app
                .file_tags
                .values()
                .any(|(path, _)| path.parent() == Some(pane.current.as_path())));
    // Saved column widths belong to one set of columns.
    // Narrower columns in a repository, so that the Git ones fit.
    let widths = if git.is_some() {
        [130.0, 90.0, 70.0]
    } else {
        [140.0, 110.0, 90.0]
    };
    let mut table = TableBuilder::new(ui)
        .id_salt((git.is_some(), tagged))
        .resizable(true)
        .striped(false)
        .sense(Sense::click_and_drag())
        .auto_shrink(false)
        .cell_layout(Layout::left_to_right(Align::Center))
        .column(Column::remainder().at_least(160.0).clip(true))
        .column(Column::initial(widths[0]).at_least(60.0).clip(true))
        .column(Column::initial(widths[1]).at_least(50.0).clip(true))
        .column(Column::initial(widths[2]).at_least(50.0).clip(true));
    if tagged {
        table = table.column(Column::initial(80.0).at_least(40.0).clip(true));
    }
    if git.is_some() {
        table = table
            .column(Column::initial(75.0).at_least(40.0).clip(true))
            .column(Column::initial(115.0).at_least(60.0).clip(true))
            .column(Column::initial(120.0).at_least(60.0).clip(true));
    }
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
            let mut titles = Vec::new();
            if tagged {
                titles.push("Tags");
            }
            if git.is_some() {
                titles.extend(["Git status", "Last commit", "Message"]);
            }
            for title in titles {
                header.col(|ui| {
                    let color = theme::colors(ui.visuals()).text_secondary;
                    ui.add(Label::new(RichText::new(title).small().color(color)).truncate());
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
                if tagged {
                    row.col(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for tag in view.app.tags_of(&entry.path) {
                            features::dot(ui, tag).on_hover_text(&tag.name);
                            ui.add(Label::new(RichText::new(&tag.name).small()).truncate());
                        }
                    });
                }
                if let Some(info) = git {
                    let commit = pane.commits.get(&entry.path);
                    row.col(|ui| cell(ui, git::label(info.state(&entry.path)).to_owned()));
                    row.col(|ui| {
                        if let Some(commit) = commit {
                            let time = u64::try_from(commit.time).ok().and_then(|s| {
                                std::time::UNIX_EPOCH.checked_add(Duration::from_secs(s))
                            });
                            cell(ui, format::date(time));
                        }
                    });
                    row.col(|ui| {
                        if let Some(commit) = commit {
                            let text = RichText::new(&commit.message).font(widgets::small(ui));
                            let short = commit.sha.get(..7).unwrap_or(&commit.sha);
                            ui.add(Label::new(text).truncate()).on_hover_text(format!(
                                "{}\n{short} by {}",
                                commit.message, commit.author
                            ));
                        }
                    });
                }
                view.interact(index, &row.response(), actions);
            });
        });
}

fn cell(ui: &mut egui::Ui, text: String) {
    let color = theme::colors(ui.visuals()).text_secondary;
    let text = RichText::new(text).font(widgets::small(ui)).color(color);
    ui.add(Label::new(text).truncate());
}
