//! Creating zip and 7z archives.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use chrono::{DateTime, Datelike, Local, Timelike};
use sevenz_rust2::encoder_options::{AesEncoderOptions, EncoderOptions, Lzma2Options};
use sevenz_rust2::{ArchiveEntry, ArchiveWriter, EncoderConfiguration, EncoderMethod, Password};
use zip::write::SimpleFileOptions;
use zip::{AesMode, CompressionMethod, ZipWriter};

use crate::{CancelToken, Error, Progress, Result, Tracker, numbered};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum WriteFormat {
    #[default]
    Zip,
    SevenZip,
}

impl WriteFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Zip => ".zip",
            Self::SevenZip => ".7z",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Level {
    None,
    Fast,
    Low,
    #[default]
    Normal,
    High,
    Ultra,
}

impl Level {
    fn number(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Fast => 1,
            Self::Low => 3,
            Self::Normal => 5,
            Self::High => 7,
            Self::Ultra => 9,
        }
    }
}

/// What to do with items that cannot be read (locked files, links, denied folders).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Unreadable {
    #[default]
    Fail,
    /// Leave them out and list them in the report.
    Skip,
}

#[derive(Debug, Clone, Default)]
pub struct CompressOptions {
    pub format: WriteFormat,
    pub level: Level,
    /// Zip uses AES-256; 7z uses AES-256 and also hides the file names.
    pub password: Option<String>,
    pub unreadable: Unreadable,
    /// 7z only: LZMA2 dictionary size in bytes, `None` for automatic.
    pub dictionary_size: Option<u32>,
    /// 7z only: LZMA2 word size (8 to 273), `None` for automatic.
    pub word_size: Option<u32>,
    /// 7z only: 0 or 1 compresses on the calling thread.
    pub threads: u32,
}

#[derive(Debug)]
pub struct CompressReport {
    /// The archive created; numbered if the requested name was taken.
    pub archive: PathBuf,
    pub skipped: Vec<PathBuf>,
}

struct Item {
    path: PathBuf,
    name: String,
    is_dir: bool,
    size: u64,
}

fn join(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_owned()
    } else {
        format!("{prefix}/{name}")
    }
}

/// Collects a folder's content; links are not followed.
fn walk(
    folder: &Path,
    prefix: &str,
    cancel: &CancelToken,
    items: &mut Vec<Item>,
    skipped: &mut Vec<PathBuf>,
) -> Result<()> {
    cancel.check()?;
    let children = fs::read_dir(folder).and_then(|d| d.collect::<io::Result<Vec<_>>>());
    let Ok(mut children) = children else {
        skipped.push(folder.to_path_buf());
        return Ok(());
    };
    children.sort_by_key(fs::DirEntry::file_name);
    for child in children {
        add(
            &child.path(),
            join(prefix, &child.file_name().to_string_lossy()),
            cancel,
            items,
            skipped,
        )?;
    }
    Ok(())
}

fn add(
    path: &Path,
    name: String,
    cancel: &CancelToken,
    items: &mut Vec<Item>,
    skipped: &mut Vec<PathBuf>,
) -> Result<()> {
    let meta = path.symlink_metadata();
    match meta {
        Ok(meta) if meta.is_dir() => {
            items.push(Item {
                path: path.to_path_buf(),
                name: name.clone(),
                is_dir: true,
                size: 0,
            });
            walk(path, &name, cancel, items, skipped)?;
        }
        Ok(meta) if meta.is_file() && File::open(path).is_ok() => items.push(Item {
            path: path.to_path_buf(),
            name,
            is_dir: false,
            size: meta.len(),
        }),
        _ => skipped.push(path.to_path_buf()),
    }
    Ok(())
}

/// A single folder is stored by its content; several sources keep their own names.
fn collect(sources: &[PathBuf], cancel: &CancelToken) -> Result<(Vec<Item>, Vec<PathBuf>)> {
    let mut items = Vec::new();
    let mut skipped = Vec::new();
    for source in sources {
        let name = source
            .file_name()
            .ok_or_else(|| Error::Unreadable(source.clone()))?
            .to_string_lossy()
            .into_owned();
        let meta = source.symlink_metadata();
        if sources.len() == 1 && meta.is_ok_and(|m| m.is_dir()) {
            walk(source, "", cancel, &mut items, &mut skipped)?;
            // A folder without any file keeps its own name in the archive.
            if items.iter().all(|i| i.is_dir) {
                items.clear();
                skipped.clear();
                add(source, name, cancel, &mut items, &mut skipped)?;
            }
        } else {
            add(source, name, cancel, &mut items, &mut skipped)?;
        }
    }
    let mut names = HashSet::new();
    if let Some(twice) = items.iter().find(|i| !names.insert(i.name.as_str())) {
        return Err(Error::Exists(twice.path.clone()));
    }
    Ok((items, skipped))
}

/// Items that would be left out, so the user can be asked before compressing.
pub fn find_unreadable(sources: &[PathBuf], cancel: &CancelToken) -> Result<Vec<PathBuf>> {
    Ok(collect(sources, cancel)?.1)
}

static IN_PROGRESS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Whether an archive is being written right now.
pub fn is_compression_in_progress(archive: &Path) -> bool {
    let wanted = archive.to_string_lossy().to_lowercase();
    IN_PROGRESS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .any(|p| p.to_string_lossy().to_lowercase() == wanted)
}

struct InProgress(PathBuf);

impl InProgress {
    fn new(path: &Path) -> Self {
        IN_PROGRESS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(path.to_path_buf());
        Self(path.to_path_buf())
    }
}

impl Drop for InProgress {
    fn drop(&mut self) {
        let mut list = IN_PROGRESS.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(at) = list.iter().position(|p| *p == self.0) {
            list.swap_remove(at);
        }
    }
}

/// Creates `destination_folder/name.zip` (or `.7z`) from files and folders.
///
/// A taken name gets " (2)", " (3)" and so on. The partial archive is deleted if the
/// operation fails or is cancelled.
pub fn compress(
    sources: &[PathBuf],
    destination_folder: &Path,
    name: &str,
    options: &CompressOptions,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(&Progress),
) -> Result<CompressReport> {
    cancel.check()?;
    if name.is_empty() || name.contains(['/', '\\', ':']) || sources.is_empty() {
        return Err(Error::Invalid(
            "a name and at least one source are needed".into(),
        ));
    }
    // Collected before the archive exists, so it cannot include itself.
    let (items, skipped) = collect(sources, cancel)?;
    if options.unreadable == Unreadable::Fail
        && let Some(first) = skipped.first()
    {
        return Err(Error::Unreadable(first.clone()));
    }

    let mut tracker = Tracker::new(cancel, progress);
    tracker.state.total_items = items.iter().filter(|i| !i.is_dir).count() as u64;
    tracker.state.total_bytes = items.iter().map(|i| i.size).sum();
    tracker.report();

    let (archive, file) = reserve(destination_folder, name, options.format.extension())?;
    let _guard = InProgress::new(&archive);
    let written = match options.format {
        WriteFormat::Zip => write_zip(file, &items, options, &mut tracker),
        WriteFormat::SevenZip => write_seven(file, &items, options, &mut tracker),
    };
    if let Err(error) = written {
        // Created by this call, so safe to delete.
        let _ = fs::remove_file(&archive);
        return Err(if cancel.is_cancelled() {
            Error::Cancelled
        } else {
            error
        });
    }
    Ok(CompressReport { archive, skipped })
}

fn reserve(folder: &Path, name: &str, extension: &str) -> Result<(PathBuf, File)> {
    for index in 1.. {
        let candidate = numbered(folder, name, extension, index);
        match OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => return Ok((candidate, file)),
            Err(_) if candidate.symlink_metadata().is_ok() => {}
            Err(e) => return Err(e.into()),
        }
    }
    unreachable!("an unused number always exists")
}

/// Reports progress and fails once cancelled.
struct Counting<'a, 'b> {
    inner: File,
    tracker: &'a mut Tracker<'b>,
}

impl Read for Counting<'_, '_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.tracker.cancel.is_cancelled() {
            // Not `Interrupted`, which callers retry.
            return Err(io::Error::other("cancelled"));
        }
        let count = self.inner.read(buffer)?;
        self.tracker.add_bytes(count as u64);
        Ok(count)
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    path.metadata().and_then(|m| m.modified()).ok()
}

fn zip_time(time: SystemTime) -> Option<zip::DateTime> {
    let t = DateTime::<Local>::from(time);
    zip::DateTime::from_date_and_time(
        u16::try_from(t.year()).ok()?,
        t.month() as u8,
        t.day() as u8,
        t.hour() as u8,
        t.minute() as u8,
        t.second() as u8,
    )
    .ok()
}

fn write_zip(
    file: File,
    items: &[Item],
    options: &CompressOptions,
    tracker: &mut Tracker,
) -> Result<()> {
    let mut writer = ZipWriter::new(BufWriter::new(file));
    let level = options.level.number();
    for item in items {
        tracker.start_item(&item.name)?;
        let mut entry = SimpleFileOptions::default()
            .large_file(item.size >= u64::from(u32::MAX))
            .compression_method(if level == 0 {
                CompressionMethod::Stored
            } else {
                CompressionMethod::Deflated
            })
            .compression_level((level != 0).then_some(level.into()));
        if let Some(time) = modified(&item.path).and_then(zip_time) {
            entry = entry.last_modified_time(time);
        }
        if item.is_dir {
            writer.add_directory(item.name.as_str(), entry)?;
            continue;
        }
        let mut source = Counting {
            inner: File::open(&item.path)?,
            tracker,
        };
        match &options.password {
            Some(password) if !password.is_empty() => writer.start_file(
                item.name.as_str(),
                entry.with_aes_encryption(AesMode::Aes256, password),
            )?,
            _ => writer.start_file(item.name.as_str(), entry)?,
        }
        io::copy(&mut source, &mut writer)?;
        tracker.finish_item();
    }
    writer.finish()?.flush()?;
    Ok(())
}

fn write_seven(
    file: File,
    items: &[Item],
    options: &CompressOptions,
    tracker: &mut Tracker,
) -> Result<()> {
    let mut writer = ArchiveWriter::new(file)?;
    let level = options.level.number();

    let mut methods = Vec::new();
    let password = options.password.as_deref().filter(|p| !p.is_empty());
    if let Some(password) = password {
        methods.push(AesEncoderOptions::new(Password::new(password)).into());
    }
    if level == 0 {
        methods.push(EncoderConfiguration::new(EncoderMethod::COPY));
    } else {
        let mut lzma = if options.threads > 1 {
            Lzma2Options::from_level_mt(level, options.threads, 1 << 24)
        } else {
            Lzma2Options::from_level(level)
        };
        if let Some(size) = options.dictionary_size {
            lzma.set_dictionary_size(size);
        }
        if let Some(size) = options.word_size {
            lzma.set_nice_len(size);
        }
        methods.push(
            EncoderConfiguration::new(EncoderMethod::LZMA2)
                .with_options(EncoderOptions::Lzma2(lzma)),
        );
    }
    writer.set_content_methods(methods);
    writer.set_encrypt_header(password.is_some());

    for item in items {
        tracker.start_item(&item.name)?;
        let entry = ArchiveEntry::from_path(&item.path, item.name.clone());
        if item.is_dir {
            writer.push_archive_entry::<File>(entry, None)?;
            continue;
        }
        let source = Counting {
            inner: File::open(&item.path)?,
            tracker,
        };
        writer.push_archive_entry(entry, Some(source))?;
        tracker.finish_item();
    }
    writer.finish()?;
    Ok(())
}
