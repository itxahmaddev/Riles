//! Per-file status and last commit.

use std::collections::BTreeMap;
use std::path::Path;
use std::thread;

use crate::error::Result;
use crate::run;

/// State of a path relative to `HEAD`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    Unmodified,
    Added,
    Deleted,
    Modified,
    Renamed,
    TypeChanged,
    Untracked,
    Ignored,
    Conflicted,
}

/// Every changed path of one repository, read with a single git call.
#[derive(Debug, Default)]
pub struct Status {
    /// Keys are `/`-separated paths from the repository root.
    /// An ignored folder is listed once, with a trailing `/`.
    pub entries: BTreeMap<String, ChangeKind>,
}

impl Status {
    /// State of a file or folder; a folder takes the state of its first changed child.
    /// `""` means the whole repository.
    pub fn of(&self, path: &str) -> ChangeKind {
        let path = path.trim_end_matches('/');
        if let Some(kind) = self.entries.get(path) {
            return *kind;
        }
        let prefix = if path.is_empty() {
            String::new()
        } else {
            format!("{path}/")
        };
        let mut ignored = false;
        for (key, kind) in self.entries.range(prefix.clone()..) {
            if !key.starts_with(&prefix) {
                break;
            }
            match kind {
                ChangeKind::Ignored => ignored |= *key == prefix,
                kind => return *kind,
            }
        }
        let inside_ignored = path
            .match_indices('/')
            .any(|(i, _)| self.entries.get(&path[..=i]) == Some(&ChangeKind::Ignored));
        if ignored || inside_ignored {
            ChangeKind::Ignored
        } else {
            ChangeKind::Unmodified
        }
    }
}

/// Command-line overrides that switch off filter programs defined by the repository
/// itself. Filters from the user's global config (such as Git LFS) keep working.
fn filter_overrides(repo: &Path) -> Result<Vec<String>> {
    let out = run::query(
        repo,
        &[
            "config",
            "--show-scope",
            "--name-only",
            "--get-regexp",
            r"^filter\..*\.(clean|smudge|process)$",
        ],
    )?;
    let mut args = Vec::new();
    for line in out.stdout.lines() {
        let Some((scope, name)) = line.split_once('\t') else {
            continue;
        };
        if (scope == "local" || scope == "worktree")
            && let Some((filter, _)) = name.rsplit_once('.')
        {
            args.extend(["-c".to_owned(), format!("{name}=")]);
            args.extend(["-c".to_owned(), format!("{filter}.required=false")]);
        }
    }
    Ok(args)
}

/// Reads the status of the whole working tree.
pub fn status(repo: &Path) -> Result<Status> {
    let overrides = filter_overrides(repo)?;
    let mut args: Vec<&str> = overrides.iter().map(String::as_str).collect();
    args.extend([
        "status",
        "--porcelain=v1",
        "-z",
        "--untracked-files=all",
        "--ignored=matching",
        // Looking inside submodules would run git with their own configuration.
        "--ignore-submodules=dirty",
    ]);
    let text = run::query(repo, &args)?.into_result()?;
    Ok(parse(&text))
}

fn parse(text: &str) -> Status {
    let mut entries = BTreeMap::new();
    let mut fields = text.split('\0');
    while let Some(field) = fields.next() {
        let (Some(code), Some(path)) = (field.get(..2), field.get(3..)) else {
            continue;
        };
        let kind = match code {
            "??" => ChangeKind::Untracked,
            "!!" => ChangeKind::Ignored,
            "DD" | "AU" | "UD" | "UA" | "DU" | "AA" | "UU" => ChangeKind::Conflicted,
            c if c.contains('R') || c.contains('C') => {
                fields.next(); // the original path
                ChangeKind::Renamed
            }
            c if c.starts_with('A') => ChangeKind::Added,
            c if c.contains('D') => ChangeKind::Deleted,
            c if c.contains('T') => ChangeKind::TypeChanged,
            _ => ChangeKind::Modified,
        };
        entries.insert(path.to_owned(), kind);
    }
    Status { entries }
}

/// The newest commit that touched a path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub sha: String,
    pub author: String,
    /// Author date, seconds since the Unix epoch.
    pub time: i64,
    /// First line of the commit message.
    pub message: String,
}

/// Last commit for a `/`-separated path from the repository root (`""` for the whole
/// repository). `None` if the path is not in `HEAD`. Renames are not followed.
pub fn last_commit(repo: &Path, path: &str) -> Result<Option<Commit>> {
    let spec = if path.is_empty() { "." } else { path };
    let tracked = run::query(repo, &["ls-tree", "--name-only", "HEAD", "--", spec])?;
    if !tracked.ok() || tracked.stdout.is_empty() {
        return Ok(None);
    }
    let out = run::query(
        repo,
        &[
            "log",
            "-1",
            "--no-show-signature",
            "--format=%H%x00%an%x00%at%x00%s",
            "HEAD",
            "--",
            spec,
        ],
    )?
    .into_result()?;
    let mut f = out.trim_end_matches('\n').splitn(4, '\0');
    Ok(match (f.next(), f.next(), f.next(), f.next()) {
        (Some(sha), Some(author), Some(time), Some(message)) => Some(Commit {
            sha: sha.to_owned(),
            author: author.to_owned(),
            time: time.parse().unwrap_or_default(),
            message: message.to_owned(),
        }),
        _ => None,
    })
}

/// [`last_commit`] for many paths, in parallel. Results keep the order of `paths`.
pub fn last_commits(repo: &Path, paths: &[&str]) -> Vec<Result<Option<Commit>>> {
    let workers = thread::available_parallelism().map_or(4, |n| n.get().min(8));
    let mut results = Vec::with_capacity(paths.len());
    for chunk in paths.chunks(workers) {
        thread::scope(|scope| {
            let tasks: Vec<_> = chunk
                .iter()
                .map(|p| scope.spawn(move || last_commit(repo, p)))
                .collect();
            results.extend(tasks.into_iter().map(|t| t.join().expect("no panics")));
        });
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_states() {
        let s = parse(" M a/b.txt\0!! a/out/\0?? new\0R  to\0from\0!! logs/\0");
        assert_eq!(s.of("a"), ChangeKind::Modified);
        assert_eq!(s.of("a/out"), ChangeKind::Ignored);
        assert_eq!(s.of("a/out/x/y"), ChangeKind::Ignored);
        assert_eq!(s.of("logs"), ChangeKind::Ignored);
        assert_eq!(s.of("to"), ChangeKind::Renamed);
        assert_eq!(s.of("from"), ChangeKind::Unmodified);
        assert_eq!(s.of("ne"), ChangeKind::Unmodified);
        assert_ne!(s.of(""), ChangeKind::Unmodified);
    }
}
