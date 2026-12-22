//! Background threads. The UI sends requests here and reads `Message`s back, so it never waits
//! on the disk.

use eframe::egui;
use riles_core::{Entry, SortKey};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

pub enum Message {
    Listed {
        id: u64,
        sorted_by: (SortKey, bool),
        result: io::Result<Vec<Entry>>,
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
    Drives(Vec<PathBuf>),
    Error(String),
}

/// A change to the file system.
pub enum Operation {
    NewFolder {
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
        }
    }

    pub fn next_message(&self) -> Option<Message> {
        self.messages.try_recv().ok()
    }

    pub fn operate(&self, operation: Operation) {
        let _ = self.operations.send(operation);
    }

    pub fn list(&self, id: u64, folder: PathBuf, sorted_by: (SortKey, bool)) {
        let reply = self.reply.clone();
        thread::spawn(move || {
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

    /// Starts a recursive search. Setting the returned flag stops it.
    pub fn search(&self, id: u64, root: PathBuf, query: String) -> Arc<AtomicBool> {
        let cancel = Arc::new(AtomicBool::new(false));
        let reply = self.reply.clone();
        let flag = cancel.clone();
        thread::spawn(move || {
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
        let reply = self.reply.clone();
        thread::spawn(move || {
            if let Err(error) = open::that_detached(&path) {
                reply.send(Message::Error(describe(&path, &error)));
            }
        });
    }

    pub fn find_drives(&self) {
        let reply = self.reply.clone();
        // Probing an empty card reader or a lost network drive can take seconds.
        thread::spawn(move || {
            let drives = if cfg!(windows) {
                (b'A'..=b'Z')
                    .map(|letter| PathBuf::from(format!("{}:\\", letter as char)))
                    .filter(|drive| drive.exists())
                    .collect()
            } else {
                vec![PathBuf::from("/")]
            };
            reply.send(Message::Drives(drives));
        });
    }
}

fn describe(path: &Path, error: &io::Error) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    format!("{}: {error}", name.to_string_lossy())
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
