//! Archives, tags, stored data, undo and Git through the app. Data goes to a temporary
//! store, never the real one.

use super::*;
use crate::jobs::Ask;
use riles_archive::WriteFormat;
use riles_data::Store;
use std::process::Command;

impl Harness {
    fn with_store(tag: &str, files: &[&str]) -> (Self, tempfile::TempDir) {
        let data = tempfile::tempdir().unwrap();
        let mut ui = Self::new(tag, files);
        ui.app.use_store(Store::new(data.path()));
        ui.until("the stores to open", |app| !app.tags.is_empty());
        ui.settle();
        (ui, data)
    }

    /// Runs frames until `done`.
    fn until(&mut self, what: &str, done: impl Fn(&RilesApp) -> bool) {
        let start = Instant::now();
        loop {
            self.frame(Vec::new());
            if done(&self.app) {
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(30),
                "timed out waiting for {what}: {:?}",
                self.app.error
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn act(&mut self, action: Action) {
        self.app.apply(action);
        self.settle();
    }

    fn go(&mut self, folder: &Path) {
        self.act(Action::Navigate(folder.to_path_buf()));
    }
}

fn command_shift() -> egui::Modifiers {
    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT
}

#[test]
fn compress_then_extract_with_a_password() {
    let mut ui = Harness::new("archive", &["a.txt"]);
    ui.select("a.txt");
    ui.act(Action::Archive(ArchiveAction::Compress(WriteFormat::Zip)));
    assert!(ui.root.join("a.txt.zip").exists() || ui.root.join("a.zip").exists());
    fs::remove_file(ui.root.join("a.zip"))
        .or_else(|_| fs::remove_file(ui.root.join("a.txt.zip")))
        .unwrap();
    ui.act(Action::Refresh);

    ui.select("a.txt");
    ui.act(Action::Archive(ArchiveAction::AskCompress));
    let Some(Dialog::Compress(mut form)) = ui.app.dialog.take() else {
        panic!("no create archive dialog");
    };
    form.name = "locked".to_owned();
    ui.act(Action::Archive(ArchiveAction::Start(
        crate::jobs::CompressRequest {
            sources: form.sources,
            folder: form.folder,
            name: form.name,
            options: riles_archive::CompressOptions {
                password: Some("secret".to_owned()),
                ..Default::default()
            },
        },
    )));
    assert!(ui.root.join("locked.zip").exists(), "{:?}", ui.app.error);

    ui.select("locked.zip");
    ui.press(egui::Key::E, command_shift());
    ui.until("a password question", |app| {
        matches!(
            app.dialog,
            Some(Dialog::Job(Ask::Password { wrong: false, .. }, _))
        )
    });
    let answer = |ui: &mut Harness, password: &str| {
        let Some(Dialog::Job(ask, _)) = ui.app.dialog.take() else {
            panic!("no question");
        };
        let action = RilesApp::answer(ask, password.to_owned()).unwrap();
        ui.act(action);
    };
    answer(&mut ui, "nope");
    ui.until("the question again", |app| {
        matches!(
            app.dialog,
            Some(Dialog::Job(Ask::Password { wrong: true, .. }, _))
        )
    });
    answer(&mut ui, "secret");
    // "Smart": one item, so it lands here, next to the original and not over it.
    assert_eq!(
        fs::read_to_string(ui.root.join("a (2).txt")).unwrap(),
        "data"
    );
    assert_eq!(fs::read_to_string(ui.root.join("a.txt")).unwrap(), "data");

    ui.select("locked.zip");
    ui.press(egui::Key::E, egui::Modifiers::COMMAND);
    ui.until("the extract dialog", |app| {
        matches!(app.dialog, Some(Dialog::Extract(_)))
    });
    let Some(Dialog::Extract(form)) = ui.app.dialog.take() else {
        unreachable!();
    };
    assert!(form.encrypted);
    assert_eq!(
        form.destination,
        ui.root.join("locked").display().to_string()
    );
}

#[test]
fn unreadable_archive_reports_an_error() {
    let mut ui = Harness::new("broken", &["bad.zip"]);
    ui.select("bad.zip");
    ui.act(Action::Archive(ArchiveAction::ExtractToFolder));
    assert!(ui.app.error.is_some());
    assert!(!ui.root.join("bad").exists());
}

#[test]
fn undo_and_redo_file_operations() {
    let (mut ui, _data) = Harness::with_store("undo", &["a.txt"]);
    let (a, b) = (ui.root.join("a.txt"), ui.root.join("b.txt"));
    let undo = |ui: &mut Harness| {
        ui.press(egui::Key::Z, egui::Modifiers::COMMAND);
        ui.settle();
        assert_eq!(ui.app.error, None);
    };
    let redo = |ui: &mut Harness| {
        ui.press(egui::Key::Y, egui::Modifiers::COMMAND);
        ui.settle();
        assert_eq!(ui.app.error, None);
    };

    ui.act(Action::Run(Operation::Rename {
        path: a.clone(),
        name: "b.txt".to_owned(),
    }));
    undo(&mut ui);
    assert!(a.exists() && !b.exists());
    redo(&mut ui);
    assert!(b.exists() && !a.exists());

    let moved = ui.root.join("sub/b.txt");
    ui.act(Action::Run(Operation::Move {
        sources: vec![b.clone()],
        folder: ui.root.join("sub"),
        cut: None,
    }));
    // Something new takes the old name: undo must keep both.
    fs::write(&b, "newer").unwrap();
    undo(&mut ui);
    assert_eq!(fs::read_to_string(&b).unwrap(), "newer");
    assert_eq!(
        fs::read_to_string(ui.root.join("b (2).txt")).unwrap(),
        "data"
    );
    assert!(!moved.exists());

    // These two use the real Recycle Bin, and both end with the items back out of it.
    ui.act(Action::Run(Operation::NewFolder {
        parent: ui.root.clone(),
        name: "made".to_owned(),
    }));
    undo(&mut ui);
    assert!(!ui.root.join("made").exists());
    redo(&mut ui);
    assert!(ui.root.join("made").is_dir());

    ui.act(Action::Run(Operation::Trash(vec![b.clone()])));
    assert!(!b.exists(), "{:?}", ui.app.error);
    undo(&mut ui);
    assert_eq!(fs::read_to_string(&b).unwrap(), "newer");
}

#[test]
fn tags_pins_recents_and_layouts_are_kept() {
    let (mut ui, data) = Harness::with_store("data", &["a.txt"]);
    let file = ui.root.join("a.txt");
    let work = ui
        .app
        .tags
        .iter()
        .find(|t| t.name == "Work")
        .unwrap()
        .id
        .clone();
    ui.select("a.txt");
    ui.app.apply(Action::SetTag {
        id: work.clone(),
        on: true,
    });
    ui.until("the tag", |app| !app.tags_of(&file).is_empty());

    let root = ui.root.clone();
    ui.go(&crate::app::pane::tag_folder("Work"));
    assert_eq!(ui.names(), ["a.txt"]);
    ui.go(&crate::app::pane::home());
    ui.go(&root);

    let sub = root.join("sub");
    ui.app.apply(Action::Pin(sub.clone()));
    ui.go(&sub);
    ui.act(Action::SetLayout(Layout::Grid));
    ui.app.apply(Action::Sort(SortKey::Size));
    ui.go(&root);
    ui.until("the default layout", |app| {
        app.pane().layout == Layout::Details
    });
    ui.go(&sub);
    ui.until("the saved layout", |app| {
        app.pane().layout == Layout::Grid && app.pane().sort_key == SortKey::Size
    });

    // A renamed folder keeps its pin and layout.
    ui.go(&root);
    ui.act(Action::Run(Operation::Rename {
        path: sub,
        name: "renamed".to_owned(),
    }));
    let renamed = root.join("renamed");
    ui.until("the pin to follow", |app| app.pinned().contains(&renamed));
    ui.act(Action::OpenItem(file.clone().with_file_name("renamed")));
    ui.until("the folder", |app| app.pane().layout == Layout::Grid);

    let mut again = Harness::new("data2", &[]);
    again.app.use_store(Store::new(data.path()));
    again.until("saved data", |app| {
        app.pinned().contains(&renamed) && !app.tags_of(&file).is_empty()
    });

    ui.go(&root);
    ui.select("a.txt");
    ui.app.apply(Action::ClearTags);
    ui.until("the tag to go", |app| app.tags_of(&file).is_empty());
    assert!(riles_data::tags::read_file_tags(&file).unwrap().is_empty());
}

fn git(folder: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(folder)
        .args([
            "-c",
            "user.name=Riles Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .output()
        .expect("git is installed");
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// Identity for the commands the app runs.
fn configure(repo: &Path) {
    for (name, value) in [
        ("user.name", "Riles Test"),
        ("user.email", "test@example.invalid"),
        ("commit.gpgsign", "false"),
        ("core.hooksPath", "no-hooks"),
    ] {
        git(repo, &["config", name, value]);
    }
}

#[test]
fn git_status_and_actions() {
    let remote = tempfile::tempdir().unwrap();
    git(remote.path(), &["init", "--bare", "."]);
    let url = remote.path().to_string_lossy().into_owned();

    let mut ui = Harness::new("git", &["a.txt"]);
    let root = ui.root.clone();
    assert!(ui.app.pane().git.is_none());
    ui.act(Action::Git(GitAction::Init));
    ui.until("the repository", |app| app.pane().git.is_some());
    configure(&root);
    git(&root, &["add", "a.txt"]);
    git(&root, &["commit", "-m", "First"]);
    git(&root, &["remote", "add", "origin", &url]);
    ui.act(Action::Refresh);
    ui.until("the last commit", |app| !app.pane().commits.is_empty());

    // The user's Git decides what a new repository calls its branch.
    let main = git(&root, &["branch", "--show-current"]);
    let tracking = format!("origin/{main}");
    ui.act(Action::Git(GitAction::Push));
    assert_eq!(ui.app.error, None);

    // Someone else pushes. Opening the folder again must not fetch it.
    let head = format!("refs/heads/{main}");
    git(remote.path(), &["symbolic-ref", "HEAD", &head]);
    let other = tempfile::tempdir().unwrap();
    git(other.path(), &["clone", &url, "."]);
    fs::write(other.path().join("theirs.txt"), "x").unwrap();
    git(other.path(), &["add", "."]);
    git(other.path(), &["commit", "-m", "Theirs"]);
    git(other.path(), &["push"]);
    let seen = git(&root, &["rev-parse", &tracking]);
    ui.go(&root.join("sub"));
    ui.go(&root);
    ui.until("the repository", |app| app.pane().git.is_some());
    assert_eq!(git(&root, &["rev-parse", &tracking]), seen);

    ui.act(Action::Git(GitAction::Fetch));
    ui.until("being behind", |app| {
        let branch = app.pane().git.as_ref().and_then(|g| g.branch.as_ref());
        branch.is_some_and(|b| b.behind == 1)
    });
    ui.act(Action::Git(GitAction::Pull));
    assert!(root.join("theirs.txt").exists(), "{:?}", ui.app.error);
    ui.act(Action::Git(GitAction::Sync));
    assert_eq!(ui.app.error, None);

    ui.until("the repository", |app| app.pane().git.is_some());
    ui.act(Action::Git(GitAction::AskNewBranch));
    let Some(Dialog::NewBranch { repo, base, .. }) = ui.app.dialog.take() else {
        panic!("no new branch dialog");
    };
    ui.act(Action::Git(GitAction::CreateBranch {
        repo,
        name: "topic".to_owned(),
        base,
        checkout: true,
    }));
    assert_eq!(git(&root, &["branch", "--show-current"]), "topic");

    // With changes, switching asks first.
    fs::write(root.join("a.txt"), "changed").unwrap();
    ui.act(Action::Refresh);
    ui.until("the change", |app| {
        app.pane().git.as_ref().is_some_and(|g| g.has_changes())
    });
    ui.act(Action::Git(GitAction::AskSwitch(main.clone())));
    let Some(Dialog::SwitchBranch { repo, branch }) = ui.app.dialog.take() else {
        panic!("no question about the changes");
    };
    ui.act(Action::Git(GitAction::Switch {
        repo,
        branch,
        changes: riles_git::Changes::Bring,
    }));
    assert_eq!(git(&root, &["branch", "--show-current"]), main);
    assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "changed");

    ui.until("the repository", |app| app.pane().git.is_some());
    ui.act(Action::Git(GitAction::AskDeleteBranch("topic".to_owned())));
    let Some(Dialog::DeleteBranch { repo, branch }) = ui.app.dialog.take() else {
        panic!("no confirmation");
    };
    ui.act(Action::Git(GitAction::DeleteBranch { repo, branch }));
    assert_eq!(git(&root, &["branch", "--list", "topic"]), "");

    ui.go(&root.join("sub"));
    ui.act(Action::Git(GitAction::Clone {
        url,
        folder: root.join("sub"),
    }));
    let name = remote.path().file_name().unwrap();
    assert!(
        root.join("sub").join(name).join("theirs.txt").exists(),
        "{:?}",
        ui.app.error
    );
}

#[test]
fn an_archive_opens_as_a_folder_and_files_copy_out() {
    let mut ui = Harness::new("browse", &["a.txt"]);
    ui.select("a.txt");
    ui.act(Action::Archive(ArchiveAction::Compress(WriteFormat::Zip)));
    let archive = ["a.zip", "a.txt.zip"]
        .iter()
        .map(|name| ui.root.join(name))
        .find(|path| path.exists())
        .expect("no archive was made");

    ui.go(&crate::location::archive_folder(&archive, ""));
    assert_eq!(ui.names(), ["a.txt"]);
    ui.select("a.txt");
    ui.frame(vec![egui::Event::Copy]);
    ui.settle();

    let out = ui.root.join("sub");
    ui.go(&out);
    ui.frame(vec![egui::Event::Paste("a.txt".to_owned())]);
    ui.settle();
    ui.until("the file to be extracted", |_| out.join("a.txt").exists());
    assert_eq!(fs::read_to_string(out.join("a.txt")).unwrap(), "data");
}

#[test]
fn custom_tags_are_created_edited_and_deleted() {
    let (mut ui, _data) = Harness::with_store("customtag", &["a.txt"]);
    let file = ui.root.join("a.txt");
    let named = |app: &RilesApp, name: &str| app.tags.iter().find(|t| t.name == name).cloned();

    ui.app.apply(Action::CreateTag {
        name: "Later".to_owned(),
        color: "#112233".to_owned(),
    });
    ui.until("the new tag", |app| named(app, "Later").is_some());
    let id = named(&ui.app, "Later").unwrap().id;

    ui.app.apply(Action::EditTag {
        id: id.clone(),
        name: "Soon".to_owned(),
        color: "#445566".to_owned(),
    });
    ui.until("the new name", |app| named(app, "Soon").is_some());

    ui.select("a.txt");
    ui.app.apply(Action::SetTag {
        id: id.clone(),
        on: true,
    });
    ui.until("the tag on the file", |app| !app.tags_of(&file).is_empty());

    ui.app.apply(Action::DeleteTag(id));
    ui.until("the tag to go", |app| named(app, "Soon").is_none());
    ui.until("the file to lose it", |app| app.tags_of(&file).is_empty());
    assert_eq!(fs::read_to_string(&file).unwrap(), "data");
}
