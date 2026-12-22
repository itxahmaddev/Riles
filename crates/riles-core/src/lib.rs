//! Riles engine: folder listing, sorting, search and file operations. No UI code.

mod list;
mod ops;
mod search;

pub use list::{Entry, SortKey, entry, list_dir, natural_cmp, sort_entries};
pub use ops::{copy_into, create_folder, move_into, rename, trash_items};
pub use search::search;
