//! Background threads. The UI sends requests here and reads `Message`s back, so it never waits
//! on the disk.

use crate::clipboard::{self, Clipboard};
use crate::data::{self, FolderView, Snapshot};
use crate::git::RepoInfo;
use crate::jobs::Outcome;
use crate::location;
use crate::recycle::RecycleBin;
use crate::remote::{self, Locked};
use crate::shell::{self, Drive};
use eframe::egui;
use riles_core::{Entry, SortKey};
use riles_data::Store;
use riles_data::history::{self, History, Shell};
use riles_git::{Branch, Commit};
use riles_shell::cloud::{self, CloudDrive};
use std::collections::HashMap;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

const PREVIEW_BYTES: u64 = 16 * 1024;
const MAX_RECENT: usize = 20;

type ClipboardJob = Box<dyn FnOnce(&Reply) + Send>;

pub enum Message {
    Listed {
        id: u64,
        sorted_by: (SortKey, bool),
        result: io::Result<Vec<Entry>>,
    },
    /// A folder shown to the left of the current one in the columns layout.
    ColumnListed {
        folder: PathBuf,
        entries: Vec<Entry>,
    },
    Found {
        id: u64,
        batch: Vec<Entry>,
    },
    SearchDone {
        id: u64,
    },
    OperationDone {
        /// The folder the operation wrote into, if any.
        folder: Option<PathBuf>,
        /// Items that now exist because of the operation.
        created: Vec<PathBuf>,
        errors: Vec<String>,
        /// The clipboard to clear, after moving what had been cut.
        cut: Option<u32>,
        /// Items renamed or moved (`Some`) or sent away (`None`).
        changes: Vec<(PathBuf, Option<PathBuf>)>,
    },
    Data(Snapshot),
    /// How the folder was left, if the user ever changed it.
    FolderView {
        id: u64,
        view: Option<FolderView>,
    },
    Repo {
        id: u64,
        info: Option<RepoInfo>,
    },
    Commits {
        id: u64,
        found: HashMap<PathBuf, Commit>,
    },
    Branches {
        repo: PathBuf,
        list: Vec<Branch>,
    },
    JobProgress {
        id: u64,
        detail: String,
        fraction: Option<f32>,
    },
    JobDone {
        id: u64,
        outcome: Box<Outcome>,
    },
    /// What the extract dialog needs to know about the archives.
    Probed {
        archives: Vec<PathBuf>,
        encrypted: bool,
        /// The guessed encoding of old zip names, if any need one.
        encoding: Option<String>,
    },
    /// A folder to show.
    GoTo(PathBuf),
    Opened(PathBuf),
    Drives(Vec<Drive>),
    Wsl(Vec<String>),
    Recent(Vec<Entry>),
    /// The start of a text file, or `None` if it does not look like text.
    Preview {
        path: PathBuf,
        text: Option<String>,
    },
    /// The clipboard now holds what was copied or cut.
    ClipboardWritten(Result<u32, String>),
    /// What there is to paste into `folder`.
    ClipboardFiles {
        folder: PathBuf,
        result: Result<Option<clipboard::Files>, String>,
    },
    ClipboardCleared(Result<(), String>),
    Cloud(Vec<CloudDrive>),
    /// A folder that needs a login or a password to be listed.
    Locked {
        id: u64,
        locked: Locked,
    },
    /// A typed path turned out to be a file.
    OpenFile(PathBuf),
    /// A typed path turned out to be this folder.
    Typed(PathBuf),
    Error(String),
}

/// A change to the file system.
pub enum Operation {
    NewFolder {
        parent: PathBuf,
        name: String,
    },
    NewFile {
        parent: PathBuf,
        name: String,
    },
    Rename {
        path: PathBuf,
        name: String,
    },
    Trash(Vec<PathBuf>),
    Undo,
    Redo,
    Copy {
        sources: Vec<PathBuf>,
        folder: PathBuf,
    },
    Move {
        sources: Vec<PathBuf>,
        folder: PathBuf,
        /// The sequence number of the clipboard the cut items came from.
        cut: Option<u32>,
    },
}

/// Sends messages to the UI and wakes it up.
#[derive(Clone)]
pub struct Reply {
    sender: Sender<Message>,
    ctx: egui::Context,
}

impl Reply {
    pub fn send(&self, message: Message) {
        // Sending only fails while the app is shutting down.
        let _ = self.sender.send(message);
        self.ctx.request_repaint();
    }
}

pub struct Tasks {
    reply: Reply,
    messages: Receiver<Message>,
    operations: Sender<Work>,
    data: Sender<data::Request>,
    /// One thread, so that copying and then pasting happen in that order.
    clipboard: Sender<ClipboardJob>,
    pub remote: remote::Shared,
    last_id: AtomicU64,
}

impl Tasks {
    pub fn new(ctx: egui::Context) -> Self {
        let (sender, messages) = mpsc::channel();
        let reply = Reply { sender, ctx };
        let (operations, queue) = mpsc::channel();
        let worker = reply.clone();
        // One worker, so two operations can never race for the same free file name, and
        // the undo history has one owner.
        thread::spawn(move || {
            let mut history = None;
            for work in queue {
                match work {
                    Work::Open(store) => match History::open(&store) {
                        Ok(opened) => history = Some(opened),
                        Err(error) => worker.send(Message::Error(format!(
                            "Undo history is unavailable: {error}"
                        ))),
                    },
                    Work::Run(operation) => worker.send(run(operation, history.as_mut())),
                }
            }
        });
        let (data, requests) = mpsc::channel();
        let replies = reply.clone();
        thread::spawn(move || data::serve(requests, replies));
        let (clipboard, work) = mpsc::channel::<ClipboardJob>();
        let replies = reply.clone();
        thread::spawn(move || {
            for job in work {
                job(&replies);
            }
        });
        Self {
            reply,
            messages,
            operations,
            data,
            clipboard,
            remote: remote::Shared::default(),
            last_id: AtomicU64::new(0),
        }
    }

    /// A number no earlier request has, so late answers can be told apart.
    pub fn next_id(&self) -> u64 {
        self.last_id.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub fn next_message(&self) -> Option<Message> {
        self.messages.try_recv().ok()
    }

    pub fn operate(&self, operation: Operation) {
        let _ = self.operations.send(Work::Run(operation));
    }

    pub fn data(&self, request: data::Request) {
        let _ = self.data.send(request);
    }

    pub fn copy_files(&self, clipboard: Clipboard, paths: Vec<PathBuf>, cut: bool) {
        let _ = self.clipboard.send(Box::new(move |reply| {
            reply.send(Message::ClipboardWritten(clipboard.write(&paths, cut)));
        }));
    }

    pub fn read_clipboard(&self, clipboard: Clipboard, folder: PathBuf) {
        let _ = self.clipboard.send(Box::new(move |reply| {
            let result = clipboard.read();
            reply.send(Message::ClipboardFiles { folder, result });
        }));
    }

    pub fn clear_clipboard(&self, clipboard: Clipboard, sequence: u32) {
        let _ = self.clipboard.send(Box::new(move |reply| {
            let result = clipboard.clear_if_unchanged(sequence);
            reply.send(Message::ClipboardCleared(result));
        }));
    }

    /// Reads the registry and files of sync programs, which takes a moment.
    pub fn find_cloud(&self) {
        self.spawn(|reply| reply.send(Message::Cloud(cloud::detect())));
    }

    /// Finds out what a typed path leads to.
    pub fn resolve(&self, path: PathBuf) {
        self.spawn(move |reply| {
            reply.send(match location::resolve(path) {
                Ok(folder) => Message::Typed(folder),
                Err(file) => Message::OpenFile(file),
            });
        });
    }

    /// Opens the stores in `store`: tags, pins, recents, layouts and the undo history.
    pub fn open_store(
        &self,
        store: Store,
        pins: Vec<PathBuf>,
        default_layout: crate::settings::Layout,
    ) {
        let _ = self.operations.send(Work::Open(store.clone()));
        self.data(data::Request::Open {
            store,
            pins,
            default_layout,
        });
    }

    /// Reads the tags of listed items, which means opening each one.
    pub fn read_tags(&self, paths: Vec<PathBuf>) {
        let data = self.data.clone();
        self.spawn(move |_| {
            // Drives without streams simply have no tags.
            let found = paths
                .into_iter()
                .filter_map(|path| {
                    let ids = riles_data::tags::read_file_tags(&path).ok()?;
                    Some((path, ids))
                })
                .collect();
            let _ = data.send(data::Request::TagsRead(found));
        });
    }

    /// What the extract dialog needs to know, which means reading the archives.
    pub fn probe(&self, archives: Vec<PathBuf>) {
        self.spawn(move |reply| {
            let encrypted = archives
                .iter()
                .any(|a| riles_archive::is_encrypted(a).unwrap_or(false));
            let encoding = archives.iter().find_map(|a| {
                riles_archive::detect_encoding(a)
                    .ok()
                    .flatten()
                    .map(str::to_owned)
            });
            reply.send(Message::Probed {
                archives,
                encrypted,
                encoding,
            });
        });
    }

    /// Shows a folder, or opens a file with its app.
    pub fn open_item(&self, path: PathBuf) {
        self.spawn(move |reply| {
            if path.is_dir() {
                reply.send(Message::GoTo(path));
            } else if location::is_browsable(&path) && path.is_file() {
                reply.send(Message::GoTo(location::archive_folder(&path, "")));
            } else if let Err(error) = open::that_detached(&path) {
                reply.send(Message::Error(describe(&path, &error)));
            } else {
                reply.send(Message::Opened(path));
            }
        });
    }

    pub fn spawn(&self, work: impl FnOnce(&Reply) + Send + 'static) {
        let reply = self.reply.clone();
        thread::spawn(move || work(&reply));
    }

    pub fn list(&self, id: u64, folder: PathBuf, sorted_by: (SortKey, bool)) {
        self.spawn(move |reply| {
            let result = riles_core::list_dir(&folder).map(|mut entries| {
                riles_core::sort_entries(&mut entries, sorted_by.0, sorted_by.1);
                entries
            });
            reply.send(Message::Listed {
                id,
                sorted_by,
                result,
            });
        });
    }

    pub fn list_column(&self, folder: PathBuf, sorted_by: (SortKey, bool)) {
        self.spawn(move |reply| {
            let mut entries = riles_core::list_dir(&folder).unwrap_or_default();
            riles_core::sort_entries(&mut entries, sorted_by.0, sorted_by.1);
            reply.send(Message::ColumnListed { folder, entries });
        });
    }

    /// Starts a recursive search. Setting the returned flag stops it.
    pub fn search(&self, id: u64, root: PathBuf, query: String) -> Arc<AtomicBool> {
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        self.spawn(move |reply| {
            riles_core::search(&root, &query, &flag, &|batch| {
                if !flag.load(Ordering::Relaxed) {
                    reply.send(Message::Found { id, batch });
                }
            });
            reply.send(Message::SearchDone { id });
        });
        cancel
    }

    pub fn open(&self, path: PathBuf) {
        self.spawn(move |reply| {
            if let Err(error) = open::that_detached(&path) {
                reply.send(Message::Error(describe(&path, &error)));
            }
        });
    }

    pub fn open_recycle_bin(&self) {
        self.spawn(|reply| {
            let started = std::process::Command::new("explorer.exe")
                .arg("shell:RecycleBinFolder")
                .spawn();
            if let Err(error) = started {
                reply.send(Message::Error(format!("Recycle Bin: {error}")));
            }
        });
    }

    pub fn open_terminal(&self, folder: PathBuf) {
        self.spawn(move |reply| {
            if let Err(error) = terminal(&folder) {
                reply.send(Message::Error(format!("Cannot open a terminal: {error}")));
            }
        });
    }

    pub fn find_drives(&self) {
        // Probing an empty card reader or a lost network drive can take seconds.
        self.spawn(|reply| reply.send(Message::Drives(shell::drives())));
    }

    pub fn find_wsl(&self) {
        self.spawn(|reply| reply.send(Message::Wsl(shell::wsl_distributions())));
    }

    /// The files Windows lists as recently used, newest first.
    pub fn find_recent(&self) {
        self.spawn(|reply| {
            let folder = dirs::data_dir().map(|d| d.join(r"Microsoft\Windows\Recent"));
            let mut entries = folder
                .and_then(|folder| riles_core::list_dir(&folder).ok())
                .unwrap_or_default();
            entries.retain(|e| e.extension().eq_ignore_ascii_case("lnk"));
            entries.sort_by_key(|e| std::cmp::Reverse(e.modified));
            entries.truncate(MAX_RECENT);
            reply.send(Message::Recent(entries));
        });
    }

    pub fn preview(&self, path: PathBuf) {
        self.spawn(move |reply| {
            let text = read_text(&path);
            reply.send(Message::Preview { path, text });
        });
    }
}

fn read_text(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(PREVIEW_BYTES)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.contains(&0) {
        return None;
    }
    match std::str::from_utf8(&bytes) {
        Ok(text) => Some(text.to_owned()),
        // The limit may have cut the last character in half.
        Err(error) if error.error_len().is_none() => {
            Some(String::from_utf8_lossy(&bytes[..error.valid_up_to()]).into_owned())
        }
        Err(_) => None,
    }
}

#[cfg(windows)]
fn terminal(folder: &Path) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    const CREATE_NEW_CONSOLE: u32 = 0x10;
    // Windows Terminal if it is there, otherwise PowerShell.
    Command::new("wt.exe")
        .arg("-d")
        .arg(folder)
        .spawn()
        .or_else(|_| {
            Command::new("powershell.exe")
                .current_dir(folder)
                .creation_flags(CREATE_NEW_CONSOLE)
                .spawn()
        })
        .map(drop)
}

#[cfg(not(windows))]
fn terminal(_folder: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

fn describe(path: &Path, error: &io::Error) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    format!("{}: {error}", name.to_string_lossy())
}

/// Creates an empty file, adding " (2)" and so on rather than replacing anything.
fn create_file(parent: &Path, name: &str) -> io::Result<PathBuf> {
    if name.trim().is_empty() || name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "That name is not allowed",
        ));
    }
    let stem = Path::new(name).file_stem().unwrap_or_default();
    let extension = Path::new(name)
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let mut path = parent.join(name);
    for number in 2.. {
        match std::fs::File::create_new(&path) {
            Ok(_) => break,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                path = parent.join(format!("{} ({number}){extension}", stem.to_string_lossy()));
            }
            Err(error) => return Err(error),
        }
    }
    Ok(path)
}

enum Work {
    Open(Store),
    Run(Operation),
}

#[derive(Default)]
struct Done {
    folder: Option<PathBuf>,
    created: Vec<PathBuf>,
    errors: Vec<String>,
    changes: Vec<(PathBuf, Option<PathBuf>)>,
    cut: Option<u32>,
}

impl Done {
    fn message(self) -> Message {
        Message::OperationDone {
            folder: self.folder,
            created: self.created,
            errors: self.errors,
            changes: self.changes,
            cut: self.cut,
        }
    }

    fn record(&mut self, source: &Path, result: io::Result<PathBuf>) -> Option<PathBuf> {
        match result {
            Ok(path) => {
                self.created.push(path.clone());
                Some(path)
            }
            Err(error) => {
                self.errors.push(describe(source, &error));
                None
            }
        }
    }

    fn step(&mut self, report: history::Report) {
        for (from, to) in &report.changes {
            // Undoing a copy leaves the original alone, so nothing has moved away from it.
            self.created.extend(to.clone());
            self.folder = to
                .as_deref()
                .or(Some(from))
                .and_then(Path::parent)
                .map(Path::to_path_buf);
        }
        self.errors.extend(
            report
                .failures
                .iter()
                .map(|(path, error)| describe(path, error)),
        );
        if let Some(error) = report.save_error {
            self.errors
                .push(format!("Could not save the undo history: {error}"));
        }
        self.changes = report.changes;
    }
}

fn run(operation: Operation, history: Option<&mut History>) -> Message {
    run_with(operation, history, &RecycleBin).message()
}

fn run_with(operation: Operation, history: Option<&mut History>, shell: &dyn Shell) -> Done {
    use history::Operation as Entry;
    let mut done = Done::default();
    let entry = match operation {
        Operation::NewFolder { parent, name } => {
            done.record(Path::new(&name), riles_core::create_folder(&parent, &name));
            done.folder = Some(parent);
            Entry::create_new(done.created.clone())
        }
        Operation::NewFile { parent, name } => {
            done.record(Path::new(&name), create_file(&parent, &name));
            done.folder = Some(parent);
            Entry::create_new(done.created.clone())
        }
        Operation::Rename { path, name } => {
            done.folder = path.parent().map(Path::to_path_buf);
            if let Some(new) = done.record(&path, riles_core::rename(&path, &name)) {
                done.changes.push((path, Some(new)));
            }
            Entry::rename(moved(&done))
        }
        Operation::Trash(paths) => {
            let mut pairs = Vec::new();
            for path in paths {
                match shell.recycle(&path) {
                    Ok(binned) => {
                        done.changes.push((path.clone(), None));
                        pairs.push((path, binned));
                    }
                    Err(error) => done.errors.push(describe(&path, &error)),
                }
            }
            Entry::recycle(pairs)
        }
        Operation::Copy { sources, folder } => {
            let mut pairs = Vec::new();
            for source in sources {
                if let Some(copy) = done.record(&source, riles_core::copy_into(&source, &folder)) {
                    pairs.push((source, copy));
                }
            }
            done.folder = Some(folder);
            Entry::copy(pairs)
        }
        Operation::Move {
            sources,
            folder,
            cut,
        } => {
            done.cut = cut;
            for source in sources {
                if let Some(new) = done.record(&source, riles_core::move_into(&source, &folder))
                    && new != source
                {
                    done.changes.push((source, Some(new)));
                }
            }
            done.folder = Some(folder);
            Entry::move_items(moved(&done))
        }
        step @ (Operation::Undo | Operation::Redo) => {
            let report = history.and_then(|history| match step {
                Operation::Undo => history.undo(shell),
                _ => history.redo(shell),
            });
            if let Some(report) = report {
                done.step(report);
            }
            return done;
        }
    };
    if let Some(history) = history
        && let Err(error) = history.add(entry)
    {
        done.errors
            .push(format!("Could not save the undo history: {error}"));
    }
    done
}

/// The `(old, new)` pairs of a rename or move.
fn moved(done: &Done) -> Vec<(PathBuf, PathBuf)> {
    done.changes
        .iter()
        .filter_map(|(old, new)| Some((old.clone(), new.clone()?)))
        .collect()
}
