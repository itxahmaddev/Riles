//! Menus and status bar controls for archives, Git, tags and background jobs.

use super::widgets::{menu_check, menu_item};
use crate::app::{Action, ArchiveAction, GitAction, Pane, RilesApp};
use crate::theme;
use eframe::egui::{self, Color32, Popup, RichText, Sense, Ui, vec2};
use riles_archive::WriteFormat;
use riles_data::tags::Tag;
use riles_git::Branch;

/// The color of a tag, written as `#RRGGBB`.
pub fn tag_color(tag: &Tag) -> Color32 {
    let hex = tag.color.trim_start_matches('#');
    let value = u32::from_str_radix(hex, 16)
        .ok()
        .filter(|_| hex.len() == 6)
        .unwrap_or(0x9e_a3_a1);
    let [_, r, g, b] = value.to_be_bytes();
    Color32::from_rgb(r, g, b)
}

pub fn dot(ui: &mut Ui, tag: &Tag) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
    ui.painter()
        .circle_filled(rect.center(), 5.0, tag_color(tag));
    response
}

/// Compress and extract entries for the selection.
pub fn archive_entries(app: &RilesApp, pane: &Pane, ui: &mut Ui, actions: &mut Vec<Action>) {
    let selected = pane.selected_paths();
    if selected.is_empty() {
        return;
    }
    let mut add = |action| actions.push(Action::Archive(action));
    let archives = !app.selected_archives().is_empty();
    if archives {
        if menu_item(ui, "Extract files...", "Ctrl+E", true) {
            add(ArchiveAction::AskExtract);
        }
        if menu_item(ui, "Extract here", "", true) {
            add(ArchiveAction::ExtractHere);
        }
        if menu_item(ui, "Extract here (smart)", "Ctrl+Shift+E", true) {
            add(ArchiveAction::ExtractSmart);
        }
        let folder = match selected.as_slice() {
            [one] => format!("Extract to {}\\", riles_archive::child_folder_name(one)),
            _ => "Extract to new folders".to_owned(),
        };
        if menu_item(ui, &folder, "", true) {
            add(ArchiveAction::ExtractToFolder);
        }
    }
    // A single archive is not offered to be compressed again.
    if !archives || selected.len() > 1 {
        let name = riles_archive::archive_name_for(&selected);
        ui.menu_button("Compress", |ui| {
            if menu_item(ui, &format!("Create {name}.zip"), "", true) {
                add(ArchiveAction::Compress(WriteFormat::Zip));
            }
            if menu_item(ui, &format!("Create {name}.7z"), "", true) {
                add(ArchiveAction::Compress(WriteFormat::SevenZip));
            }
            if menu_item(ui, "Create archive...", "", true) {
                add(ArchiveAction::AskCompress);
            }
        });
    }
}

/// The tag submenu of the item menu.
pub fn tag_entries(app: &RilesApp, pane: &Pane, ui: &mut Ui, actions: &mut Vec<Action>) {
    if app.tags.is_empty() {
        return;
    }
    ui.menu_button("Tags", |ui| {
        for tag in &app.tags {
            // Checked only when every selected item has it.
            let all = pane
                .selected()
                .all(|e| app.tags_of(&e.path).iter().any(|t| t.id == tag.id));
            ui.horizontal(|ui| {
                dot(ui, tag);
                if menu_check(ui, all, &tag.name, "") {
                    actions.push(Action::SetTag {
                        id: tag.id.clone(),
                        on: !all,
                    });
                }
            });
        }
        ui.separator();
        let any = pane.selected().any(|e| !app.tags_of(&e.path).is_empty());
        if menu_item(ui, "Remove all tags", "", any) {
            actions.push(Action::ClearTags);
        }
    });
}

/// Git entries for the folder background menu.
pub fn git_menu(pane: &Pane, ui: &mut Ui, actions: &mut Vec<Action>) {
    if pane.is_virtual() {
        return;
    }
    ui.menu_button("Git", |ui| {
        let mut add = |action| actions.push(Action::Git(action));
        if pane.git.is_some() {
            if menu_item(ui, "Fetch", "", true) {
                add(GitAction::Fetch);
            }
            if menu_item(ui, "Pull", "", true) {
                add(GitAction::Pull);
            }
            if menu_item(ui, "Push", "", true) {
                add(GitAction::Push);
            }
            if menu_item(ui, "Sync", "", true) {
                add(GitAction::Sync);
            }
            if menu_item(ui, "New branch...", "", true) {
                add(GitAction::AskNewBranch);
            }
        } else if menu_item(ui, "Initialize repository", "", true) {
            add(GitAction::Init);
        }
        if menu_item(ui, "Clone repository...", "", true) {
            add(GitAction::AskClone);
        }
    });
}

fn counts(branch: &Branch) -> String {
    let mut text = String::new();
    if branch.ahead > 0 {
        text.push_str(&format!(" ↑{}", branch.ahead));
    }
    if branch.behind > 0 {
        text.push_str(&format!(" ↓{}", branch.behind));
    }
    text
}

/// The branch button and the network buttons at the right of the status bar.
/// Drawn right to left.
pub fn git_controls(app: &RilesApp, ui: &mut Ui, actions: &mut Vec<Action>) {
    let pane = app.pane();
    let Some(info) = &pane.git else {
        return;
    };
    let colors = theme::colors(ui.visuals());
    let name = info.branch.as_ref().map_or_else(
        || "No commits yet".to_owned(),
        |branch| format!("{}{}", branch.name, counts(branch)),
    );
    ui.add_space(8.0);
    let button = ui.small_button(format!("⎇ {name}"));
    if button.clicked() {
        actions.push(Action::Git(GitAction::LoadBranches));
    }
    Popup::menu(&button).show(|ui| branch_menu(pane, ui, actions));
    for (label, hint, action) in [
        ("Sync", "Pull, then push", GitAction::Sync),
        ("Push", "Push the current branch", GitAction::Push),
        ("Pull", "Pull from the upstream branch", GitAction::Pull),
        ("Fetch", "Fetch every remote", GitAction::Fetch),
    ] {
        if ui.small_button(label).on_hover_text(hint).clicked() {
            actions.push(Action::Git(action));
        }
    }
    let changed = info.status.entries.len();
    if info.has_changes() || changed > 0 {
        let ignored = info
            .status
            .entries
            .values()
            .filter(|kind| **kind == riles_git::ChangeKind::Ignored)
            .count();
        if changed > ignored {
            let text = format!("{} changed", changed - ignored);
            ui.label(RichText::new(text).small().color(colors.text_secondary));
        }
    }
}

fn branch_menu(pane: &Pane, ui: &mut Ui, actions: &mut Vec<Action>) {
    ui.set_min_width(240.0);
    if menu_item(ui, "New branch...", "", true) {
        actions.push(Action::Git(GitAction::AskNewBranch));
    }
    let Some(branches) = &pane.branches else {
        ui.spinner();
        return;
    };
    egui::ScrollArea::vertical()
        .max_height(320.0)
        .show(ui, |ui| {
            for (title, remote) in [("Local", false), ("Remote", true)] {
                let mut shown = branches.iter().filter(|b| b.is_remote == remote).peekable();
                if shown.peek().is_none() {
                    continue;
                }
                ui.separator();
                ui.weak(title);
                for branch in shown {
                    let text = format!("{}{}", branch.name, counts(branch));
                    if menu_check(ui, branch.is_head, &text, "") && !branch.is_head {
                        actions.push(Action::Git(GitAction::AskSwitch(branch.name.clone())));
                    }
                }
            }
            let deletable: Vec<&Branch> = branches
                .iter()
                .filter(|b| !b.is_remote && !b.is_head)
                .collect();
            if !deletable.is_empty() {
                ui.separator();
                ui.menu_button("Delete branch", |ui| {
                    for branch in deletable {
                        if menu_item(ui, &branch.name, "", true) {
                            let name = branch.name.clone();
                            actions.push(Action::Git(GitAction::AskDeleteBranch(name)));
                        }
                    }
                });
            }
        });
}

/// Running jobs, in the bottom right corner.
pub fn status_center(app: &RilesApp, ctx: &egui::Context, actions: &mut Vec<Action>) {
    if app.jobs.is_empty() {
        return;
    }
    egui::Area::new(egui::Id::unique("jobs"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::RIGHT_BOTTOM, vec2(-16.0, -40.0))
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width(300.0);
                for job in &app.jobs {
                    ui.add(egui::Label::new(&job.title).truncate());
                    let bar = match job.fraction {
                        Some(fraction) => egui::ProgressBar::new(fraction).show_percentage(),
                        None => egui::ProgressBar::new(0.0).animate(true),
                    };
                    ui.add(bar);
                    ui.horizontal(|ui| {
                        if !matches!(job.cancel, crate::jobs::Cancel::No)
                            && ui.small_button("Cancel").clicked()
                        {
                            actions.push(Action::CancelJob(job.id));
                        }
                        ui.add(egui::Label::new(RichText::new(&job.detail).small()).truncate());
                    });
                }
            });
        });
}
