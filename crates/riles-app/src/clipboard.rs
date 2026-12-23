//! The clipboard for files. The app uses the Windows file clipboard, the one Explorer uses;
//! tests use one in memory, so they never touch the user's.

use riles_shell::{DropEffect, clipboard as system};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

#[derive(Default)]
pub struct Memory {
    files: Option<(Vec<PathBuf>, bool)>,
    sequence: u32,
}

#[derive(Clone)]
pub enum Clipboard {
    Memory(Arc<Mutex<Memory>>),
    /// The window that owns what is written.
    System(isize),
}

/// Files to paste.
pub struct Files {
    pub paths: Vec<PathBuf>,
    pub cut: bool,
    /// Changes whenever the clipboard does.
    pub sequence: u32,
}

fn lock(memory: &Mutex<Memory>) -> MutexGuard<'_, Memory> {
    memory.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Default for Clipboard {
    fn default() -> Self {
        Self::Memory(Arc::default())
    }
}

impl Clipboard {
    /// Cheap enough to call while drawing.
    pub fn sequence(&self) -> u32 {
        match self {
            Self::Memory(memory) => lock(memory).sequence,
            Self::System(_) => system::sequence_number(),
        }
    }

    /// Cheap enough to call while drawing.
    pub fn has_files(&self) -> bool {
        match self {
            Self::Memory(memory) => lock(memory).files.is_some(),
            Self::System(_) => system::has_files(),
        }
    }

    /// Returns the sequence number. May wait for another program; not for the UI thread.
    pub fn write(&self, paths: &[PathBuf], cut: bool) -> Result<u32, String> {
        match self {
            Self::Memory(memory) => {
                let mut memory = lock(memory);
                memory.files = Some((paths.to_vec(), cut));
                memory.sequence += 1;
                Ok(memory.sequence)
            }
            Self::System(owner) => {
                let effect = if cut {
                    DropEffect::Move
                } else {
                    DropEffect::Copy
                };
                system::write_files(*owner, paths, effect).map_err(|e| e.to_string())
            }
        }
    }

    pub fn read(&self) -> Result<Option<Files>, String> {
        match self {
            Self::Memory(memory) => {
                let memory = lock(memory);
                Ok(memory.files.as_ref().map(|(paths, cut)| Files {
                    paths: paths.clone(),
                    cut: *cut,
                    sequence: memory.sequence,
                }))
            }
            Self::System(owner) => {
                let files = system::read_files(*owner).map_err(|e| e.to_string())?;
                Ok(files.map(|files| Files {
                    cut: files.effect == DropEffect::Move,
                    paths: files.paths,
                    sequence: files.sequence,
                }))
            }
        }
    }

    /// After pasting a cut: the files are no longer where the clipboard says.
    pub fn clear_if_unchanged(&self, sequence: u32) -> Result<(), String> {
        match self {
            Self::Memory(memory) => {
                let mut memory = lock(memory);
                if memory.sequence == sequence {
                    memory.files = None;
                    memory.sequence += 1;
                }
                Ok(())
            }
            Self::System(owner) => system::clear_if_unchanged(*owner, sequence)
                .map(drop)
                .map_err(|e| e.to_string()),
        }
    }

    /// Something that is not a file was copied. The system clipboard notices by itself.
    pub fn replaced_by_text(&self) {
        if let Self::Memory(memory) = self {
            let mut memory = lock(memory);
            memory.files = None;
            memory.sequence += 1;
        }
    }
}
