#![cfg(windows)]

use std::cell::Cell;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use riles_data::Store;
use riles_data::history::{History, Operation, Shell};
use riles_data::layout::{GroupOption, LayoutMode, LayoutStore, RECYCLE_BIN, SortOption};
use riles_data::pinned::PinnedFolders;
use riles_data::recent::{MAX_RECENT, RecentItems};
use riles_data::tags::{TagIndex, TagList, read_file_tags, write_file_tags};

/// A folder under the temp directory, removed when dropped.
struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("riles-data-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, text).unwrap();
        path
    }

    fn store(&self) -> Store {
        Store::new(self.0.join("data"))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A recycle bin that is just a folder.
struct FakeShell {
    bin: PathBuf,
    next: Cell<u32>,
}

impl FakeShell {
    fn new(temp: &Temp) -> Self {
        let bin = temp.0.join("bin");
        fs::create_dir_all(&bin).unwrap();
        Self {
            bin,
            next: Cell::new(0),
        }
    }
}

impl Shell for FakeShell {
    fn recycle(&self, path: &Path) -> io::Result<PathBuf> {
        self.next.set(self.next.get() + 1);
        let binned = self.bin.join(self.next.get().to_string());
        fs::rename(path, &binned)?;
        Ok(binned)
    }

    fn restore(&self, bin_path: &Path, to: &Path) -> io::Result<()> {
        assert!(!to.exists(), "restore must get a free path");
        fs::rename(bin_path, to)
    }

    fn create_link(&self, target: &Path, link: &Path) -> io::Result<()> {
        fs::write(link, target.to_string_lossy().as_bytes())
    }
}

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|id| (*id).to_owned()).collect()
}

fn text(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

#[test]
fn tags_stream_keeps_date_and_read_only() {
    let temp = Temp::new();
    let file = temp.file("a.txt", "one");
    let folder = temp.0.join("folder");
    fs::create_dir(&folder).unwrap();
    for path in [&file, &folder] {
        assert!(read_file_tags(path).unwrap().is_empty());
    }

    let mut permissions = fs::metadata(&file).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&file, permissions).unwrap();
    for path in [&file, &folder] {
        let modified = fs::metadata(path).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        write_file_tags(path, &ids(&["x", "y"])).unwrap();
        assert_eq!(read_file_tags(path).unwrap(), ids(&["x", "y"]));
        assert_eq!(fs::metadata(path).unwrap().modified().unwrap(), modified);
        write_file_tags(path, &[]).unwrap();
        assert!(read_file_tags(path).unwrap().is_empty());
        assert_eq!(fs::metadata(path).unwrap().modified().unwrap(), modified);
    }
    let mut permissions = fs::metadata(&file).unwrap().permissions();
    assert!(permissions.readonly());
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    fs::set_permissions(&file, permissions).unwrap();

    assert_eq!(text(&file), "one");
    assert!(write_file_tags(&file, &ids(&["a,b"])).is_err());
    assert!(write_file_tags(&temp.0.join("missing"), &ids(&["x"])).is_err());
    assert!(!temp.0.join("missing").exists());
}

#[test]
fn tag_definitions() {
    let temp = Temp::new();
    let mut tags = TagList::open(&temp.store()).unwrap();
    assert_eq!(tags.all().len(), 4);
    let new = tags.create("Later", "#000000").unwrap();
    assert!(tags.edit(&new.id, "Soon", "#111111").unwrap());
    assert!(tags.delete(&tags.all()[0].id.clone()).unwrap());

    let tags = TagList::open(&temp.store()).unwrap();
    assert_eq!(tags.all().len(), 4);
    assert_eq!(tags.by_name("soon").next().unwrap().id, new.id);
    let resolved = tags.resolve(&ids(&["nope", &new.id, &tags.all()[0].id]));
    let names: Vec<_> = resolved.iter().map(|tag| tag.name.as_str()).collect();
    assert_eq!(names, ["Work", "Soon", "Unknown"]);
}

#[test]
fn tag_index_follows_files() {
    let temp = Temp::new();
    let folder = temp.0.join("docs");
    fs::create_dir(&folder).unwrap();
    let file = folder.join("a.txt");
    fs::write(&file, "one").unwrap();
    let mut index = TagIndex::open(&temp.store()).unwrap();
    index.set_tags(&file, &ids(&["x", "y"])).unwrap();

    // Renamed by Riles: the folder and what is inside it.
    let renamed = temp.0.join("papers");
    fs::rename(&folder, &renamed).unwrap();
    index.moved(&folder, &renamed).unwrap();
    assert_eq!(index.all()[0].path, renamed.join("a.txt"));
    assert_eq!(index.under(&renamed).count(), 1);

    // Renamed by someone else: found again by file id.
    let other = renamed.join("b.txt");
    fs::rename(renamed.join("a.txt"), &other).unwrap();
    assert_eq!(index.refresh(&other).unwrap(), ids(&["x", "y"]));
    assert_eq!(index.all().len(), 1);
    assert_eq!(index.all()[0].path, other);

    assert!(index.untag_all("x").unwrap().is_empty());
    assert_eq!(read_file_tags(&other).unwrap(), ids(&["y"]));
    let mut index = TagIndex::open(&temp.store()).unwrap();
    assert_eq!(index.with_tag("y").count(), 1);
    index.removed(&renamed).unwrap();
    assert!(index.all().is_empty());
}

#[test]
fn pins_and_recents() {
    let temp = Temp::new();
    let mut pins = PinnedFolders::open(&temp.store()).unwrap();
    assert!(pins.pin(Path::new(r"C:\One")).unwrap());
    assert!(!pins.pin(Path::new(r"c:\one\")).unwrap());
    pins.set_all(&[r"C:\Two".into(), r"C:\One".into(), r"c:\two".into()])
        .unwrap();
    pins.moved(Path::new(r"c:\one"), Path::new(r"D:\Uno"))
        .unwrap();
    let mut pins = PinnedFolders::open(&temp.store()).unwrap();
    assert_eq!(pins.all(), [PathBuf::from(r"C:\Two"), r"D:\Uno".into()]);
    assert!(pins.unpin(Path::new(r"d:\uno")).unwrap());

    let mut recent = RecentItems::open(&temp.store()).unwrap();
    for number in 0..MAX_RECENT + 5 {
        recent
            .add_file(Path::new(&format!(r"C:\{number}.txt")))
            .unwrap();
    }
    recent.add_file(Path::new(r"c:\50.TXT")).unwrap();
    recent.add_folder(Path::new(r"C:\f")).unwrap();
    let mut recent = RecentItems::open(&temp.store()).unwrap();
    assert_eq!(recent.files().len(), MAX_RECENT);
    assert_eq!(recent.files()[0].display_name(false), "50");
    assert_eq!(recent.folders().len(), 1);
    recent.remove(Path::new(r"C:\50.txt")).unwrap();
    assert_eq!(recent.files().len(), MAX_RECENT - 1);
    recent.clear().unwrap();
    assert!(recent.files().is_empty() && recent.folders().is_empty());
}

#[test]
fn layout_preferences() {
    let temp = Temp::new();
    let folder = temp.0.join("pictures");
    fs::create_dir(&folder).unwrap();
    let downloads = temp.0.join("Downloads");
    let mut layouts = LayoutStore::open(&temp.store()).unwrap();
    layouts.set_downloads_folder(Some(downloads.clone()));
    assert_eq!(layouts.get(&downloads).group, GroupOption::DateCreated);
    assert_eq!(layouts.get(&folder).mode, LayoutMode::Details);

    // Saving the default creates nothing.
    layouts.set(&folder, layouts.get(&folder)).unwrap();
    assert!(!layouts.has_own(&folder));

    let mut preferences = layouts.get(&folder);
    preferences.mode = LayoutMode::Grid;
    preferences.sort = SortOption::Size;
    layouts.set(&folder, preferences.clone()).unwrap();
    let renamed = temp.0.join("photos");
    fs::rename(&folder, &renamed).unwrap();
    let mut layouts = LayoutStore::open(&temp.store()).unwrap();
    assert_eq!(layouts.get(&renamed), preferences, "found by file id");
    layouts.moved(&folder, &renamed).unwrap();
    assert!(layouts.has_own(&renamed));
    layouts.reset(&renamed).unwrap();
    assert!(!layouts.has_own(&renamed));

    preferences.mode = LayoutMode::Columns;
    layouts
        .set(Path::new(RECYCLE_BIN), preferences.clone())
        .unwrap();
    assert_eq!(
        layouts.get(Path::new(RECYCLE_BIN)).mode,
        LayoutMode::Details
    );
    layouts.reset_all().unwrap();

    layouts.set_sync_across_folders(true).unwrap();
    preferences.sort = SortOption::DateDeleted;
    layouts.set(&renamed, preferences).unwrap();
    let synced = layouts.get(&downloads);
    assert_eq!(synced.mode, LayoutMode::Columns);
    assert_eq!(synced.sort, SortOption::Name, "bin-only sort is not global");
}

#[test]
fn undo_move_never_overwrites() {
    let temp = Temp::new();
    let shell = FakeShell::new(&temp);
    let mut history = History::open(&temp.store()).unwrap();
    assert!(history.undo(&shell).is_none());

    let old = temp.file("a.txt", "one");
    let new = temp.0.join("b.txt");
    fs::rename(&old, &new).unwrap();
    history
        .add(Operation::rename(vec![(old.clone(), new.clone())]))
        .unwrap();
    temp.file("a.txt", "intruder");

    let report = history.undo(&shell).unwrap();
    assert!(report.failures.is_empty() && report.save_error.is_none());
    assert_eq!(text(&old), "intruder");
    assert_eq!(text(&temp.0.join("a (2).txt")), "one");

    // Persisted, and redo starts from where undo really put the file.
    let mut history = History::open(&temp.store()).unwrap();
    temp.file("b.txt", "second intruder");
    history.redo(&shell).unwrap();
    assert_eq!(text(&new), "second intruder");
    assert_eq!(text(&temp.0.join("b (2).txt")), "one");
    assert!(history.next_redo().is_none());
}

#[test]
fn case_only_rename_round_trips() {
    let temp = Temp::new();
    let shell = FakeShell::new(&temp);
    let mut history = History::open(&temp.store()).unwrap();
    let old = temp.file("a.txt", "one");
    let new = temp.0.join("A.txt");
    fs::rename(&old, &new).unwrap();
    history
        .add(Operation::rename(vec![(old.clone(), new.clone())]))
        .unwrap();
    assert!(history.undo(&shell).unwrap().failures.is_empty());
    assert_eq!(
        fs::canonicalize(&old).unwrap().file_name().unwrap(),
        "a.txt"
    );
}

#[test]
fn undo_copy_create_recycle_and_restore() {
    let temp = Temp::new();
    let shell = FakeShell::new(&temp);
    let mut history = History::open(&temp.store()).unwrap();

    let source = temp.file("a.txt", "one");
    write_file_tags(&source, &ids(&["x"])).unwrap();
    let copy = temp.file("copy.txt", "one");
    history
        .add(Operation::copy(vec![(source.clone(), copy.clone())]))
        .unwrap();
    history.undo(&shell).unwrap();
    assert!(source.exists() && !copy.exists());
    temp.file("copy.txt", "intruder");
    history.redo(&shell).unwrap();
    assert_eq!(text(&copy), "intruder");
    let second = temp.0.join("copy (2).txt");
    assert_eq!(read_file_tags(&second).unwrap(), ids(&["x"]));

    let created = temp.0.join("New folder");
    fs::create_dir(&created).unwrap();
    history
        .add(Operation::create_new(vec![created.clone()]))
        .unwrap();
    history.undo(&shell).unwrap();
    assert!(!created.exists());
    history.redo(&shell).unwrap();
    assert!(created.is_dir());

    let binned = shell.recycle(&source).unwrap();
    history
        .add(Operation::recycle(vec![(source.clone(), binned)]))
        .unwrap();
    temp.file("a.txt", "intruder");
    history.undo(&shell).unwrap();
    assert_eq!(text(&source), "intruder");
    assert_eq!(text(&temp.0.join("a (2).txt")), "one");
    history.redo(&shell).unwrap();
    assert!(!temp.0.join("a (2).txt").exists());

    // Adding after an undo drops what could be redone.
    history.undo(&shell).unwrap();
    history.add(Operation::delete(vec![copy])).unwrap();
    assert!(history.next_redo().is_none());
}

#[test]
fn partial_and_total_failures() {
    let temp = Temp::new();
    let shell = FakeShell::new(&temp);
    let mut history = History::open(&temp.store()).unwrap();
    let kept = temp.file("kept", "k");
    let gone = temp.0.join("gone");
    history
        .add(Operation::move_items(vec![
            (temp.0.join("kept-old"), kept.clone()),
            (temp.0.join("gone-old"), gone.clone()),
        ]))
        .unwrap();
    let report = history.undo(&shell).unwrap();
    assert_eq!(report.failures.len(), 1);
    assert_eq!(report.changes.len(), 1);
    assert_eq!(history.next_redo().unwrap().items.len(), 1);

    history
        .add(Operation::move_items(vec![(temp.0.join("x"), gone)]))
        .unwrap();
    assert_eq!(history.undo(&shell).unwrap().failures.len(), 1);
    assert!(history.next_undo().is_none() && history.next_redo().is_none());
}

#[test]
fn corrupt_data_is_kept_aside() {
    let temp = Temp::new();
    let store = temp.store();
    fs::create_dir_all(store.dir()).unwrap();
    fs::write(store.dir().join("pinned.json"), "not json").unwrap();
    assert!(PinnedFolders::open(&store).unwrap().all().is_empty());
    assert_eq!(text(&store.dir().join("pinned.json.corrupt")), "not json");
}
