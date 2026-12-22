//! Reading archive metadata: listing, encryption and zip name encodings.

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::{Local, NaiveDate, TimeZone};
use encoding_rs::Encoding;
use flate2::read::{GzDecoder, MultiGzDecoder};
use sevenz_rust2::{ArchiveReader, Password};

use crate::{Error, Format, Result};

/// One file or folder inside an archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Path inside the archive, `/` or `\` separated, as stored.
    pub name: String,
    pub is_dir: bool,
    /// Uncompressed size; 0 when unknown (gz).
    pub size: u64,
    pub encrypted: bool,
    /// Symlink or hard link stored in the archive.
    pub is_link: bool,
    pub modified: Option<SystemTime>,
}

/// An entry plus what extraction needs to validate it.
pub(crate) struct Scanned {
    pub entry: Entry,
    /// Link target and whether it is relative to the archive root (hard link).
    pub link: Option<(String, bool)>,
}

pub(crate) fn format_of(archive: &Path) -> Result<Format> {
    Format::from_path(archive).ok_or_else(|| Error::Unsupported(archive.to_path_buf()))
}

pub(crate) fn encoding_of(label: Option<&str>) -> Result<Option<&'static Encoding>> {
    label
        .map(|l| {
            Encoding::for_label(l.as_bytes()).ok_or_else(|| Error::UnknownEncoding(l.to_owned()))
        })
        .transpose()
}

pub(crate) fn zip_name<R: Read>(
    file: &zip::read::ZipFile<'_, R>,
    encoding: Option<&'static Encoding>,
) -> Result<String> {
    let name = file.name()?;
    // Names flagged as UTF-8 (and ASCII names) decode identically; only legacy ones differ.
    match encoding {
        Some(encoding) if std::str::from_utf8(file.name_raw()) != Ok(name.as_ref()) => Ok(encoding
            .decode_without_bom_handling(file.name_raw())
            .0
            .into_owned()),
        _ => Ok(name.into_owned()),
    }
}

pub(crate) fn zip_time(time: zip::DateTime) -> Option<SystemTime> {
    let naive =
        NaiveDate::from_ymd_opt(time.year().into(), time.month().into(), time.day().into())?
            .and_hms_opt(
                time.hour().into(),
                time.minute().into(),
                time.second().into(),
            )?;
    Local
        .from_local_datetime(&naive)
        .earliest()
        .map(SystemTime::from)
}

/// Windows file time (100 ns ticks since 1601) to `SystemTime`, `None` for dates before 1970.
pub(crate) fn nt_time(ticks: u64) -> Option<SystemTime> {
    const UNIX_EPOCH_TICKS: u64 = 116_444_736_000_000_000;
    let since = ticks.checked_sub(UNIX_EPOCH_TICKS)?;
    UNIX_EPOCH.checked_add(Duration::new(
        since / 10_000_000,
        (since % 10_000_000) as u32 * 100,
    ))
}

pub(crate) fn password_of(password: Option<&str>) -> Password {
    password.map_or_else(Password::empty, Password::new)
}

/// Unix symlinks (7-Zip stores the mode in the high bits) and Windows reparse points.
pub(crate) fn seven_is_link(entry: &sevenz_rust2::ArchiveEntry) -> bool {
    let attributes = entry.windows_attributes;
    entry.has_windows_attributes
        && ((attributes & 0x8000 != 0 && (attributes >> 16) & 0xF000 == 0xA000)
            || attributes & 0x400 != 0)
}

pub(crate) fn gz_entry_name(archive: &Path, header: Option<&[u8]>) -> String {
    header
        .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
        .and_then(|name| name.rsplit(['/', '\\']).next().map(str::to_owned))
        .filter(|name| !matches!(name.as_str(), "" | "." | ".."))
        .unwrap_or_else(|| crate::child_folder_name(archive))
}

pub(crate) fn open_tar(archive: &Path, format: Format) -> Result<tar::Archive<Box<dyn Read>>> {
    let file = BufReader::new(File::open(archive)?);
    let reader: Box<dyn Read> = if format == Format::TarGz {
        Box::new(MultiGzDecoder::new(file))
    } else {
        Box::new(file)
    };
    Ok(tar::Archive::new(reader))
}

pub(crate) fn scan(
    archive: &Path,
    password: Option<&str>,
    encoding: Option<&'static Encoding>,
) -> Result<Vec<Scanned>> {
    let format = format_of(archive)?;
    let mut found = Vec::new();
    match format {
        Format::Zip => {
            let mut zip = zip::ZipArchive::new(BufReader::new(File::open(archive)?))?;
            for index in 0..zip.len() {
                let (mut entry, is_link) = {
                    let file = zip.by_index_raw(index)?;
                    let entry = Entry {
                        name: zip_name(&file, encoding)?,
                        is_dir: file.is_dir(),
                        size: file.size(),
                        encrypted: file.encrypted(),
                        is_link: file.is_symlink(),
                        modified: file.last_modified().and_then(zip_time),
                    };
                    let is_link = entry.is_link;
                    (entry, is_link)
                };
                // The target is the entry's content, so reading it may need the password.
                let link = if is_link && (!entry.encrypted || password.is_some()) {
                    let mut target = String::new();
                    let file = match password {
                        Some(p) if entry.encrypted => zip.by_index_decrypt(index, p.as_bytes())?,
                        _ => zip.by_index(index)?,
                    };
                    file.take(4096).read_to_string(&mut target)?;
                    Some((target, false))
                } else {
                    None
                };
                entry.is_link = is_link;
                found.push(Scanned { entry, link });
            }
        }
        Format::SevenZip => {
            let mut reader = ArchiveReader::open(archive, password_of(password))?;
            let data = reader.archive();
            for (index, file) in data.files.iter().enumerate() {
                if file.is_anti_item {
                    continue;
                }
                found.push(Scanned {
                    entry: Entry {
                        name: file.name.clone(),
                        is_dir: file.is_directory,
                        size: file.size,
                        encrypted: data.is_file_encrypted(index),
                        is_link: seven_is_link(file),
                        modified: file
                            .has_last_modified_date
                            .then(|| nt_time(file.last_modified_date.into()))
                            .flatten(),
                    },
                    link: None,
                });
            }
            let needs_targets = found.iter().any(|s| s.entry.is_link)
                && (password.is_some() || !found.iter().any(|s| s.entry.encrypted));
            if needs_targets {
                reader.for_each_entries(|file, data| {
                    if seven_is_link(file) {
                        let mut target = String::new();
                        data.take(4096).read_to_string(&mut target)?;
                        if let Some(s) = found.iter_mut().find(|s| s.entry.name == file.name) {
                            s.link = Some((target, false));
                        }
                    }
                    Ok(true)
                })?;
            }
        }
        Format::Tar | Format::TarGz => {
            for item in open_tar(archive, format)?.entries()? {
                let item = item?;
                let kind = item.header().entry_type();
                let is_link = kind.is_symlink() || kind.is_hard_link();
                // Devices, fifos and pax metadata are not files.
                if !(is_link || kind.is_dir() || kind.is_file() || kind.is_gnu_sparse()) {
                    continue;
                }
                let link = item.link_name_bytes().filter(|_| is_link).map(|t| {
                    (
                        String::from_utf8_lossy(&t).into_owned(),
                        kind.is_hard_link(),
                    )
                });
                found.push(Scanned {
                    entry: Entry {
                        name: String::from_utf8_lossy(&item.path_bytes()).into_owned(),
                        is_dir: kind.is_dir(),
                        size: item.size(),
                        encrypted: false,
                        is_link,
                        modified: item
                            .header()
                            .mtime()
                            .ok()
                            .and_then(|s| UNIX_EPOCH.checked_add(Duration::from_secs(s))),
                    },
                    link,
                });
            }
        }
        Format::Gz => {
            let mut decoder = GzDecoder::new(BufReader::new(File::open(archive)?));
            let _ = decoder.read(&mut [0]);
            let header = decoder
                .header()
                .ok_or_else(|| Error::Invalid("not a gzip file".into()))?;
            found.push(Scanned {
                entry: Entry {
                    name: gz_entry_name(archive, header.filename()),
                    is_dir: false,
                    size: 0,
                    encrypted: false,
                    is_link: false,
                    modified: Some(header.mtime())
                        .filter(|&s| s != 0)
                        .and_then(|s| UNIX_EPOCH.checked_add(Duration::from_secs(s.into()))),
                },
                link: None,
            });
        }
    }
    Ok(found)
}

/// Lists the entries. Entries with a `..` segment point outside the archive and are not listed.
/// A 7z with encrypted headers needs the password here; `encoding` only affects legacy zip names.
pub fn list(archive: &Path, password: Option<&str>, encoding: Option<&str>) -> Result<Vec<Entry>> {
    Ok(scan(archive, password, encoding_of(encoding)?)?
        .into_iter()
        .map(|s| s.entry)
        .filter(|e| !e.name.split(['/', '\\']).any(|part| part == ".."))
        .collect())
}

/// Whether a password is needed to extract.
pub fn is_encrypted(archive: &Path) -> Result<bool> {
    match list(archive, None, None) {
        Ok(entries) => Ok(entries.iter().any(|e| e.encrypted)),
        Err(Error::PasswordRequired | Error::WrongPassword) => Ok(true),
        Err(e) => Err(e),
    }
}

/// Whether everything in the archive sits under one top level name.
pub fn has_single_root(entries: &[Entry]) -> bool {
    let mut roots = entries.iter().filter_map(|e| {
        e.name
            .split(['/', '\\'])
            .find(|s| !matches!(*s, "" | "." | ".."))
    });
    roots
        .next()
        .is_none_or(|first| roots.all(|root| root == first))
}

/// Raw bytes of the zip names that are not marked as UTF-8 and are not ASCII.
fn legacy_names(archive: &Path) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    if Format::from_path(archive) != Some(Format::Zip) {
        return Ok(bytes);
    }
    let mut zip = zip::ZipArchive::new(BufReader::new(File::open(archive)?))?;
    for index in 0..zip.len() {
        let file = zip.by_index_raw(index)?;
        let raw = file.name_raw();
        if !raw.is_ascii() && std::str::from_utf8(raw) != Ok(file.name()?.as_ref()) {
            bytes.extend_from_slice(raw);
            bytes.push(b'\n');
        }
    }
    Ok(bytes)
}

/// Whether the user should be asked which encoding the zip names use.
pub fn needs_encoding(archive: &Path) -> Result<bool> {
    Ok(!legacy_names(archive)?.is_empty())
}

/// Best guess of the encoding of legacy zip names, as a label usable in `list` and `extract`.
pub fn detect_encoding(archive: &Path) -> Result<Option<&'static str>> {
    let bytes = legacy_names(archive)?;
    if bytes.is_empty() {
        return Ok(None);
    }
    let mut detector = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
    detector.feed(&bytes, true);
    let guess = detector.guess(None, chardetng::Utf8Detection::Allow);
    Ok(Some(guess.name()))
}
