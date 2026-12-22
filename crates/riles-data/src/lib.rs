//! Riles user data: file tags, pinned folders, recent items, per-folder layout
//! preferences and undo/redo history.
//!
//! Everything is stored as JSON inside one [`Store`] folder (`%APPDATA%\Riles`
//! by default). Each type loads on `open` and saves on every change.
#![cfg(windows)]

mod fsx;
pub mod history;
pub mod layout;
mod paths;
pub mod pinned;
pub mod recent;
mod store;
pub mod tags;

pub use fsx::{FileId, file_id};
pub use store::Store;
