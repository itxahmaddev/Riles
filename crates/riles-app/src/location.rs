//! Folders that are not on a disk: FTP servers and the insides of zip and 7z archives.
//! Both are written as paths, so panes, tabs and history hold them like any other folder.
//!
//! An FTP folder is its address without a login, `ftp://host/folder`. A folder of an
//! archive is `C:\a.zip|/folder`; `|` cannot be part of a Windows file name.

use riles_ftp::FtpUrl;
use std::path::{Path, PathBuf};

const INSIDE: char = '|';

pub fn is_ftp(path: &Path) -> bool {
    path.to_str().is_some_and(riles_ftp::is_ftp_path)
}

/// The archive file and the `/` separated folder in it.
pub fn in_archive(path: &Path) -> Option<(PathBuf, String)> {
    if is_ftp(path) {
        return None;
    }
    let (archive, inner) = path.to_str()?.split_once(INSIDE)?;
    let parts: Vec<&str> = inner
        .split(['/', '\\'])
        .filter(|part| !part.is_empty())
        .collect();
    Some((PathBuf::from(archive), parts.join("/")))
}

/// Whether the path is on a server or in an archive, so the file system must not be asked.
pub fn is_remote(path: &Path) -> bool {
    is_ftp(path) || in_archive(path).is_some()
}

pub fn archive_folder(archive: &Path, inner: &str) -> PathBuf {
    let slash = if inner.is_empty() { "" } else { "/" };
    PathBuf::from(format!("{}{INSIDE}{slash}{inner}", archive.display()))
}

/// Whether opening the file shows its content as a folder.
pub fn is_browsable(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("zip") || e.eq_ignore_ascii_case("7z"))
}

fn url(path: &Path) -> Option<FtpUrl> {
    FtpUrl::parse(path.to_str()?).ok().map(|(url, _)| url)
}

/// The item called `name` in a server or archive folder.
pub fn child(folder: &Path, name: &str) -> PathBuf {
    match in_archive(folder) {
        Some((archive, inner)) if inner.is_empty() => archive_folder(&archive, name),
        Some((archive, inner)) => archive_folder(&archive, &format!("{inner}/{name}")),
        None => {
            let folder = folder.to_string_lossy();
            PathBuf::from(format!("{}/{name}", folder.trim_end_matches('/')))
        }
    }
}

/// The folder above, or `None` for the root of a server.
pub fn parent(path: &Path) -> Option<PathBuf> {
    if let Some((archive, inner)) = in_archive(path) {
        return match inner.rsplit_once('/') {
            _ if inner.is_empty() => archive.parent().map(Path::to_path_buf),
            Some((above, _)) => Some(archive_folder(&archive, above)),
            None => Some(archive_folder(&archive, "")),
        };
    }
    if is_ftp(path) {
        let mut url = url(path)?;
        if url.path == "/" {
            return None;
        }
        let end = url.path.rfind('/').unwrap_or(0).max(1);
        url.path.truncate(end);
        return Some(PathBuf::from(url.to_string()));
    }
    path.parent().map(Path::to_path_buf)
}

/// The name on tabs and breadcrumbs.
pub fn name(path: &Path) -> String {
    let last = |path: &Path| {
        path.file_name().map_or_else(
            || path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        )
    };
    if let Some((archive, inner)) = in_archive(path) {
        return match inner.rsplit('/').next() {
            Some(name) if !name.is_empty() => name.to_owned(),
            _ => last(&archive),
        };
    }
    match url(path) {
        Some(url) if url.path == "/" => url.host,
        Some(url) => url.path.rsplit('/').next().unwrap_or_default().to_owned(),
        None => last(path),
    }
}

/// The path as shown and as typed.
pub fn display(path: &Path) -> String {
    match in_archive(path) {
        Some((archive, inner)) if inner.is_empty() => archive.display().to_string(),
        Some((archive, inner)) => format!("{}\\{}", archive.display(), inner.replace('/', "\\")),
        None => path.display().to_string(),
    }
}

/// The folders leading to `path`, outermost first, including itself.
pub fn ancestors(path: &Path) -> Vec<PathBuf> {
    let mut folders = vec![path.to_path_buf()];
    while let Some(above) = folders.last().and_then(|folder| parent(folder)) {
        if above.as_os_str().is_empty() {
            break;
        }
        folders.push(above);
    }
    folders.reverse();
    folders
}

/// Turns a typed file system path into the folder to show, looking inside archives.
/// Reads the disk. `Err` is a file to open with its app.
pub fn resolve(path: PathBuf) -> Result<PathBuf, PathBuf> {
    if path.is_dir() {
        return Ok(path);
    }
    if path.is_file() {
        return if is_browsable(&path) {
            Ok(archive_folder(&path, ""))
        } else {
            Err(path)
        };
    }
    // A folder inside an archive, typed as if the archive were a folder.
    let inside = path
        .ancestors()
        .skip(1)
        .find(|above| is_browsable(above) && above.is_file())
        .and_then(|archive| {
            let inner = path
                .strip_prefix(archive)
                .ok()?
                .to_str()?
                .replace('\\', "/");
            Some(archive_folder(archive, &inner))
        });
    Ok(inside.unwrap_or(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_folders() {
        let folder = Path::new("ftp://host/a/b");
        assert_eq!(child(folder, "c d"), Path::new("ftp://host/a/b/c d"));
        assert_eq!(parent(folder), Some("ftp://host/a".into()));
        assert_eq!(
            parent(Path::new("ftp://host/a")),
            Some("ftp://host/".into())
        );
        assert_eq!(parent(Path::new("ftp://host/")), None);
        assert_eq!(name(Path::new("ftp://host/")), "host");
        assert_eq!(name(folder), "b");
        assert_eq!(ancestors(folder).len(), 3);
    }

    #[test]
    fn archive_folders() {
        let root = archive_folder(Path::new(r"C:\x\a.zip"), "");
        let deep = child(&child(&root, "sub"), "f.txt");
        assert_eq!(
            in_archive(&deep),
            Some((r"C:\x\a.zip".into(), "sub/f.txt".into()))
        );
        assert_eq!(display(&deep), r"C:\x\a.zip\sub\f.txt");
        assert_eq!(parent(&parent(&deep).unwrap()), Some(root.clone()));
        assert_eq!(parent(&root), Some(r"C:\x".into()));
        assert_eq!(name(&root), "a.zip");
        assert!(is_remote(&deep) && !is_remote(Path::new(r"C:\x\a.zip")));
    }
}
