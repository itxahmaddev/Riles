//! Long running work that shows progress and can be cancelled: archives and Git.
//! Each job has its own thread.

use crate::tasks::{Message, Reply, Tasks};
use riles_archive::{
    CancelToken, CompressOptions, Error, ExtractHere, ExtractOptions, Progress, Unreadable,
};
use riles_git::{Changes, Op};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

const PROGRESS_EVERY: Duration = Duration::from_millis(100);

/// How to stop a job.
#[derive(Clone)]
pub enum Cancel {
    Archive(CancelToken),
    Git(Arc<AtomicBool>),
    Ftp(riles_ftp::CancelToken),
    /// Short local Git commands run to the end.
    No,
}

impl Cancel {
    pub fn cancel(&self) {
        match self {
            Self::Archive(token) => token.cancel(),
            Self::Git(flag) => flag.store(true, Ordering::Relaxed),
            Self::Ftp(token) => token.cancel(),
            Self::No => {}
        }
    }
}

/// A job as the status center shows it.
pub struct Job {
    pub id: u64,
    pub title: String,
    pub detail: String,
    pub fraction: Option<f32>,
    pub cancel: Cancel,
    /// The repository a Git job works on; only one at a time.
    pub repo: Option<PathBuf>,
}

#[derive(Default)]
pub struct Outcome {
    /// Said in the status bar.
    pub notice: Option<String>,
    pub error: Option<String>,
    /// Items that now exist, to be selected.
    pub created: Vec<PathBuf>,
    /// The job stopped to ask the user something.
    pub ask: Option<Ask>,
    /// A folder to show.
    pub open: Option<PathBuf>,
    /// A file to open with its app.
    pub launch: Option<PathBuf>,
}

impl Outcome {
    pub fn error(text: impl Into<String>) -> Self {
        Self {
            error: Some(text.into()),
            ..Default::default()
        }
    }
}

pub enum Ask {
    Password {
        request: ExtractRequest,
        wrong: bool,
    },
    Unreadable {
        request: CompressRequest,
        skipped: Vec<PathBuf>,
    },
    /// The password of an archive that items are being copied out of.
    EntryPassword {
        items: Vec<PathBuf>,
        folder: PathBuf,
        launch: bool,
        wrong: bool,
    },
}

#[derive(Clone)]
pub struct CompressRequest {
    pub sources: Vec<PathBuf>,
    pub folder: PathBuf,
    pub name: String,
    pub options: CompressOptions,
}

#[derive(Clone)]
pub enum ExtractTarget {
    Here(ExtractHere),
    /// A folder the user chose. Several archives each get their own folder in it.
    Into(PathBuf),
}

#[derive(Clone)]
pub struct ExtractRequest {
    pub archives: Vec<PathBuf>,
    /// The folder "here" refers to.
    pub folder: PathBuf,
    pub target: ExtractTarget,
    pub password: Option<String>,
    pub encoding: Option<String>,
    pub open_when_done: bool,
}

pub enum GitTask {
    Fetch,
    Pull,
    Push(String),
    Sync,
    Init,
    Clone {
        url: String,
        target: PathBuf,
    },
    Switch {
        branch: String,
        changes: Changes,
    },
    CreateBranch {
        name: String,
        base: String,
        checkout: bool,
    },
    DeleteBranch(String),
}

impl GitTask {
    pub fn title(&self) -> String {
        match self {
            Self::Fetch => "Fetching".to_owned(),
            Self::Pull => "Pulling".to_owned(),
            Self::Push(branch) => format!("Pushing {branch}"),
            Self::Sync => "Syncing".to_owned(),
            Self::Init => "Initializing a repository".to_owned(),
            Self::Clone { url, .. } => format!("Cloning {url}"),
            Self::Switch { branch, .. } => format!("Switching to {branch}"),
            Self::CreateBranch { name, .. } => format!("Creating branch {name}"),
            Self::DeleteBranch(name) => format!("Deleting branch {name}"),
        }
    }

    fn cancellable(&self) -> bool {
        matches!(
            self,
            Self::Fetch | Self::Pull | Self::Push(_) | Self::Sync | Self::Clone { .. }
        )
    }
}

/// Sends progress at most a few times a second.
pub struct Meter<'a> {
    reply: &'a Reply,
    id: u64,
    last: Mutex<Instant>,
}

impl<'a> Meter<'a> {
    fn new(reply: &'a Reply, id: u64) -> Self {
        Self {
            reply,
            id,
            last: Mutex::new(Instant::now() - PROGRESS_EVERY),
        }
    }

    pub fn report(&self, detail: impl FnOnce() -> String, fraction: Option<f32>) {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if last.elapsed() >= PROGRESS_EVERY {
            *last = Instant::now();
            self.reply.send(Message::JobProgress {
                id: self.id,
                detail: detail(),
                fraction,
            });
        }
    }

    pub fn archive(&self, progress: &Progress) {
        let fraction = (progress.total_bytes > 0)
            .then(|| progress.processed_bytes as f32 / progress.total_bytes as f32);
        self.report(|| progress.current.clone(), fraction);
    }
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn compress(request: CompressRequest, cancel: &CancelToken, meter: &Meter) -> Outcome {
    if request.options.unreadable == Unreadable::Fail {
        match riles_archive::find_unreadable(&request.sources, cancel) {
            Ok(skipped) if !skipped.is_empty() => {
                return Outcome {
                    ask: Some(Ask::Unreadable { request, skipped }),
                    ..Default::default()
                };
            }
            Ok(_) => {}
            Err(error) => return failed("Compression", &error),
        }
    }
    let result = riles_archive::compress(
        &request.sources,
        &request.folder,
        &request.name,
        &request.options,
        cancel,
        &mut |progress| meter.archive(progress),
    );
    match result {
        Ok(report) => Outcome {
            notice: Some(match report.skipped.len() {
                0 => format!("Created {}", name_of(&report.archive)),
                n => format!(
                    "Created {}; {n} items were left out",
                    name_of(&report.archive)
                ),
            }),
            created: vec![report.archive],
            ..Default::default()
        },
        Err(error) => failed("Compression", &error),
    }
}

fn failed(what: &str, error: &Error) -> Outcome {
    match error {
        Error::Cancelled => Outcome {
            notice: Some(format!("{what} cancelled")),
            ..Default::default()
        },
        _ => Outcome::error(format!("{what} failed: {error}")),
    }
}

/// Extracts one archive and returns what now exists in the folder shown, and the folder
/// the files are in.
fn extract_one(
    request: &ExtractRequest,
    archive: &Path,
    several: bool,
    cancel: &CancelToken,
    meter: &Meter,
) -> Result<(Vec<PathBuf>, PathBuf, usize), Error> {
    let options = ExtractOptions {
        password: request.password.clone(),
        encoding: request.encoding.clone(),
        ..Default::default()
    };
    // Asked before any folder is made.
    if options.password.is_none() && riles_archive::is_encrypted(archive)? {
        return Err(Error::PasswordRequired);
    }
    let progress = &mut |progress: &Progress| meter.archive(progress);
    let report = match &request.target {
        ExtractTarget::Here(mode) => riles_archive::extract_here(
            archive,
            &request.folder,
            *mode,
            &options,
            cancel,
            progress,
        )?,
        ExtractTarget::Into(folder) => {
            let destination = if several {
                std::fs::create_dir_all(folder)?;
                riles_archive::unique_dir(folder, &riles_archive::child_folder_name(archive))?
            } else {
                folder.clone()
            };
            let new = several || !folder.exists();
            let result = riles_archive::extract(archive, &destination, &options, cancel, progress);
            // A failure must not leave empty folders behind.
            if result.is_err() && new {
                riles_archive::remove_empty_folders(&destination);
            }
            result?
        }
    };
    // The new folder, or the top level items that were written into an existing one.
    let mut created: Vec<PathBuf> = if report.destination == request.folder {
        report
            .files
            .iter()
            .filter_map(|file| {
                let top = file
                    .strip_prefix(&request.folder)
                    .ok()?
                    .components()
                    .next()?;
                Some(request.folder.join(top))
            })
            .collect()
    } else {
        vec![report.destination.clone()]
    };
    created.sort();
    created.dedup();
    Ok((created, report.destination, report.skipped.len()))
}

fn extract(mut request: ExtractRequest, cancel: &CancelToken, meter: &Meter) -> Outcome {
    let several = request.archives.len() > 1;
    let mut outcome = Outcome::default();
    let mut skipped = 0;
    let mut destination = None;
    while let Some(archive) = request.archives.first().cloned() {
        match extract_one(&request, &archive, several, cancel, meter) {
            Ok((created, folder, left_out)) => {
                outcome.created.extend(created);
                destination = Some(folder);
                skipped += left_out;
                request.archives.remove(0);
            }
            Err(Error::PasswordRequired) => {
                let wrong = request.password.is_some();
                outcome.ask = Some(Ask::Password { request, wrong });
                return outcome;
            }
            Err(Error::WrongPassword) if request.password.is_some() => {
                outcome.ask = Some(Ask::Password {
                    request,
                    wrong: true,
                });
                return outcome;
            }
            Err(Error::Cancelled) => {
                outcome.notice =
                    Some("Extraction cancelled; files already extracted were kept".to_owned());
                return outcome;
            }
            Err(error) => {
                outcome.error = Some(format!("Cannot extract {}: {error}", name_of(&archive)));
                return outcome;
            }
        }
    }
    outcome.notice = Some(match skipped {
        0 => "Extracted".to_owned(),
        n => format!("Extracted; {n} links or items were skipped"),
    });
    if request.open_when_done {
        outcome.open = destination;
    }
    outcome
}

fn git(task: GitTask, folder: &Path, cancel: &AtomicBool, meter: &Meter) -> Outcome {
    let progress = |p: riles_git::Progress| {
        meter.report(
            || format!("{} {}%", p.phase, p.percent),
            Some(f32::from(p.percent) / 100.0),
        );
    };
    let op = Op {
        cancel: Some(cancel),
        progress: Some(&progress),
    };
    let done = |text: &str| Outcome {
        notice: Some(text.to_owned()),
        ..Default::default()
    };
    let title = task.title();
    let result = match task {
        GitTask::Fetch => riles_git::fetch(folder, &op).map(|failed| {
            if failed.is_empty() {
                return done("Fetched");
            }
            let list: Vec<_> = failed
                .iter()
                .map(|(remote, error)| format!("{remote}: {error}"))
                .collect();
            Outcome::error(format!("Could not fetch {}", list.join("; ")))
        }),
        GitTask::Pull => riles_git::pull(folder, &op).map(|()| done("Pulled")),
        GitTask::Push(branch) => riles_git::push(folder, &branch, &op).map(|()| done("Pushed")),
        GitTask::Sync => riles_git::sync(folder, &op).map(|()| done("Synced")),
        GitTask::Init => riles_git::init(folder).map(|()| done("Repository created")),
        GitTask::Clone { url, target } => riles_git::clone(&url, &target, &op).map(|()| Outcome {
            created: vec![target],
            ..done("Cloned")
        }),
        GitTask::Switch { branch, changes } => {
            riles_git::switch_branch(folder, &branch, changes).map(|()| done("Switched branch"))
        }
        GitTask::CreateBranch {
            name,
            base,
            checkout,
        } => riles_git::create_branch(folder, &name, &base, checkout.then_some(Changes::Keep))
            .map(|()| done("Branch created")),
        GitTask::DeleteBranch(name) => {
            riles_git::delete_branch(folder, &name).map(|()| done("Branch deleted"))
        }
    };
    result.unwrap_or_else(|error| match error {
        riles_git::Error::Cancelled => done("Cancelled"),
        _ => Outcome::error(format!("{title} failed: {error}")),
    })
}

impl Tasks {
    pub fn job(
        &self,
        title: String,
        cancel: Cancel,
        repo: Option<PathBuf>,
        work: impl FnOnce(&Meter) -> Outcome + Send + 'static,
    ) -> Job {
        let id = self.next_id();
        self.spawn(move |reply| {
            let outcome = work(&Meter::new(reply, id));
            reply.send(Message::JobDone {
                id,
                outcome: Box::new(outcome),
            });
        });
        Job {
            id,
            title,
            detail: String::new(),
            fraction: None,
            cancel,
            repo,
        }
    }

    pub fn compress(&self, request: CompressRequest) -> Job {
        let token = CancelToken::new();
        let cancel = token.clone();
        let title = format!("Compressing to {}", request.name);
        self.job(title, Cancel::Archive(token), None, move |meter| {
            compress(request, &cancel, meter)
        })
    }

    pub fn extract(&self, request: ExtractRequest) -> Job {
        let token = CancelToken::new();
        let cancel = token.clone();
        let title = match request.archives.as_slice() {
            [one] => format!("Extracting {}", name_of(one)),
            many => format!("Extracting {} archives", many.len()),
        };
        self.job(title, Cancel::Archive(token), None, move |meter| {
            extract(request, &cancel, meter)
        })
    }

    /// `folder` is the repository root, or the folder for init and clone.
    pub fn git(&self, task: GitTask, folder: PathBuf) -> Job {
        let flag = Arc::new(AtomicBool::new(false));
        let cancel = flag.clone();
        let handle = if task.cancellable() {
            Cancel::Git(flag)
        } else {
            Cancel::No
        };
        self.job(task.title(), handle, Some(folder.clone()), move |meter| {
            git(task, &folder, &cancel, meter)
        })
    }
}
