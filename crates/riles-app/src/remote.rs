//! FTP servers and archive contents: listing, transfers and changes, all on worker threads.
//! Logins and archive passwords are only ever held in memory.

use crate::jobs::{Ask, Cancel, Job, Meter, Outcome};
use crate::location;
use crate::tasks::{Message, Tasks};
use riles_archive::{ExtractOptions, Progress};
use riles_core::{Entry, SortKey};
use riles_ftp::{
    CancelToken, Conflict, ConnectOptions, CredentialStore, EntryKind, Error, FtpClient, FtpUrl,
};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Connections kept open for each server and user.
const KEPT: usize = 4;

#[derive(Default)]
pub struct Remote {
    pub logins: CredentialStore,
    pool: Mutex<HashMap<(String, u16, String), Vec<FtpClient>>>,
    passwords: Mutex<HashMap<PathBuf, String>>,
    options: ConnectOptions,
}

/// Why a folder could not be listed until the user says more.
pub enum Locked {
    /// The server's address, and whether a login was already tried.
    Login {
        url: String,
        wrong: bool,
    },
    Password {
        archive: PathBuf,
        wrong: bool,
    },
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn parse(path: &Path) -> Result<FtpUrl, Error> {
    let (url, _) = FtpUrl::parse(&path.to_string_lossy())?;
    Ok(url)
}

impl Remote {
    pub fn set_password(&self, archive: PathBuf, password: String) {
        lock(&self.passwords).insert(archive, password);
    }

    fn password(&self, archive: &Path) -> Option<String> {
        lock(&self.passwords).get(archive).cloned()
    }

    fn with_client<T>(
        &self,
        url: &FtpUrl,
        cancel: &CancelToken,
        work: impl FnOnce(&mut FtpClient) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let login = self.logins.get(url);
        let key = (
            format!("{:?} {}", url.security, url.host.to_ascii_lowercase()),
            url.port,
            login.user().to_owned(),
        );
        let kept = lock(&self.pool).get_mut(&key).and_then(Vec::pop);
        let mut client = match kept {
            Some(client) => client,
            None => FtpClient::connect(url, &login, &self.options, cancel)?,
        };
        let result = work(&mut client);
        let mut pool = lock(&self.pool);
        let clients = pool.entry(key).or_default();
        // A client reconnects by itself, so one that failed can be kept.
        if clients.len() < KEPT {
            clients.push(client);
        }
        result
    }

    fn list_server(&self, folder: &Path, cancel: &CancelToken) -> Result<Vec<Entry>, Error> {
        let url = parse(folder)?;
        let found = self.with_client(&url, cancel, |client| client.list(&url.path, cancel))?;
        Ok(found
            .into_iter()
            .map(|item| Entry {
                path: location::child(folder, &item.name),
                is_dir: item.kind == EntryKind::Folder,
                is_hidden: item.name.starts_with('.'),
                size: item.size,
                modified: item.modified,
                name: item.name,
            })
            .collect())
    }

    fn list_archive(
        &self,
        folder: &Path,
        archive: &Path,
        inner: &str,
    ) -> Result<Vec<Entry>, riles_archive::Error> {
        let password = self.password(archive);
        let encoding = riles_archive::detect_encoding(archive).ok().flatten();
        let found = riles_archive::list_folder(archive, inner, password.as_deref(), encoding)?;
        Ok(found
            .into_iter()
            .map(|item| Entry {
                path: location::child(folder, &item.name),
                is_dir: item.is_dir,
                is_hidden: false,
                size: item.size,
                modified: item.modified,
                name: item.name,
            })
            .collect())
    }
}

/// The selected items of one archive: the archive and their paths in it.
fn selection(items: &[PathBuf]) -> Option<(PathBuf, Vec<String>)> {
    let (archive, _) = location::in_archive(items.first()?)?;
    let inner = items
        .iter()
        .filter_map(|item| location::in_archive(item))
        .filter(|(from, _)| *from == archive)
        .map(|(_, inner)| inner)
        .collect();
    Some((archive, inner))
}

/// The items directly in `folder` that hold the files written.
fn top_level(folder: &Path, files: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut top: Vec<PathBuf> = files
        .into_iter()
        .filter_map(|file| {
            let first = file.strip_prefix(folder).ok()?.components().next()?;
            Some(folder.join(first))
        })
        .collect();
    top.sort();
    top.dedup();
    top
}

fn report(meter: &Meter, progress: &riles_ftp::Progress) {
    let fraction = (progress.total_bytes > 0)
        .then(|| progress.processed_bytes as f32 / progress.total_bytes as f32);
    meter.report(|| progress.current.clone(), fraction);
}

fn failed(what: &str, error: &Error) -> Outcome {
    match error {
        Error::Cancelled => Outcome {
            notice: Some(format!("{what} cancelled; finished files were kept")),
            ..Default::default()
        },
        _ => Outcome::error(format!("{what} failed: {error}")),
    }
}

/// What a finished transfer says; skipped items are mentioned.
fn done(what: &str, skipped: usize, created: Vec<PathBuf>) -> Outcome {
    Outcome {
        notice: Some(match skipped {
            0 => what.to_owned(),
            n => format!("{what}; {n} links or items were skipped"),
        }),
        created,
        ..Default::default()
    }
}

fn count(items: &[PathBuf]) -> String {
    match items {
        [one] => location::name(one),
        many => format!("{} items", many.len()),
    }
}

impl Tasks {
    /// Lists a server or archive folder.
    pub fn list_remote(
        &self,
        id: u64,
        folder: PathBuf,
        sorted_by: (SortKey, bool),
        cancel: CancelToken,
    ) {
        let remote = self.remote.clone();
        self.spawn(move |reply| {
            let result = match location::in_archive(&folder) {
                Some((archive, inner)) => match remote.list_archive(&folder, &archive, &inner) {
                    Err(
                        riles_archive::Error::PasswordRequired
                        | riles_archive::Error::WrongPassword,
                    ) => {
                        let wrong = remote.password(&archive).is_some();
                        let locked = Locked::Password { archive, wrong };
                        return reply.send(Message::Locked { id, locked });
                    }
                    result => result.map_err(io::Error::other),
                },
                None => match remote.list_server(&folder, &cancel) {
                    Err(Error::LoginFailed) => {
                        let wrong = parse(&folder)
                            .is_ok_and(|url| remote.logins.get(&url).user() != "anonymous");
                        let url = folder.to_string_lossy().into_owned();
                        let locked = Locked::Login { url, wrong };
                        return reply.send(Message::Locked { id, locked });
                    }
                    result => result.map_err(io::Error::other),
                },
            };
            let result = result.map(|mut entries| {
                riles_core::sort_entries(&mut entries, sorted_by.0, sorted_by.1);
                entries
            });
            reply.send(Message::Listed {
                id,
                sorted_by,
                result,
            });
        });
    }

    pub fn download(&self, items: Vec<PathBuf>, folder: PathBuf) -> Job {
        let remote = self.remote.clone();
        let token = CancelToken::new();
        let cancel = token.clone();
        let title = format!("Downloading {}", count(&items));
        self.job(title, Cancel::Ftp(token), None, move |meter| {
            let mut files = Vec::new();
            let mut skipped = 0;
            for item in &items {
                let result = parse(item).and_then(|url| {
                    remote.with_client(&url, &cancel, |client| {
                        client.download(
                            &url.path,
                            &folder,
                            Conflict::Rename,
                            &cancel,
                            &mut |progress| report(meter, progress),
                        )
                    })
                });
                match result {
                    Ok(done) => {
                        files.extend(done.files.into_iter().map(PathBuf::from));
                        skipped += done.skipped.len();
                    }
                    Err(error) => return failed("Download", &error),
                }
            }
            done("Downloaded", skipped, top_level(&folder, files))
        })
    }

    pub fn upload(&self, sources: Vec<PathBuf>, target: PathBuf) -> Job {
        let remote = self.remote.clone();
        let token = CancelToken::new();
        let cancel = token.clone();
        let title = format!("Uploading {}", count(&sources));
        self.job(title, Cancel::Ftp(token), None, move |meter| {
            let url = match parse(&target) {
                Ok(url) => url,
                Err(error) => return failed("Upload", &error),
            };
            let mut skipped = 0;
            for source in &sources {
                let result = remote.with_client(&url, &cancel, |client| {
                    client.upload(
                        source,
                        &url.path,
                        Conflict::Rename,
                        &cancel,
                        &mut |progress| report(meter, progress),
                    )
                });
                match result {
                    Ok(done) => skipped += done.skipped.len(),
                    Err(error) => return failed("Upload", &error),
                }
            }
            done("Uploaded", skipped, Vec::new())
        })
    }

    pub fn remote_new_folder(&self, parent: PathBuf, name: String) -> Job {
        let remote = self.remote.clone();
        let token = CancelToken::new();
        let cancel = token.clone();
        let title = format!("Creating folder {name}");
        self.job(title, Cancel::Ftp(token), None, move |_| {
            // The name is one part of a path, never a path of its own.
            if name.trim().is_empty() || name.contains(['/', '\\']) || name == ".." {
                return Outcome::error("That name is not allowed");
            }
            let path = location::child(&parent, &name);
            let result = parse(&path).and_then(|url| {
                remote.with_client(&url, &cancel, |c| c.create_folder(&url.path, &cancel))
            });
            match result {
                Ok(()) => Outcome {
                    created: vec![path],
                    ..Default::default()
                },
                Err(error) => failed("New folder", &error),
            }
        })
    }

    pub fn remote_rename(&self, path: PathBuf, name: String) -> Job {
        let remote = self.remote.clone();
        let token = CancelToken::new();
        let cancel = token.clone();
        let title = format!("Renaming {}", location::name(&path));
        self.job(title, Cancel::Ftp(token), None, move |_| {
            let result = parse(&path).and_then(|url| {
                remote.with_client(&url, &cancel, |c| c.rename(&url.path, &name, &cancel))
            });
            match result {
                Ok(()) => Outcome {
                    created: location::parent(&path)
                        .map(|parent| location::child(&parent, &name))
                        .into_iter()
                        .collect(),
                    ..Default::default()
                },
                Err(error) => failed("Rename", &error),
            }
        })
    }

    pub fn remote_delete(&self, items: Vec<PathBuf>) -> Job {
        let remote = self.remote.clone();
        let token = CancelToken::new();
        let cancel = token.clone();
        let title = format!("Deleting {}", count(&items));
        self.job(title, Cancel::Ftp(token), None, move |meter| {
            for (index, item) in items.iter().enumerate() {
                meter.report(
                    || location::name(item),
                    Some(index as f32 / items.len() as f32),
                );
                let result = parse(item).and_then(|url| {
                    remote.with_client(&url, &cancel, |c| c.delete(&url.path, &cancel))
                });
                if let Err(error) = result {
                    return failed("Delete", &error);
                }
            }
            done("Deleted", 0, Vec::new())
        })
    }

    /// Copies items out of an archive into `folder`. With `launch` the first one is then
    /// opened with its app.
    pub fn extract_entries(&self, items: Vec<PathBuf>, folder: PathBuf, launch: bool) -> Job {
        let remote = self.remote.clone();
        let token = riles_archive::CancelToken::new();
        let cancel = token.clone();
        let title = format!("Extracting {}", count(&items));
        self.job(title, Cancel::Archive(token), None, move |meter| {
            let Some((archive, inner)) = selection(&items) else {
                return Outcome::default();
            };
            let options = ExtractOptions {
                password: remote.password(&archive),
                encoding: riles_archive::detect_encoding(&archive)
                    .ok()
                    .flatten()
                    .map(str::to_owned),
                ..Default::default()
            };
            let result = riles_archive::extract_entries(
                &archive,
                &inner,
                &folder,
                &options,
                &cancel,
                &mut |progress: &Progress| meter.archive(progress),
            );
            match result {
                Ok(extracted) => {
                    let launch = launch.then(|| extracted.files.first().cloned()).flatten();
                    let mut outcome = done(
                        "Extracted",
                        extracted.skipped.len(),
                        top_level(&folder, extracted.files),
                    );
                    outcome.launch = launch;
                    outcome
                }
                Err(
                    riles_archive::Error::PasswordRequired | riles_archive::Error::WrongPassword,
                ) => Outcome {
                    ask: Some(Ask::EntryPassword {
                        wrong: options.password.is_some(),
                        items,
                        folder,
                        launch,
                    }),
                    ..Default::default()
                },
                Err(riles_archive::Error::Cancelled) => Outcome {
                    notice: Some(
                        "Extraction cancelled; files already extracted were kept".to_owned(),
                    ),
                    ..Default::default()
                },
                Err(error) => Outcome::error(format!("Cannot extract: {error}")),
            }
        })
    }
}

pub type Shared = Arc<Remote>;
