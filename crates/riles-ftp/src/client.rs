//! The operations of a connected client.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::PoisonError;
use std::time::SystemTime;

use crate::conn::{Cancel, Control};
use crate::listing::{self, EntryKind, RemoteEntry};
use crate::names::{is_single_name, local_name, numbered};
use crate::url::normalize;
use crate::{CancelToken, Conflict, ConnectOptions, Credentials, Error, FtpUrl, Progress, Result};

const LISTING_LIMIT: u64 = 64 * 1024 * 1024;
const DEPTH_LIMIT: usize = 64;
const BUFFER: usize = 128 * 1024;

/// What a download or upload did.
#[derive(Debug, Default)]
pub struct TransferReport {
    /// Files written: local paths for a download, remote paths for an upload.
    pub files: Vec<String>,
    /// Links, and with [`Conflict::Skip`] items whose name is taken.
    pub skipped: Vec<String>,
}

/// An item to transfer; `parent` indexes an earlier folder of the same plan.
struct Item<S> {
    source: S,
    parent: Option<usize>,
    name: String,
    is_folder: bool,
    size: u64,
    modified: Option<SystemTime>,
}

struct Meter<'a> {
    state: Progress,
    cancel: &'a CancelToken,
    callback: &'a mut dyn FnMut(&Progress),
}

impl Meter<'_> {
    fn report(&mut self) {
        (self.callback)(&self.state);
    }

    fn plan<S>(&mut self, items: &[Item<S>]) {
        for item in items.iter().filter(|i| !i.is_folder) {
            self.state.total_items += 1;
            self.state.total_bytes += item.size;
        }
        self.report();
    }

    fn copy(&mut self, from: &mut dyn Read, to: &mut dyn Write) -> Result<()> {
        let mut buffer = vec![0; BUFFER];
        loop {
            self.cancel.check()?;
            match from.read(&mut buffer) {
                Ok(0) => return Ok(()),
                Ok(count) => {
                    to.write_all(&buffer[..count])?;
                    self.state.processed_bytes += count as u64;
                    self.report();
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e.into()),
            }
        }
    }
}

fn join(folder: &str, name: &str) -> String {
    format!("{}/{name}", folder.trim_end_matches('/'))
}

/// Parent folder and name; the root has neither.
fn split(path: &str) -> Result<(&str, &str)> {
    let (parent, name) = path
        .rsplit_once('/')
        .filter(|(_, name)| !name.is_empty())
        .ok_or_else(|| Error::InvalidPath(path.to_owned()))?;
    Ok((if parent.is_empty() { "/" } else { parent }, name))
}

/// A connection to one server. Paths are absolute remote paths such as [`FtpUrl::path`].
///
/// Calls block; run them off the interface thread. A lost or interrupted connection is
/// reopened by the next call. The login is kept in memory for that.
pub struct FtpClient {
    url: FtpUrl,
    credentials: Credentials,
    options: ConnectOptions,
    cancel: Cancel,
    control: Option<Control>,
}

impl FtpClient {
    /// Connects and logs in; use [`Credentials::anonymous`] for anonymous access.
    pub fn connect(
        url: &FtpUrl,
        credentials: &Credentials,
        options: &ConnectOptions,
        cancel: &CancelToken,
    ) -> Result<Self> {
        let mut client = Self {
            url: url.clone(),
            credentials: credentials.clone(),
            options: options.clone(),
            cancel: Cancel::default(),
            control: None,
        };
        client.run(cancel, |_| Ok(()))?;
        Ok(client)
    }

    fn set_cancel(&self, token: &CancelToken) {
        *self.cancel.lock().unwrap_or_else(PoisonError::into_inner) = token.clone();
    }

    /// Runs one operation on a live connection and drops the connection if it can no longer
    /// be trusted to be in step.
    fn run<T>(
        &mut self,
        cancel: &CancelToken,
        operation: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        cancel.check()?;
        self.set_cancel(cancel);
        // Servers close idle connections.
        let alive = self
            .control
            .as_mut()
            .is_some_and(|c| c.command("NOOP").is_ok_and(|r| r.code / 100 == 2));
        if !alive {
            self.control = None;
            cancel.check()?;
            self.control = Some(Control::open(
                &self.url,
                &self.credentials,
                &self.options,
                &self.cancel,
            )?);
        }
        let result = operation(self);
        if matches!(
            result,
            Err(Error::Cancelled
                | Error::Io(_)
                | Error::Tls(_)
                | Error::Protocol(_)
                | Error::Server { code: 421, .. })
        ) {
            self.control = None;
        }
        result
    }

    fn control(&mut self) -> Result<&mut Control> {
        self.control
            .as_mut()
            .ok_or(Error::Protocol("not connected"))
    }

    /// Lists a folder. Entries whose names are not plain file names are left out.
    pub fn list(&mut self, folder: &str, cancel: &CancelToken) -> Result<Vec<RemoteEntry>> {
        let folder = normalize(folder)?;
        self.run(cancel, |client| {
            let mut entries = client.entries(&folder)?;
            entries.retain(|e| is_single_name(&e.name));
            Ok(entries)
        })
    }

    /// Everything the server lists except "." and "..", names unchecked.
    fn entries(&mut self, folder: &str) -> Result<Vec<RemoteEntry>> {
        let control = self.control()?;
        let mlsd = control.mlsd;
        let command = if mlsd {
            format!("MLSD {folder}")
        } else {
            // `LIST` with a path is read differently by different servers.
            control.command(&format!("CWD {folder}"))?.expect(2)?;
            "LIST".to_owned()
        };
        let data = control.data(&command)?;
        let mut bytes = Vec::new();
        let ended = data.take(LISTING_LIMIT + 1).read_to_end(&mut bytes);
        match ended {
            // Some servers skip the TLS goodbye; the reply below confirms completion.
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {}
            Err(e) => return Err(e.into()),
        }
        if bytes.len() as u64 > LISTING_LIMIT {
            return Err(Error::Protocol("the folder listing is too large"));
        }
        control.completed()?;
        let now = SystemTime::now();
        Ok(String::from_utf8_lossy(&bytes)
            .split('\n')
            .map(|line| line.strip_suffix('\r').unwrap_or(line))
            .filter_map(|line| {
                if mlsd {
                    listing::mlsd_line(line)
                } else {
                    listing::list_line(line, now)
                }
            })
            .filter(|e| !matches!(e.name.as_str(), "." | ".."))
            .collect())
    }

    /// The item at `path`, `None` if there is none. The root is a folder.
    pub fn metadata(&mut self, path: &str, cancel: &CancelToken) -> Result<Option<RemoteEntry>> {
        let path = normalize(path)?;
        self.run(cancel, |client| client.stat(&path))
    }

    fn stat(&mut self, path: &str) -> Result<Option<RemoteEntry>> {
        if path == "/" {
            return Ok(Some(RemoteEntry {
                name: String::new(),
                kind: EntryKind::Folder,
                size: 0,
                modified: None,
            }));
        }
        let (parent, name) = split(path)?;
        Ok(self.entries(parent)?.into_iter().find(|e| e.name == name))
    }

    fn require(&mut self, path: &str) -> Result<RemoteEntry> {
        self.stat(path)?
            .ok_or_else(|| Error::NotFound(path.to_owned()))
    }

    /// The names in use in a folder, lowercased because many servers ignore case.
    fn taken(&mut self, folder: &str) -> Result<HashSet<String>> {
        Ok(self
            .entries(folder)?
            .into_iter()
            .map(|e| e.name.to_lowercase())
            .collect())
    }

    /// Also asks for the size, since some listings hide files.
    fn occupied(&mut self, path: &str, name: &str, taken: &HashSet<String>) -> Result<bool> {
        if taken.contains(&name.to_lowercase()) {
            return Ok(true);
        }
        Ok(self.control()?.command(&format!("SIZE {path}"))?.code == 213)
    }

    pub fn create_folder(&mut self, path: &str, cancel: &CancelToken) -> Result<()> {
        let path = normalize(path)?;
        self.run(cancel, |client| {
            let (parent, name) = split(&path)?;
            let taken = client.taken(parent)?;
            if client.occupied(&path, name, &taken)? {
                return Err(Error::Exists(path.clone()));
            }
            client.make_folder(&path)
        })
    }

    fn make_folder(&mut self, path: &str) -> Result<()> {
        self.control()?
            .command(&format!("MKD {path}"))?
            .expect(2)
            .map(drop)
    }

    /// Gives an item a new name in the same folder.
    pub fn rename(&mut self, path: &str, new_name: &str, cancel: &CancelToken) -> Result<()> {
        if !is_single_name(new_name) {
            return Err(Error::UnsafeName(new_name.to_owned()));
        }
        let path = normalize(path)?;
        let target = join(split(&path)?.0, new_name);
        self.move_item(&path, &target, cancel)
    }

    /// Moves an item on the server. Fails if the target exists.
    pub fn move_item(&mut self, from: &str, to: &str, cancel: &CancelToken) -> Result<()> {
        let (from, to) = (normalize(from)?, normalize(to)?);
        self.run(cancel, |client| {
            split(&from)?;
            let (parent, name) = split(&to)?;
            if from == to {
                return Ok(());
            }
            client.require(&from)?;
            // A change of case only may be the same item to the server.
            let case_only = from.to_lowercase() == to.to_lowercase();
            let taken = client.taken(parent)?;
            let occupied = if case_only {
                client.entries(parent)?.iter().any(|e| e.name == name)
            } else {
                client.occupied(&to, name, &taken)?
            };
            if occupied {
                return Err(Error::Exists(to.clone()));
            }
            let control = client.control()?;
            control.command(&format!("RNFR {from}"))?.expect(3)?;
            control.command(&format!("RNTO {to}"))?.expect(2).map(drop)
        })
    }

    /// Deletes a file, or a folder with everything in it. Links are removed, not followed.
    /// The root cannot be deleted.
    pub fn delete(&mut self, path: &str, cancel: &CancelToken) -> Result<()> {
        let path = normalize(path)?;
        self.run(cancel, |client| {
            split(&path)?;
            let entry = client.require(&path)?;
            client.remove(&path, entry.kind, cancel, 0)
        })
    }

    fn remove(
        &mut self,
        path: &str,
        kind: EntryKind,
        cancel: &CancelToken,
        depth: usize,
    ) -> Result<()> {
        cancel.check()?;
        let command = if kind == EntryKind::Folder {
            if depth >= DEPTH_LIMIT {
                return Err(Error::Protocol("folders are nested too deeply"));
            }
            for entry in self.entries(path)? {
                // A folder keeping such an item fails to be removed below.
                if is_single_name(&entry.name) {
                    self.remove(&join(path, &entry.name), entry.kind, cancel, depth + 1)?;
                }
            }
            "RMD"
        } else {
            "DELE"
        };
        self.control()?
            .command(&format!("{command} {path}"))?
            .expect(2)
            .map(drop)
    }

    /// Downloads a file or folder into `local_folder`, creating that folder if needed.
    ///
    /// The whole tree is listed and every name checked before anything is written. A folder
    /// is never merged into an existing one. On failure or cancellation, complete files are
    /// kept and the partial one is removed.
    pub fn download(
        &mut self,
        path: &str,
        local_folder: &Path,
        conflict: Conflict,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(&Progress),
    ) -> Result<TransferReport> {
        let path = normalize(path)?;
        let mut meter = Meter {
            state: Progress::default(),
            cancel,
            callback: progress,
        };
        self.run(cancel, |client| {
            let mut report = TransferReport::default();
            let items = client.plan_download(&path, cancel, &mut report)?;
            fs::create_dir_all(local_folder)?;
            meter.plan(&items);
            // Where each folder of the plan ended up; `None` if it was skipped.
            let mut placed: Vec<Option<PathBuf>> = Vec::with_capacity(items.len());
            for item in &items {
                cancel.check()?;
                let parent = match item.parent {
                    Some(index) => placed[index].clone(),
                    None => Some(local_folder.to_path_buf()),
                };
                let mut target = None;
                if let Some(parent) = parent {
                    meter.state.current.clone_from(&item.source);
                    meter.report();
                    target = create_local(&parent, item, conflict)?;
                    match &mut target {
                        None => report.skipped.push(item.source.clone()),
                        Some((target, Some(file))) => {
                            let done = client.receive(item, file, &mut meter);
                            if let Err(error) = done {
                                // Only the file this call created.
                                let _ = fs::remove_file(&*target);
                                return Err(error);
                            }
                            if let Some(time) = item.modified {
                                let _ = file.set_modified(time);
                            }
                            report.files.push(target.to_string_lossy().into_owned());
                            meter.state.processed_items += 1;
                            meter.report();
                        }
                        Some(_) => {}
                    }
                }
                placed.push(target.map(|(path, _)| path));
            }
            Ok(report)
        })
    }

    fn plan_download(
        &mut self,
        path: &str,
        cancel: &CancelToken,
        report: &mut TransferReport,
    ) -> Result<Vec<Item<String>>> {
        let entry = self.require(path)?;
        let name = if path == "/" {
            self.url.host.replace(':', "_")
        } else {
            entry.name.clone()
        };
        let mut items = Vec::new();
        let item = |source: String, parent, name: &str, entry: &RemoteEntry| {
            Ok::<_, Error>(Item {
                source,
                parent,
                name: local_name(name).ok_or_else(|| Error::UnsafeName(name.to_owned()))?,
                is_folder: entry.kind == EntryKind::Folder,
                size: entry.size,
                modified: entry.modified,
            })
        };
        if entry.kind == EntryKind::Link {
            report.skipped.push(path.to_owned());
            return Ok(items);
        }
        items.push(item(path.to_owned(), None, &name, &entry)?);
        let mut next = 0;
        let mut depths = vec![0];
        while next < items.len() {
            cancel.check()?;
            if items[next].is_folder {
                if depths[next] >= DEPTH_LIMIT {
                    return Err(Error::Protocol("folders are nested too deeply"));
                }
                let folder = items[next].source.clone();
                for entry in self.entries(&folder)? {
                    if !is_single_name(&entry.name) {
                        return Err(Error::UnsafeName(entry.name));
                    }
                    let source = join(&folder, &entry.name);
                    if entry.kind == EntryKind::Link {
                        report.skipped.push(source);
                    } else {
                        items.push(item(source, Some(next), &entry.name, &entry)?);
                        depths.push(depths[next] + 1);
                    }
                }
            }
            next += 1;
        }
        Ok(items)
    }

    fn receive(&mut self, item: &Item<String>, file: &mut File, meter: &mut Meter) -> Result<()> {
        let control = self.control()?;
        let mut data = control.data(&format!("RETR {}", item.source))?;
        let before = meter.state.processed_bytes;
        let ended = meter.copy(&mut data, file);
        drop(data);
        match ended {
            // Some servers skip the TLS goodbye; the reply and the size check below still
            // catch a cut off file.
            Err(Error::Io(e)) if e.kind() == io::ErrorKind::UnexpectedEof => {}
            other => other?,
        }
        control.completed()?;
        if meter.state.processed_bytes - before != item.size {
            return Err(Error::Protocol("the file arrived incomplete or changed"));
        }
        Ok(())
    }

    /// Uploads a local file or folder into `remote_folder`.
    ///
    /// A folder is never merged into an existing one. Local links are skipped. On failure or
    /// cancellation, complete files are kept and removal of the partial one is attempted.
    pub fn upload(
        &mut self,
        local: &Path,
        remote_folder: &str,
        conflict: Conflict,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(&Progress),
    ) -> Result<TransferReport> {
        let remote_folder = normalize(remote_folder)?;
        let mut report = TransferReport::default();
        let items = plan_upload(local, cancel, &mut report)?;
        let mut meter = Meter {
            state: Progress::default(),
            cancel,
            callback: progress,
        };
        let mut partial = None;
        let result = self.run(cancel, |client| {
            meter.plan(&items);
            let mut placed: Vec<Option<String>> = Vec::with_capacity(items.len());
            // Only the top item can meet existing names: every folder used is a new one.
            for item in &items {
                cancel.check()?;
                let parent = match item.parent {
                    Some(index) => placed[index].clone(),
                    None => Some(remote_folder.clone()),
                };
                let mut target = None;
                if let Some(parent) = parent {
                    meter.state.current = item.source.to_string_lossy().into_owned();
                    meter.report();
                    target = client.free_remote(&parent, item, conflict)?;
                    match &target {
                        None => report.skipped.push(meter.state.current.clone()),
                        Some(target) if item.is_folder => client.make_folder(target)?,
                        Some(target) => {
                            let mut file = File::open(&item.source)?;
                            client.send(&mut file, target, &mut meter, &mut partial)?;
                            report.files.push(target.clone());
                            meter.state.processed_items += 1;
                            meter.report();
                        }
                    }
                }
                placed.push(target);
            }
            Ok(())
        });
        if let (Err(_), Some(path)) = (&result, partial) {
            // Best effort, on a new connection if need be, and not cancellable.
            let _ = self.run(&CancelToken::new(), |client| {
                client.remove(&path, EntryKind::File, &CancelToken::new(), 0)
            });
        }
        result.map(|()| report)
    }

    /// An unused remote path for the item, `None` when it is to be skipped.
    fn free_remote(
        &mut self,
        folder: &str,
        item: &Item<PathBuf>,
        conflict: Conflict,
    ) -> Result<Option<String>> {
        let taken = self.taken(folder)?;
        for index in 1..10_000 {
            let name = numbered(&item.name, item.is_folder, index);
            let path = normalize(&join(folder, &name))?;
            if !self.occupied(&path, &name, &taken)? {
                return Ok(Some(path));
            }
            match conflict {
                Conflict::Rename => {}
                Conflict::Skip => return Ok(None),
                Conflict::Fail => return Err(Error::Exists(path)),
            }
        }
        Err(Error::Exists(join(folder, &item.name)))
    }

    /// `partial` names the remote file while it is incomplete.
    fn send(
        &mut self,
        file: &mut File,
        target: &str,
        meter: &mut Meter,
        partial: &mut Option<String>,
    ) -> Result<()> {
        let control = self.control()?;
        let mut data = control.data(&format!("STOR {target}"))?;
        *partial = Some(target.to_owned());
        meter.copy(file, &mut data)?;
        data.finish()?;
        control.completed()?;
        *partial = None;
        Ok(())
    }

    /// Says goodbye to the server. Dropping the client just closes the connection.
    pub fn close(mut self) {
        self.set_cancel(&CancelToken::new());
        if let Some(control) = &mut self.control {
            let _ = control.command("QUIT");
        }
    }
}

/// Creates the local file or folder for an item under `parent`; `None` when it is skipped.
/// Creation is exclusive, so nothing existing is opened, followed or replaced.
fn create_local(
    parent: &Path,
    item: &Item<String>,
    conflict: Conflict,
) -> Result<Option<(PathBuf, Option<File>)>> {
    for index in 1..10_000 {
        let candidate = parent.join(numbered(&item.name, item.is_folder, index));
        let created = if item.is_folder {
            fs::create_dir(&candidate).map(|()| None)
        } else {
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
                .map(Some)
        };
        match created {
            Ok(file) => return Ok(Some((candidate, file))),
            Err(_) if candidate.symlink_metadata().is_ok() => match conflict {
                Conflict::Rename => {}
                Conflict::Skip => return Ok(None),
                Conflict::Fail => {
                    return Err(Error::Exists(candidate.to_string_lossy().into_owned()));
                }
            },
            Err(e) => return Err(e.into()),
        }
    }
    Err(Error::Exists(
        parent.join(&item.name).to_string_lossy().into_owned(),
    ))
}

fn plan_upload(
    local: &Path,
    cancel: &CancelToken,
    report: &mut TransferReport,
) -> Result<Vec<Item<PathBuf>>> {
    let item = |path: PathBuf, parent| -> Result<Option<Item<PathBuf>>> {
        let meta = path.symlink_metadata()?;
        if !(meta.is_file() || meta.is_dir()) {
            return Ok(None);
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| is_single_name(n))
            .ok_or_else(|| Error::UnsafeName(path.to_string_lossy().into_owned()))?
            .to_owned();
        Ok(Some(Item {
            name,
            parent,
            is_folder: meta.is_dir(),
            size: if meta.is_file() { meta.len() } else { 0 },
            modified: None,
            source: path,
        }))
    };
    let mut items = Vec::new();
    match item(local.to_path_buf(), None)? {
        Some(top) => items.push(top),
        None => report.skipped.push(local.to_string_lossy().into_owned()),
    }
    let mut next = 0;
    while next < items.len() {
        cancel.check()?;
        if items[next].is_folder {
            for child in fs::read_dir(&items[next].source)? {
                let path = child?.path();
                match item(path.clone(), Some(next))? {
                    Some(found) => items.push(found),
                    None => report.skipped.push(path.to_string_lossy().into_owned()),
                }
            }
        }
        next += 1;
    }
    Ok(items)
}
