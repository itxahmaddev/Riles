//! What a folder's repository looks like. Only local, read only queries: nothing here talks
//! to a remote, and opening a folder never fetches.

use crate::tasks::{Message, Tasks};
use riles_git::{Branch, ChangeKind, Commit, Status};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Last commits are read for this many items; each costs a Git process.
const MAX_COMMITS: usize = 500;

#[derive(Clone)]
pub struct RepoInfo {
    pub repo: PathBuf,
    /// `None` before the first commit.
    pub branch: Option<Branch>,
    pub status: Arc<Status>,
}

impl RepoInfo {
    /// The path as Git writes it, from the repository root.
    pub fn relative(&self, path: &Path) -> Option<String> {
        relative(&self.repo, path)
    }

    pub fn state(&self, path: &Path) -> ChangeKind {
        self.relative(path)
            .map_or(ChangeKind::Unmodified, |p| self.status.of(&p))
    }

    /// Changes to tracked files, which switching branches has to deal with.
    pub fn has_changes(&self) -> bool {
        self.status
            .entries
            .values()
            .any(|kind| !matches!(kind, ChangeKind::Untracked | ChangeKind::Ignored))
    }
}

fn relative(repo: &Path, path: &Path) -> Option<String> {
    let rest = path.strip_prefix(repo).ok()?;
    Some(rest.to_string_lossy().replace('\\', "/"))
}

pub fn label(kind: ChangeKind) -> &'static str {
    match kind {
        ChangeKind::Unmodified => "",
        ChangeKind::Added => "Added",
        ChangeKind::Deleted => "Deleted",
        ChangeKind::Modified => "Modified",
        ChangeKind::Renamed => "Renamed",
        ChangeKind::TypeChanged => "Type changed",
        ChangeKind::Untracked => "Untracked",
        ChangeKind::Ignored => "Ignored",
        ChangeKind::Conflicted => "Conflicted",
    }
}

fn inspect(folder: &Path) -> riles_git::Result<Option<RepoInfo>> {
    let Some(repo) = riles_git::discover(folder)? else {
        return Ok(None);
    };
    Ok(Some(RepoInfo {
        branch: riles_git::head(&repo)?,
        status: Arc::new(riles_git::status(&repo)?),
        repo,
    }))
}

impl Tasks {
    /// Sends the repository state of `folder`, then the last commit of each item.
    pub fn git_info(&self, id: u64, folder: PathBuf, items: Vec<PathBuf>) -> Arc<AtomicBool> {
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        self.spawn(move |reply| {
            let info = match inspect(&folder) {
                Ok(info) => info,
                Err(error) => {
                    reply.send(Message::Error(format!("Git: {error}")));
                    None
                }
            };
            let repo = info.as_ref().map(|info| info.repo.clone());
            reply.send(Message::Repo { id, info });
            let Some(repo) = repo else {
                return;
            };
            let paths: Vec<(PathBuf, String)> = items
                .into_iter()
                .take(MAX_COMMITS)
                .filter_map(|path| {
                    let name = relative(&repo, &path)?;
                    Some((path, name))
                })
                .collect();
            for chunk in paths.chunks(16) {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let names: Vec<&str> = chunk.iter().map(|(_, name)| name.as_str()).collect();
                let found: HashMap<PathBuf, Commit> = riles_git::last_commits(&repo, &names)
                    .into_iter()
                    .zip(chunk)
                    .filter_map(|(commit, (path, _))| Some((path.clone(), commit.ok()??)))
                    .collect();
                reply.send(Message::Commits { id, found });
            }
        });
        cancel
    }

    pub fn git_branches(&self, repo: PathBuf) {
        self.spawn(move |reply| match riles_git::branches(&repo) {
            Ok(list) => reply.send(Message::Branches { repo, list }),
            Err(error) => reply.send(Message::Error(format!("Git: {error}"))),
        });
    }
}
