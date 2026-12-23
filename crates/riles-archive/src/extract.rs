//! Extraction, including the "extract here" commands.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use flate2::read::MultiGzDecoder;
use sevenz_rust2::ArchiveReader;

use crate::read::{self, Scanned};
use crate::{
    CancelToken, Error, Format, Progress, Result, Tracker, child_folder_name, has_single_root,
    numbered, safety,
};

/// What to do when a file to extract already exists. Nothing is ever overwritten.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Conflict {
    /// Write next to it as "name (2).ext".
    #[default]
    Rename,
    Skip,
    Fail,
}

#[derive(Debug, Clone, Default)]
pub struct ExtractOptions {
    pub password: Option<String>,
    /// Encoding label (for example "shift_jis") for legacy zip names.
    pub encoding: Option<String>,
    pub conflict: Conflict,
}

#[derive(Debug, Default)]
pub struct ExtractReport {
    /// The folder extracted into.
    pub destination: PathBuf,
    /// Files written.
    pub files: Vec<PathBuf>,
    /// Entries not written: links, and existing files with `Conflict::Skip`.
    pub skipped: Vec<String>,
}

/// Maps an entry name to the path to write below the destination; `None` leaves it out.
pub(crate) type Select<'a> = &'a dyn Fn(&str) -> Option<String>;

struct Sink<'a, 'b> {
    select: Select<'a>,
    conflict: Conflict,
    report: ExtractReport,
    tracker: &'a mut Tracker<'b>,
}

impl Sink<'_, '_> {
    fn wants(&self, name: &str) -> bool {
        (self.select)(name).is_some()
    }

    /// Safe on-disk location of an entry, or `None` for the destination itself.
    fn locate(&self, name: &str) -> Result<Option<PathBuf>> {
        let Some(target) = (self.select)(name) else {
            return Ok(None);
        };
        let relative = safety::relative_path(&target)?;
        if relative.as_os_str().is_empty() {
            return Ok(None);
        }
        safety::check_no_links(&self.report.destination, &relative, name)?;
        Ok(Some(self.report.destination.join(relative)))
    }

    fn directory(&mut self, name: &str) -> Result<()> {
        self.tracker.cancel.check()?;
        if let Some(path) = self.locate(name)? {
            fs::create_dir_all(path)?;
        }
        Ok(())
    }

    fn skip(&mut self, name: &str) {
        self.report.skipped.push(name.to_owned());
    }

    /// Creates a new file for the entry; `None` when it is to be skipped.
    fn create(&mut self, path: &Path, name: &str) -> Result<Option<(PathBuf, File)>> {
        let parent = path.parent().unwrap_or(&self.report.destination);
        fs::create_dir_all(parent)?;
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let extension = path
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy()))
            .unwrap_or_default();
        for index in 1.. {
            let candidate = numbered(parent, &stem, &extension, index);
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
            {
                Ok(file) => return Ok(Some((candidate, file))),
                Err(_) if candidate.symlink_metadata().is_ok() => match self.conflict {
                    Conflict::Rename => continue,
                    Conflict::Skip => {
                        self.skip(name);
                        return Ok(None);
                    }
                    Conflict::Fail => return Err(Error::Exists(candidate)),
                },
                Err(e) => return Err(e.into()),
            }
        }
        unreachable!("an unused number always exists")
    }

    fn file(
        &mut self,
        name: &str,
        data: &mut dyn Read,
        modified: Option<SystemTime>,
    ) -> Result<()> {
        self.tracker.start_item(name)?;
        let path = self
            .locate(name)?
            .ok_or_else(|| Error::Invalid(format!("entry '{name}' has no file name")))?;
        if let Some((path, mut file)) = self.create(&path, name)? {
            if let Err(error) = copy(data, &mut file, self.tracker) {
                drop(file);
                // Only the half written file this call created.
                let _ = fs::remove_file(&path);
                return Err(error);
            }
            if let Some(time) = modified {
                // Best effort, like the timestamps of any copy.
                let _ = file.set_modified(time);
            }
            self.report.files.push(path);
        }
        self.tracker.finish_item();
        Ok(())
    }
}

fn copy(from: &mut dyn Read, to: &mut File, tracker: &mut Tracker) -> Result<()> {
    let mut buffer = vec![0; 128 * 1024];
    loop {
        tracker.cancel.check()?;
        match from.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(n) => {
                to.write_all(&buffer[..n])?;
                tracker.add_bytes(n as u64);
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e.into()),
        }
    }
}

/// A read failure on encrypted data almost always means a wrong password.
fn blame_password(error: Error, encrypted: bool) -> Error {
    match error {
        Error::Io(e)
            if encrypted
                && matches!(
                    e.kind(),
                    io::ErrorKind::InvalidData
                        | io::ErrorKind::InvalidInput
                        | io::ErrorKind::UnexpectedEof
                        | io::ErrorKind::Other
                ) =>
        {
            Error::WrongPassword
        }
        Error::Invalid(_) if encrypted => Error::WrongPassword,
        other => other,
    }
}

/// Extracts `archive` into the folder `destination`, creating it if needed.
///
/// Every entry is validated before the first byte is written. On failure or cancellation,
/// files already extracted completely are kept.
pub fn extract(
    archive: &Path,
    destination: &Path,
    options: &ExtractOptions,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(&Progress),
) -> Result<ExtractReport> {
    let all = |name: &str| Some(name.to_owned());
    extract_selected(archive, destination, options, cancel, progress, &all)
}

pub(crate) fn extract_selected(
    archive: &Path,
    destination: &Path,
    options: &ExtractOptions,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(&Progress),
    select: Select,
) -> Result<ExtractReport> {
    cancel.check()?;
    let format = read::format_of(archive)?;
    let encoding = read::encoding_of(options.encoding.as_deref())?;
    let password = options.password.as_deref();
    let scanned = read::scan(archive, password, encoding)?;
    validate(&scanned, destination, select)?;

    let chosen = || scanned.iter().filter(|s| select(&s.entry.name).is_some());
    let encrypted = chosen().any(|s| s.entry.encrypted);
    if encrypted && password.is_none() {
        return Err(Error::PasswordRequired);
    }

    fs::create_dir_all(destination)?;
    let mut tracker = Tracker::new(cancel, progress);
    for s in chosen() {
        if !s.entry.is_dir && !s.entry.is_link {
            tracker.state.total_items += 1;
            tracker.state.total_bytes += s.entry.size;
        }
    }
    tracker.report();
    let mut sink = Sink {
        select,
        conflict: options.conflict,
        report: ExtractReport {
            destination: destination.to_path_buf(),
            ..Default::default()
        },
        tracker: &mut tracker,
    };

    match format {
        Format::Zip => extract_zip(archive, &scanned, password, &mut sink),
        Format::SevenZip => extract_seven(archive, password, &mut sink),
        Format::Tar | Format::TarGz => extract_tar(archive, format, &mut sink),
        Format::Gz => File::open(archive).map_err(Error::from).and_then(|file| {
            let mut data = MultiGzDecoder::new(BufReader::new(file));
            sink.file(&scanned[0].entry.name, &mut data, scanned[0].entry.modified)
        }),
    }
    .map_err(|e| blame_password(e, encrypted))?;

    Ok(sink.report)
}

fn validate(scanned: &[Scanned], destination: &Path, select: Select) -> Result<()> {
    for s in scanned {
        let Some(target) = select(&s.entry.name) else {
            continue;
        };
        // The name as stored must be safe, and so must the path it is written to.
        safety::relative_path(&s.entry.name)?;
        let relative = safety::relative_path(&target)?;
        safety::check_no_links(destination, &relative, &s.entry.name)?;
        if let Some((target, from_root)) = &s.link {
            safety::check_link_target(&s.entry.name, target, *from_root)?;
        }
    }
    Ok(())
}

fn extract_zip(
    archive: &Path,
    scanned: &[Scanned],
    password: Option<&str>,
    sink: &mut Sink,
) -> Result<()> {
    let mut zip = zip::ZipArchive::new(BufReader::new(File::open(archive)?))?;
    for (index, Scanned { entry, .. }) in scanned.iter().enumerate() {
        if !sink.wants(&entry.name) {
            continue;
        }
        if entry.is_link {
            sink.skip(&entry.name);
        } else if entry.is_dir {
            sink.directory(&entry.name)?;
        } else {
            let mut data = match password {
                Some(p) if entry.encrypted => zip.by_index_decrypt(index, p.as_bytes())?,
                _ => zip.by_index(index)?,
            };
            sink.file(&entry.name, &mut data, entry.modified)?;
        }
    }
    Ok(())
}

fn extract_seven(archive: &Path, password: Option<&str>, sink: &mut Sink) -> Result<()> {
    let mut reader = ArchiveReader::open(archive, read::password_of(password))?;
    let mut failure = None;
    let result = reader.for_each_entries(|entry, data| {
        // Data left unread is drained by the reader, which keeps solid blocks in step.
        let done = if entry.is_anti_item || !sink.wants(&entry.name) {
            sink.tracker.cancel.check()
        } else if read::seven_is_link(entry) {
            sink.skip(&entry.name);
            Ok(())
        } else if entry.is_directory {
            sink.directory(&entry.name)
        } else {
            let modified = entry
                .has_last_modified_date
                .then(|| u64::from(entry.last_modified_date))
                .and_then(read::nt_time);
            sink.file(&entry.name, data, modified)
        };
        match done {
            Ok(()) => Ok(true),
            Err(e) => {
                // `false` only skips a block; an error is what stops the whole walk.
                failure = Some(e);
                Err(sevenz_rust2::Error::FileNotFound)
            }
        }
    });
    match failure {
        Some(e) => Err(e),
        None => Ok(result?),
    }
}

fn extract_tar(archive: &Path, format: Format, sink: &mut Sink) -> Result<()> {
    for item in read::open_tar(archive, format)?.entries()? {
        let mut item = item?;
        let kind = item.header().entry_type();
        let name = String::from_utf8_lossy(&item.path_bytes()).into_owned();
        if !sink.wants(&name) {
            sink.tracker.cancel.check()?;
        } else if kind.is_symlink() || kind.is_hard_link() {
            sink.skip(&name);
        } else if kind.is_dir() {
            sink.directory(&name)?;
        } else if kind.is_file() || kind.is_gnu_sparse() {
            let modified = item.header().mtime().ok().and_then(|s| {
                SystemTime::UNIX_EPOCH.checked_add(std::time::Duration::from_secs(s))
            });
            sink.file(&name, &mut item, modified)?;
        }
    }
    Ok(())
}

/// The three "extract here" commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtractHere {
    /// Straight into the current folder.
    Here,
    /// Into the current folder if the archive has a single top level item,
    /// otherwise into a new folder named after the archive.
    Smart,
    /// Always into a new folder named after the archive.
    ChildFolder,
}

/// Removes `folder` and the folders inside it that hold no files, such as what a failed
/// extraction leaves behind. Anything that is not an empty folder stays.
pub fn remove_empty_folders(folder: &Path) {
    if let Ok(entries) = fs::read_dir(folder) {
        for entry in entries.flatten() {
            // `file_type` does not follow links, so this never leaves `folder`.
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                remove_empty_folders(&entry.path());
            }
        }
    }
    // Fails, as intended, on a folder that still holds something.
    let _ = fs::remove_dir(folder);
}

/// Creates a new folder `parent/name`, or `parent/name (2)` and so on.
pub fn unique_dir(parent: &Path, name: &str) -> Result<PathBuf> {
    for index in 1.. {
        let candidate = numbered(parent, name, "", index);
        match fs::create_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(_) if candidate.symlink_metadata().is_ok() => {}
            Err(e) => return Err(e.into()),
        }
    }
    unreachable!("an unused number always exists")
}

/// Where "extract here" in `mode` puts the files, without creating anything:
/// `None` means a new child folder named after the archive.
pub fn here_destination(
    archive: &Path,
    current_folder: &Path,
    mode: ExtractHere,
    password: Option<&str>,
) -> Option<PathBuf> {
    let new_folder = match mode {
        ExtractHere::Here => false,
        ExtractHere::ChildFolder => true,
        // An archive that cannot be listed is treated as having several items.
        ExtractHere::Smart => {
            !crate::list(archive, password, None).is_ok_and(|e| has_single_root(&e))
        }
    };
    (!new_folder).then(|| current_folder.to_path_buf())
}

/// Extracts one archive into `current_folder` following `mode`.
pub fn extract_here(
    archive: &Path,
    current_folder: &Path,
    mode: ExtractHere,
    options: &ExtractOptions,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(&Progress),
) -> Result<ExtractReport> {
    let password = options.password.as_deref();
    let existing = here_destination(archive, current_folder, mode, password);
    let created = existing.is_none();
    let destination = match existing {
        Some(folder) => folder,
        None => unique_dir(current_folder, &child_folder_name(archive))?,
    };
    let result = extract(archive, &destination, options, cancel, progress);
    if result.is_err() && created {
        // Removes the new folder only if nothing was extracted into it.
        remove_empty_folders(&destination);
    }
    result
}
