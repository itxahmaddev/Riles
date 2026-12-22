use std::cmp::Ordering;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub is_hidden: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortKey {
    Name,
    Modified,
    Kind,
    Size,
}

/// One item by itself, or `None` if it cannot be read.
pub fn entry(path: &Path) -> Option<Entry> {
    let meta = fs::symlink_metadata(path).ok()?;
    let name = path.file_name()?.to_string_lossy().into_owned();
    Some(Entry {
        is_hidden: is_hidden(&name, &meta),
        path: path.to_path_buf(),
        is_dir: is_dir(&meta),
        size: if meta.is_dir() { 0 } else { meta.len() },
        modified: meta.modified().ok(),
        name,
    })
}

impl Entry {
    pub(crate) fn from_dir_entry(item: &fs::DirEntry) -> Option<Self> {
        // On Windows this comes from the directory listing itself, with no extra disk query.
        let meta = item.metadata().ok()?;
        let name = item.file_name().to_string_lossy().into_owned();
        Some(Self {
            is_hidden: is_hidden(&name, &meta),
            path: item.path(),
            is_dir: is_dir(&meta),
            size: if meta.is_dir() { 0 } else { meta.len() },
            modified: meta.modified().ok(),
            name,
        })
    }

    pub fn extension(&self) -> &str {
        if self.is_dir {
            return "";
        }
        self.path.extension().and_then(|e| e.to_str()).unwrap_or("")
    }
}

#[cfg(windows)]
fn is_hidden(_name: &str, meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
    meta.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0
}

#[cfg(not(windows))]
fn is_hidden(name: &str, _meta: &fs::Metadata) -> bool {
    name.starts_with('.')
}

/// Junctions and folder links should open like folders.
#[cfg(windows)]
fn is_dir(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
    meta.file_attributes() & FILE_ATTRIBUTE_DIRECTORY != 0
}

#[cfg(not(windows))]
fn is_dir(meta: &fs::Metadata) -> bool {
    meta.is_dir()
}

/// Lists one folder. Items that cannot be read are skipped.
pub fn list_dir(path: &Path) -> io::Result<Vec<Entry>> {
    Ok(fs::read_dir(path)?
        .filter_map(|item| Entry::from_dir_entry(&item.ok()?))
        .collect())
}

/// Case-insensitive comparison where "file2" sorts before "file10".
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a_chars, mut b_chars) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a_chars.peek().copied(), b_chars.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let left = take_number(&mut a_chars);
                let right = take_number(&mut b_chars);
                let order = left.len().cmp(&right.len()).then_with(|| left.cmp(&right));
                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(x), Some(y)) => {
                let order = x.to_lowercase().cmp(y.to_lowercase());
                if order != Ordering::Equal {
                    return order;
                }
                a_chars.next();
                b_chars.next();
            }
        }
    }
}

/// Reads a run of digits without leading zeros.
fn take_number(chars: &mut std::iter::Peekable<std::str::Chars>) -> String {
    let mut digits = String::new();
    while let Some(c) = chars.next_if(char::is_ascii_digit) {
        if !(digits.is_empty() && c == '0') {
            digits.push(c);
        }
    }
    digits
}

/// Sorts in place. Folders always come first.
pub fn sort_entries(entries: &mut [Entry], key: SortKey, ascending: bool) {
    entries.sort_by(|a, b| {
        b.is_dir.cmp(&a.is_dir).then_with(|| {
            let order = match key {
                SortKey::Name => Ordering::Equal,
                SortKey::Modified => a.modified.cmp(&b.modified),
                SortKey::Kind => natural_cmp(a.extension(), b.extension()),
                SortKey::Size => a.size.cmp(&b.size),
            }
            .then_with(|| natural_cmp(&a.name, &b.name));
            if ascending { order } else { order.reverse() }
        })
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_sort_by_value() {
        let mut names = vec!["file10", "File2", "file1", "a"];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(names, ["a", "file1", "File2", "file10"]);
    }

    #[test]
    fn folders_stay_first_when_descending() {
        let entry = |name: &str, is_dir| Entry {
            name: name.into(),
            path: name.into(),
            is_dir,
            is_hidden: false,
            size: 0,
            modified: None,
        };
        let mut entries = vec![entry("z.txt", false), entry("a", true)];
        sort_entries(&mut entries, SortKey::Name, false);
        assert!(entries[0].is_dir);
    }
}
