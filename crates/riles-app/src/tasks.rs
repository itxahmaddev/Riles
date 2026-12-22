//! Background threads. The UI sends requests here and reads `Message`s back, so it never waits
//! on the disk.

use crate::shell::{self, Drive};
use eframe::egui;
use riles_core::{Entry, SortKey};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

const PREVIEW_BYTES: u64 = 16 * 1024;
const MAX_RECENT: usize = 20;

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
    },
    Drives(Vec<Drive>),
    Wsl(Vec<String>),
    Recent(Vec<Entry>),
    /// The start of a text file, or `None` if it does not look like text.
    Preview {
        path: PathBuf,
        text: Option<String>,
    },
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
    Copy {
        sources: Vec<PathBuf>,
        folder: PathBuf,
    },
    Move {
        sources: Vec<PathBuf>,
        folder: PathBuf,
    },
}

/// Sends messages to the UI and wakes it up.
#[derive(Clone)]
struct Reply {
    sender: Sender<Message>,
    ctx: egui::Context,
}

impl Reply {
    fn send(&self, message: Message) {
        // Sending only fails while the app is shutting down.
        let _ = self.sender.send(message);
        self.ctx.request_repaint();
    }
}

pub struct Tasks {
    reply: Reply,
    messages: Receiver<Message>,
    operations: Sender<Operation>,
    last_id: AtomicU64,
}

impl Tasks {
    pub fn new(ctx: egui::Context) -> Self {
        let (sender, messages) = mpsc::channel();
        let reply = Reply { sender, ctx };
        let (operations, queue) = mpsc::channel();
        let worker = reply.clone();
        // One worker, so two operations can never race for the same free file name.
        thread::spawn(move || {
            for operation in queue {
                worker.send(run(operation));
            }
        });
        Self {
            reply,
            messages,
            operations,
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
        let _ = self.operations.send(operation);
    }

    fn spawn(&self, work: impl FnOnce(&Reply) + Send + 'static) {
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

fn run(operation: Operation) -> Message {
    let mut created = Vec::new();
    let mut errors = Vec::new();
    let mut record = |source: &Path, result: io::Result<PathBuf>| match result {
        Ok(path) => created.push(path),
        Err(error) => errors.push(describe(source, &error)),
    };
    let folder = match operation {
        Operation::NewFolder { parent, name } => {
            record(Path::new(&name), riles_core::create_folder(&parent, &name));
            Some(parent)
        }
        Operation::NewFile { parent, name } => {
            record(Path::new(&name), create_file(&parent, &name));
            Some(parent)
        }
        Operation::Rename { path, name } => {
            record(&path, riles_core::rename(&path, &name));
            path.parent().map(Path::to_path_buf)
        }
        Operation::Trash(paths) => {
            if let Err(error) = riles_core::trash_items(&paths) {
                errors.push(format!("Could not move to the Recycle Bin: {error}"));
            }
            None
        }
        Operation::Copy { sources, folder } => {
            for source in &sources {
                record(source, riles_core::copy_into(source, &folder));
            }
            Some(folder)
        }
        Operation::Move { sources, folder } => {
            for source in &sources {
                record(source, riles_core::move_into(source, &folder));
            }
            Some(folder)
        }
    };
    Message::OperationDone {
        folder,
        created,
        errors,
    }
}
