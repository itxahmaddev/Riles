//! Archive features of Riles: list, compress (zip, 7z), extract (zip, 7z, tar, tar.gz, gz),
//! passwords, progress, cancellation, "extract here", browsing folders inside an archive and
//! extracting selected entries.
//!
//! Guarantees for every operation:
//! - an existing file is never overwritten or deleted;
//! - entries that would land outside the destination (`..`, absolute paths, drive letters,
//!   existing links inside the destination) are rejected before anything is written;
//! - links stored in an archive are never created; one that escapes the destination is an error.

mod browse;
mod compress;
mod extract;
mod names;
mod read;
mod safety;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub use browse::{Child, extract_entries, list_folder};
pub use compress::{
    CompressOptions, CompressReport, Level, Unreadable, WriteFormat, compress, find_unreadable,
    is_compression_in_progress,
};
pub use extract::{
    Conflict, ExtractHere, ExtractOptions, ExtractReport, extract, extract_here, here_destination,
    remove_empty_folders, unique_dir,
};
pub use names::{
    Format, archive_name_for, can_compress, can_decompress, child_folder_name, is_archive_path,
};
pub use read::{Entry, detect_encoding, has_single_root, is_encrypted, list, needs_encoding};

/// Result type of this crate.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Why an archive operation failed.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the operation was cancelled")]
    Cancelled,
    #[error("the archive needs a password")]
    PasswordRequired,
    #[error("wrong password, or the archive is damaged")]
    WrongPassword,
    #[error("unsupported archive format: {0}")]
    Unsupported(PathBuf),
    /// Path traversal, an escaping link, or a link already present inside the destination.
    #[error("unsafe archive entry '{entry}': {reason}")]
    Unsafe { entry: String, reason: &'static str },
    #[error("already exists: {0}")]
    Exists(PathBuf),
    #[error("cannot read: {0}")]
    Unreadable(PathBuf),
    #[error("unknown text encoding: {0}")]
    UnknownEncoding(String),
    #[error("invalid archive: {0}")]
    Invalid(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl From<zip::result::ZipError> for Error {
    fn from(error: zip::result::ZipError) -> Self {
        use zip::result::ZipError;
        match error {
            ZipError::Io(io) => Self::Io(io),
            ZipError::InvalidPassword => Self::WrongPassword,
            other => Self::Invalid(other.to_string()),
        }
    }
}

impl From<sevenz_rust2::Error> for Error {
    fn from(error: sevenz_rust2::Error) -> Self {
        use sevenz_rust2::Error as Seven;
        match error {
            Seven::PasswordRequired => Self::PasswordRequired,
            Seven::MaybeBadPassword(_) => Self::WrongPassword,
            other => Self::Invalid(other.to_string()),
        }
    }
}

/// Shared cancellation flag; clones refer to the same flag.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    pub(crate) fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }
}

/// Snapshot passed to the progress callback.
#[derive(Debug, Clone, Default)]
pub struct Progress {
    pub processed_bytes: u64,
    /// Uncompressed size of the whole operation; 0 when the format does not store it (gz).
    pub total_bytes: u64,
    pub processed_items: u64,
    pub total_items: u64,
    /// Entry currently being processed.
    pub current: String,
}

pub(crate) struct Tracker<'a> {
    pub state: Progress,
    pub cancel: &'a CancelToken,
    callback: &'a mut dyn FnMut(&Progress),
}

impl<'a> Tracker<'a> {
    pub fn new(cancel: &'a CancelToken, callback: &'a mut dyn FnMut(&Progress)) -> Self {
        Self {
            state: Progress::default(),
            cancel,
            callback,
        }
    }

    pub fn report(&mut self) {
        (self.callback)(&self.state);
    }

    pub fn start_item(&mut self, name: &str) -> Result<()> {
        self.cancel.check()?;
        self.state.current = name.to_owned();
        self.report();
        Ok(())
    }

    pub fn finish_item(&mut self) {
        self.state.processed_items += 1;
        self.report();
    }

    pub fn add_bytes(&mut self, count: u64) {
        self.state.processed_bytes += count;
        self.report();
    }
}

/// `directory/stem.ext`, then `directory/stem (2).ext` and so on.
pub(crate) fn numbered(directory: &Path, stem: &str, extension: &str, index: u32) -> PathBuf {
    if index < 2 {
        directory.join(format!("{stem}{extension}"))
    } else {
        directory.join(format!("{stem} ({index}){extension}"))
    }
}
