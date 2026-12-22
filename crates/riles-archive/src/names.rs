//! Extension based rules: which files are archives and how outputs are named.

use std::path::{Path, PathBuf};

/// Archive formats that can be listed and extracted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// Also jar, msix, appx, msixbundle, appxbundle, mcpack, mcworld and mrpack.
    Zip,
    SevenZip,
    Tar,
    TarGz,
    /// A single gzip compressed file.
    Gz,
}

const ZIP_EXTENSIONS: [&str; 9] = [
    "zip",
    "msix",
    "appx",
    "msixbundle",
    "appxbundle",
    "mcpack",
    "mcworld",
    "mrpack",
    "jar",
];

fn extension(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

impl Format {
    /// Detects the format from the file name.
    pub fn from_path(path: &Path) -> Option<Self> {
        let name = path.file_name()?.to_string_lossy().to_ascii_lowercase();
        if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
            return Some(Self::TarGz);
        }
        match extension(path).as_str() {
            "7z" => Some(Self::SevenZip),
            "tar" => Some(Self::Tar),
            "gz" => Some(Self::Gz),
            other if ZIP_EXTENSIONS.contains(&other) => Some(Self::Zip),
            _ => None,
        }
    }
}

/// Whether the file name is one of a supported archive (rar and lzh are not supported).
pub fn is_archive_path(path: &Path) -> bool {
    Format::from_path(path).is_some()
}

/// Whether "extract" applies to a selection: not empty and every item an archive file.
pub fn can_decompress<P: AsRef<Path>>(items: &[P]) -> bool {
    !items.is_empty()
        && items
            .iter()
            .all(|p| is_archive_path(p.as_ref()) && !p.as_ref().is_dir())
}

/// Whether "compress" applies to a selection: anything but a single archive.
pub fn can_compress<P: AsRef<Path>>(items: &[P]) -> bool {
    !can_decompress(items) || items.len() > 1
}

/// Default archive name (without extension): the item's own name for a single item,
/// otherwise the name of the folder holding the items.
pub fn archive_name_for<P: AsRef<Path>>(items: &[P]) -> String {
    let path: Option<&Path> = match items {
        [] => None,
        [single] => Some(single.as_ref()),
        [first, ..] => first.as_ref().parent(),
    };
    path.and_then(Path::file_name)
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Folder name used by "extract to child folder": the archive name without its extension.
pub fn child_folder_name(archive: &Path) -> String {
    let stem = archive
        .file_stem()
        .map(PathBuf::from)
        .unwrap_or_else(|| "archive".into());
    // "name.tar.gz" becomes "name".
    let stem = if Format::from_path(archive) == Some(Format::TarGz) && extension(&stem) == "tar" {
        PathBuf::from(stem.file_stem().unwrap_or_default())
    } else {
        stem
    };
    stem.to_string_lossy().into_owned()
}
