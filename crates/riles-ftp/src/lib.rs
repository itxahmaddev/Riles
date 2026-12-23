//! FTP and FTPS for Riles: list, download, upload, create folder, rename, move and delete,
//! with progress and cancellation, anonymous and password logins.
//!
//! Guarantees:
//! - passwords are never logged, written to disk, put in error messages or shown by `Debug`;
//! - TLS certificates are always verified, and an `ftps://` address never falls back to plain FTP;
//! - no operation replaces an existing local or remote item. FTP has no "create only if new"
//!   command, so for remote items this is a check just before writing: another client creating
//!   the same name in between is not detected;
//! - names sent by a server never lead outside the local folder being written to.

mod client;
mod conn;
mod listing;
mod names;
mod url;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

pub use client::{FtpClient, TransferReport};
pub use listing::{EntryKind, RemoteEntry};
pub use url::{FtpUrl, Security, is_ftp_path};

/// Result type of this crate.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Why an FTP operation failed.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the operation was cancelled")]
    Cancelled,
    /// The text never repeats the address, which may hold a password.
    #[error("invalid FTP address: {0}")]
    InvalidAddress(&'static str),
    #[error("invalid remote path: {0}")]
    InvalidPath(String),
    #[error("the server rejected the user name or password")]
    LoginFailed,
    #[error("secure connection failed: {0}")]
    Tls(String),
    #[error("the server replied {code}: {message}")]
    Server { code: u16, message: String },
    #[error("unexpected reply from the server: {0}")]
    Protocol(&'static str),
    #[error("already exists: {0}")]
    Exists(String),
    #[error("not found: {0}")]
    NotFound(String),
    /// A name that cannot be used safely.
    #[error("unsafe name: {0:?}")]
    UnsafeName(String),
    #[error(transparent)]
    Io(std::io::Error),
}

/// Login data, held in memory only.
#[derive(Clone, PartialEq, Eq)]
pub struct Credentials {
    user: String,
    password: String,
}

impl Credentials {
    pub fn new(user: impl Into<String>, password: impl Into<String>) -> Self {
        Self {
            user: user.into(),
            password: password.into(),
        }
    }

    pub fn anonymous() -> Self {
        Self::new("anonymous", "anonymous")
    }

    pub fn user(&self) -> &str {
        &self.user
    }

    pub(crate) fn password(&self) -> &str {
        &self.password
    }
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials")
            .field("user", &self.user)
            .field("password", &"<hidden>")
            .finish()
    }
}

/// Logins remembered per server for as long as the program runs.
#[derive(Debug, Default)]
pub struct CredentialStore(Mutex<HashMap<(String, u16), Credentials>>);

impl CredentialStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn map(&self) -> std::sync::MutexGuard<'_, HashMap<(String, u16), Credentials>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn key(url: &FtpUrl) -> (String, u16) {
        (url.host.to_ascii_lowercase(), url.port)
    }

    pub fn set(&self, url: &FtpUrl, credentials: Credentials) {
        self.map().insert(Self::key(url), credentials);
    }

    /// The remembered login of the server, or the anonymous one.
    pub fn get(&self, url: &FtpUrl) -> Credentials {
        self.map()
            .get(&Self::key(url))
            .cloned()
            .unwrap_or_else(Credentials::anonymous)
    }

    pub fn remove(&self, url: &FtpUrl) {
        self.map().remove(&Self::key(url));
    }
}

#[derive(Debug, Clone)]
pub struct ConnectOptions {
    /// Longest wait for the server to connect, answer or accept data.
    pub timeout: Duration,
    /// DER certificates to trust in addition to those of the system.
    pub extra_roots: Vec<Vec<u8>>,
}

impl Default for ConnectOptions {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(20),
            extra_roots: Vec::new(),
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

/// What to do when the name of a transferred item is taken. Nothing is ever replaced.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Conflict {
    /// Use "name (2).ext".
    #[default]
    Rename,
    Skip,
    Fail,
}

/// Snapshot passed to the progress callback.
#[derive(Debug, Clone, Default)]
pub struct Progress {
    pub processed_bytes: u64,
    pub total_bytes: u64,
    /// Files done.
    pub processed_items: u64,
    pub total_items: u64,
    /// Item currently being transferred.
    pub current: String,
}
