//! Drives the whole UI without a window, using only temporary folders.

use super::*;
use std::fs;

struct Harness {
    ctx: egui::Context,
    app: RilesApp,
    root: PathBuf,
}

impl Harness {
    fn new(tag: &str, files: &[&str]) -> Self {
        let root = std::env::temp_dir().join(format!("riles-ui-{tag}-{}", std::process::id()));
        fs::create_dir_all(root.join("sub")).unwrap();
        for file in files {
            fs::write(root.join(file), "data").unwrap();
        }
        let ctx = egui::Context::default();
        let app = RilesApp::new(ctx.clone(), root.clone());
        let mut harness = Self { ctx, app, root };
        harness.settle();
        harness
    }

    fn frame(&mut self, events: Vec<egui::Event>) {
        self.app.update_state();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 600.0),
            )),
            events,
            ..Default::default()
        };
        let app = &mut self.app;
        let mut output = self.ctx.run_ui(input, |ui| app.draw(ui));
        output.textures_delta.clear();
    }

    /// Runs frames until no background work is left.
    fn settle(&mut self) {
        let start = Instant::now();
        loop {
            self.frame(Vec::new());
            let busy = self.app.loading
                || self.app.pending_operations > 0
                || self.app.search_due.is_some()
                || self.app.search.as_ref().is_some_and(|s| s.running);
            if !busy {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
        self.frame(Vec::new());
    }

    fn press(&mut self, key: egui::Key, modifiers: egui::Modifiers) {
        self.frame(vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }]);
    }

    fn names(&self) -> Vec<String> {
        (0..self.app.visible.len())
            .map(|row| self.app.entry(row).name.clone())
            .collect()
    }

    fn select(&mut self, name: &str) {
        let row = self.names().iter().position(|n| n == name).unwrap();
        self.app.apply(Action::Click {
            row,
            ctrl: false,
            shift: false,
        });
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn keyboard_navigation_and_stale_listings() {
    let mut ui = Harness::new("nav", &["b.txt", "a.txt"]);
    assert_eq!(ui.names(), ["sub", "a.txt", "b.txt"]);
    ui.press(egui::Key::ArrowDown, egui::Modifiers::NONE);
    ui.press(egui::Key::Enter, egui::Modifiers::NONE);
    assert_eq!(ui.app.current, ui.root.join("sub"));
    // Leave again before the listing of "sub" has been read.
    ui.press(egui::Key::Backspace, egui::Modifiers::NONE);
    ui.settle();
    assert_eq!(ui.app.current, ui.root);
    assert_eq!(ui.names(), ["sub", "a.txt", "b.txt"]);
    assert!(ui.app.selection.contains(&ui.root.join("sub")));
}

#[test]
fn copy_paste_and_cut_paste() {
    let mut ui = Harness::new("paste", &["a.txt"]);
    ui.select("a.txt");
    ui.frame(vec![egui::Event::Copy]);
    let text = ui.root.join("a.txt").to_string_lossy().into_owned();
    ui.frame(vec![egui::Event::Paste("unrelated text".to_owned())]);
    assert_eq!(ui.app.pending_operations, 0);
    ui.frame(vec![egui::Event::Paste(text)]);
    ui.settle();
    assert_eq!(ui.names(), ["sub", "a (2).txt", "a.txt"]);
    assert!(ui.app.selection.contains(&ui.root.join("a (2).txt")));

    ui.frame(vec![egui::Event::Cut]);
    ui.app.apply(Action::Navigate(ui.root.join("sub")));
    ui.settle();
    ui.app.apply(Action::Paste);
    ui.settle();
    assert_eq!(ui.names(), ["a (2).txt"]);
    assert!(!ui.root.join("a (2).txt").exists());
    assert!(!ui.app.can_paste());
}

#[test]
fn dialogs_rename_and_create_and_block_shortcuts() {
    let mut ui = Harness::new("dialog", &["a.txt"]);
    ui.select("a.txt");
    ui.press(egui::Key::F2, egui::Modifiers::NONE);
    ui.frame(Vec::new());
    ui.frame(Vec::new());
    // Delete and Backspace belong to the text field now.
    ui.press(egui::Key::Delete, egui::Modifiers::NONE);
    ui.press(egui::Key::Backspace, egui::Modifiers::NONE);
    assert_eq!(ui.app.pending_operations, 0);
    assert_eq!(ui.app.current, ui.root);
    // The stem was selected, so typing replaces it and keeps the extension.
    ui.frame(vec![egui::Event::Text("new".to_owned())]);
    ui.press(egui::Key::Enter, egui::Modifiers::NONE);
    ui.settle();
    assert!(ui.app.dialog.is_none());
    assert_eq!(ui.names(), ["sub", "new.txt"]);

    ui.press(
        egui::Key::N,
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
    );
    assert!(ui.app.dialog.is_some());
    ui.frame(Vec::new());
    ui.press(egui::Key::Enter, egui::Modifiers::NONE);
    ui.settle();
    assert!(ui.root.join("New folder").is_dir());

    ui.press(egui::Key::F2, egui::Modifiers::NONE);
    ui.frame(Vec::new());
    ui.press(egui::Key::Escape, egui::Modifiers::NONE);
    ui.frame(Vec::new());
    assert!(ui.app.dialog.is_none());
}

#[test]
fn search_finds_and_clears() {
    let mut ui = Harness::new("search", &["a.txt", "sub/needle.txt"]);
    ui.app.search_text = "needle".to_owned();
    ui.app.apply(Action::SearchNow);
    ui.settle();
    assert_eq!(ui.names(), ["needle.txt"]);
    ui.select("needle.txt");
    ui.app.apply(Action::OpenLocation);
    ui.settle();
    assert_eq!(ui.app.current, ui.root.join("sub"));
    assert!(ui.app.search.is_none());
    assert!(ui.app.selection.contains(&ui.root.join("sub/needle.txt")));
    ui.app.apply(Action::Back);
    ui.app.search_text = "a".to_owned();
    ui.app.apply(Action::SearchNow);
    ui.app.apply(Action::ClearSearch);
    ui.settle();
    assert_eq!(ui.names(), ["sub", "a.txt"]);
}

#[test]
fn hidden_sort_and_missing_folder() {
    let mut ui = Harness::new("sort", &["a.txt", "b.txt"]);
    ui.app.apply(Action::Sort(SortKey::Name));
    assert_eq!(ui.names(), ["sub", "b.txt", "a.txt"]);
    ui.app.apply(Action::Navigate(ui.root.join("missing")));
    ui.settle();
    assert!(ui.app.list_error.is_some());
    ui.app.path_text = "..".to_owned();
    ui.app.apply(Action::GoToTypedPath);
    ui.settle();
    assert_eq!(ui.app.current, ui.root);
}
