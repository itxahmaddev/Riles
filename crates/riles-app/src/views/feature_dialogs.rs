//! Boxes for archives and Git.

use crate::app::{Action, ArchiveAction, CompressForm, Dialog, ExtractForm, GitAction, RilesApp};
use crate::jobs::{Ask, CompressRequest, ExtractRequest, ExtractTarget};
use crate::location;
use crate::tasks::Operation;
use eframe::egui::{self, Key, TextEdit, Ui};
use riles_archive::{CompressOptions, Level, WriteFormat};
use riles_git::Changes;

const ENCODINGS: [&str; 7] = [
    "UTF-8",
    "Shift_JIS",
    "GBK",
    "Big5",
    "EUC-KR",
    "windows-1251",
    "windows-1252",
];

enum Answer {
    Keep,
    Close,
    Do(Box<Action>),
}

fn finish(action: Action) -> Answer {
    Answer::Do(Box::new(action))
}

/// Draws whichever of these boxes is open.
pub fn show(app: &mut RilesApp, ctx: &egui::Context, actions: &mut Vec<Action>) {
    let Some(mut dialog) = app.dialog.take() else {
        return;
    };
    let branches = app.pane().branches.clone().unwrap_or_default();
    let modal = egui::Modal::new(egui::Id::unique("dialog")).show(ctx, |ui| {
        ui.set_width(380.0);
        match &mut dialog {
            Dialog::Compress(form) => compress(ui, form),
            Dialog::Extract(form) => extract(ui, form),
            Dialog::Job(ask, text) => question(ui, ask, text),
            Dialog::Clone { url, folder } => {
                ui.heading("Clone repository");
                ui.label("Address");
                ui.add(TextEdit::singleline(url).desired_width(f32::INFINITY))
                    .request_focus();
                ui.weak(format!("Into a new folder in {}", folder.display()));
                let (ok, cancel) = buttons(ui, "Clone", !url.trim().is_empty());
                if ok {
                    finish(Action::Git(GitAction::Clone {
                        url: url.clone(),
                        folder: folder.clone(),
                    }))
                } else {
                    close_if(cancel)
                }
            }
            Dialog::NewBranch {
                repo,
                name,
                base,
                checkout,
            } => {
                ui.heading("New branch");
                ui.label("Name");
                ui.add(TextEdit::singleline(name).desired_width(f32::INFINITY));
                egui::ComboBox::from_label("Based on")
                    .selected_text(base.as_str())
                    .show_ui(ui, |ui| {
                        for branch in &branches {
                            ui.selectable_value(base, branch.name.clone(), &branch.name);
                        }
                    });
                ui.checkbox(checkout, "Switch to the new branch");
                let (ok, cancel) = buttons(ui, "Create", !name.trim().is_empty());
                if ok {
                    finish(Action::Git(GitAction::CreateBranch {
                        repo: repo.clone(),
                        name: name.trim().to_owned(),
                        base: base.clone(),
                        checkout: *checkout,
                    }))
                } else {
                    close_if(cancel)
                }
            }
            Dialog::SwitchBranch { repo, branch } => {
                ui.heading(format!("Switch to {branch}"));
                ui.label("There are uncommitted changes. Nothing will be discarded.");
                let mut chosen = None;
                for (text, changes) in [
                    ("Bring my changes to the branch", Changes::Bring),
                    ("Leave them in the stash", Changes::Stash),
                    ("Keep them as they are (plain switch)", Changes::Keep),
                ] {
                    if ui.button(text).clicked() {
                        chosen = Some(changes);
                    }
                }
                let cancel = ui.button("Cancel").clicked();
                match chosen {
                    Some(changes) => finish(Action::Git(GitAction::Switch {
                        repo: repo.clone(),
                        branch: branch.clone(),
                        changes,
                    })),
                    None => close_if(cancel),
                }
            }
            Dialog::DeleteBranch { repo, branch } => {
                ui.heading("Delete branch");
                ui.label(format!(
                    "Delete {branch}? A branch with unmerged commits is not deleted."
                ));
                let (ok, cancel) = buttons(ui, "Delete", true);
                if ok {
                    finish(Action::Git(GitAction::DeleteBranch {
                        repo: repo.clone(),
                        branch: branch.clone(),
                    }))
                } else {
                    close_if(cancel)
                }
            }
            Dialog::FtpLogin {
                url,
                user,
                password,
                wrong,
            } => {
                ui.heading("Sign in");
                ui.label(url.as_str());
                if *wrong {
                    let error = ui.visuals().error_fg_color;
                    ui.colored_label(error, "The server did not accept that login.");
                }
                if url.starts_with("ftp://") {
                    ui.weak("Plain FTP sends the password unencrypted.");
                }
                ui.label("User name");
                ui.add(TextEdit::singleline(user).desired_width(f32::INFINITY));
                ui.label("Password");
                password_box(ui, password);
                let anonymous = ui.button("Sign in anonymously").clicked();
                let (ok, cancel) = buttons(ui, "Sign in", !user.is_empty());
                if ok || anonymous {
                    finish(Action::LogIn {
                        url: url.clone(),
                        user: if anonymous {
                            String::new()
                        } else {
                            user.clone()
                        },
                        password: std::mem::take(password),
                    })
                } else {
                    close_if(cancel)
                }
            }
            Dialog::ArchivePassword {
                archive,
                password,
                wrong,
            } => {
                ui.heading("Password needed");
                ui.label(archive.display().to_string());
                if *wrong {
                    let error = ui.visuals().error_fg_color;
                    ui.colored_label(error, "That password did not work.");
                }
                password_box(ui, password);
                let (ok, cancel) = buttons(ui, "Open", !password.is_empty());
                if ok {
                    finish(Action::Unlock {
                        archive: archive.clone(),
                        password: std::mem::take(password),
                    })
                } else {
                    close_if(cancel)
                }
            }
            Dialog::ConfirmRemoteDelete(items) => {
                ui.heading("Delete from the server");
                let what = match items.as_slice() {
                    [one] => location::name(one),
                    many => format!("{} items", many.len()),
                };
                ui.label(format!(
                    "Permanently delete {what}? A server has no Recycle Bin, so this cannot be \
                     undone."
                ));
                // Enter must not confirm a delete that cannot be taken back.
                ui.add_space(8.0);
                let (ok, cancel) = ui
                    .horizontal(|ui| (ui.button("Delete").clicked(), ui.button("Cancel").clicked()))
                    .inner;
                if ok {
                    finish(Action::RemoteDelete(items.clone()))
                } else {
                    close_if(cancel)
                }
            }
            Dialog::CopyOut { items, destination } => {
                ui.heading("Copy to a folder");
                ui.add(TextEdit::singleline(destination).desired_width(f32::INFINITY));
                ui.weak("Existing items are kept; new ones get a number.");
                let folder = std::path::PathBuf::from(destination.trim());
                let (ok, cancel) = buttons(ui, "Copy", folder.is_absolute());
                if ok {
                    finish(Action::Transfer {
                        items: items.clone(),
                        folder,
                    })
                } else {
                    close_if(cancel)
                }
            }
            Dialog::DropChoice { paths, folder } => {
                ui.heading("Dropped files");
                ui.label(folder.display().to_string());
                let mut chosen = None;
                ui.horizontal(|ui| {
                    if ui.button("Copy here").clicked() {
                        chosen = Some(Action::Transfer {
                            items: paths.clone(),
                            folder: folder.clone(),
                        });
                    }
                    if ui.button("Move here").clicked() {
                        chosen = Some(Action::Run(Operation::Move {
                            sources: paths.clone(),
                            folder: folder.clone(),
                            cut: None,
                        }));
                    }
                });
                let cancel = ui.button("Cancel").clicked();
                match chosen {
                    Some(action) => finish(action),
                    None => close_if(cancel),
                }
            }
            // Drawn elsewhere.
            _ => Answer::Keep,
        }
    });
    let escaped = modal.should_close();
    match modal.inner {
        Answer::Do(action) => actions.push(*action),
        Answer::Close => {}
        Answer::Keep if escaped => {}
        Answer::Keep => app.dialog = Some(dialog),
    }
}

fn close_if(cancel: bool) -> Answer {
    if cancel { Answer::Close } else { Answer::Keep }
}

/// The confirm and cancel buttons; Enter confirms.
fn buttons(ui: &mut Ui, confirm: &str, ready: bool) -> (bool, bool) {
    ui.add_space(8.0);
    let mut answer = (false, false);
    ui.horizontal(|ui| {
        answer.0 = ui.add_enabled(ready, egui::Button::new(confirm)).clicked();
        answer.1 = ui.button("Cancel").clicked();
    });
    answer.0 |= ready && ui.input(|i| i.key_pressed(Key::Enter));
    answer
}

fn password_box(ui: &mut Ui, password: &mut String) {
    ui.add(
        TextEdit::singleline(password)
            .password(true)
            .desired_width(f32::INFINITY),
    );
}

fn compress(ui: &mut Ui, form: &mut CompressForm) -> Answer {
    ui.heading("Create archive");
    ui.label("Name");
    ui.add(TextEdit::singleline(&mut form.name).desired_width(f32::INFINITY));
    ui.horizontal(|ui| {
        ui.label("Format");
        ui.radio_value(&mut form.format, WriteFormat::Zip, "ZIP");
        ui.radio_value(&mut form.format, WriteFormat::SevenZip, "7z");
    });
    egui::ComboBox::from_label("Compression")
        .selected_text(format!("{:?}", form.level))
        .show_ui(ui, |ui| {
            for level in [
                Level::None,
                Level::Fast,
                Level::Low,
                Level::Normal,
                Level::High,
                Level::Ultra,
            ] {
                ui.selectable_value(&mut form.level, level, format!("{level:?}"));
            }
        });
    ui.label("Password (optional)");
    password_box(ui, &mut form.password);
    let name = form.name.trim();
    let valid = !name.is_empty() && !name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']);
    let (ok, cancel) = buttons(ui, "Create", valid);
    if !ok {
        return close_if(cancel);
    }
    finish(Action::Archive(ArchiveAction::Start(CompressRequest {
        sources: form.sources.clone(),
        folder: form.folder.clone(),
        name: name.to_owned(),
        options: CompressOptions {
            format: form.format,
            level: form.level,
            password: (!form.password.is_empty()).then(|| form.password.clone()),
            ..Default::default()
        },
    })))
}

fn extract(ui: &mut Ui, form: &mut ExtractForm) -> Answer {
    ui.heading("Extract files");
    ui.label("Destination folder");
    ui.add(TextEdit::singleline(&mut form.destination).desired_width(f32::INFINITY));
    if form.archives.len() > 1 {
        ui.weak("Each archive gets its own folder there.");
    }
    if form.encrypted {
        ui.label("Password");
        password_box(ui, &mut form.password);
    }
    if let Some(encoding) = &mut form.encoding {
        egui::ComboBox::from_label("Name encoding")
            .selected_text(encoding.as_str())
            .show_ui(ui, |ui| {
                for name in ENCODINGS {
                    ui.selectable_value(encoding, name.to_owned(), name);
                }
            });
    }
    ui.checkbox(&mut form.open_when_done, "Open the folder when done");
    let ready =
        !form.destination.trim().is_empty() && (!form.encrypted || !form.password.is_empty());
    let (ok, cancel) = buttons(ui, "Extract", ready);
    if !ok {
        return close_if(cancel);
    }
    // A relative destination is relative to the folder shown.
    let destination = form.folder.join(form.destination.trim());
    finish(Action::Archive(ArchiveAction::Extract(ExtractRequest {
        archives: form.archives.clone(),
        folder: form.folder.clone(),
        target: ExtractTarget::Into(destination),
        password: form.encrypted.then(|| form.password.clone()),
        encoding: form.encoding.clone(),
        open_when_done: form.open_when_done,
    })))
}

/// A job stopped to ask something.
fn question(ui: &mut Ui, ask: &Ask, text: &mut String) -> Answer {
    let (confirm, ready) = match ask {
        Ask::Password { request, wrong } => {
            ui.heading("Password needed");
            if let Some(archive) = request.archives.first() {
                ui.label(archive.file_name().unwrap_or_default().to_string_lossy());
            }
            if *wrong {
                ui.colored_label(ui.visuals().error_fg_color, "That password did not work.");
            }
            let field = TextEdit::singleline(text)
                .password(true)
                .desired_width(f32::INFINITY);
            ui.add(field).request_focus();
            ("Extract", !text.is_empty())
        }
        Ask::EntryPassword { wrong, .. } => {
            ui.heading("Password needed");
            if *wrong {
                ui.colored_label(ui.visuals().error_fg_color, "That password did not work.");
            }
            let field = TextEdit::singleline(text)
                .password(true)
                .desired_width(f32::INFINITY);
            ui.add(field).request_focus();
            ("Extract", !text.is_empty())
        }
        Ask::Unreadable { skipped, .. } => {
            ui.heading("Some items cannot be read");
            for path in skipped.iter().take(8) {
                ui.add(egui::Label::new(path.display().to_string()).truncate());
            }
            if skipped.len() > 8 {
                ui.label(format!("and {} more", skipped.len() - 8));
            }
            ("Compress without them", true)
        }
    };
    let (ok, cancel) = buttons(ui, confirm, ready);
    if !ok {
        return close_if(cancel);
    }
    let ask = match ask {
        Ask::EntryPassword {
            items,
            folder,
            launch,
            wrong,
        } => Ask::EntryPassword {
            items: items.clone(),
            folder: folder.clone(),
            launch: *launch,
            wrong: *wrong,
        },
        Ask::Password { request, wrong } => Ask::Password {
            request: request.clone(),
            wrong: *wrong,
        },
        Ask::Unreadable { request, skipped } => Ask::Unreadable {
            request: request.clone(),
            skipped: skipped.clone(),
        },
    };
    RilesApp::answer(ask, std::mem::take(text)).map_or(Answer::Close, finish)
}
