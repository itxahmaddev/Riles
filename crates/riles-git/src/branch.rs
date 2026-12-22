//! Current branch, ahead/behind, listing, creating, switching and deleting.

use std::path::Path;

use crate::error::{Error, Result};
use crate::run;

const MAX_BRANCHES: usize = 30;
const NO_BRANCH: &str = "(no branch)";

/// A local or remote-tracking branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branch {
    /// Friendly name, e.g. `main` or `origin/main`.
    pub name: String,
    pub is_head: bool,
    pub is_remote: bool,
    pub ahead: u32,
    pub behind: u32,
}

/// What to do with uncommitted changes when switching. Nothing is ever discarded.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Changes {
    /// Plain `git switch`: unrelated changes come along, conflicting ones stop the switch.
    #[default]
    Keep,
    /// Stash the changes and leave them in the stash.
    Stash,
    /// Stash, switch, then restore on the new branch.
    Bring,
}

/// The checked-out branch name; `None` before the first commit or outside a repository.
pub fn head_name(repo: &Path) -> Result<Option<String>> {
    if !run::query(repo, &["rev-parse", "-q", "--verify", "HEAD"])?.ok() {
        return Ok(None);
    }
    let out = run::query(repo, &["symbolic-ref", "-q", "--short", "HEAD"])?;
    Ok(Some(if out.ok() {
        out.stdout.trim().to_owned()
    } else {
        NO_BRANCH.to_owned()
    }))
}

/// The current branch with its ahead/behind counts.
pub fn head(repo: &Path) -> Result<Option<Branch>> {
    let Some(name) = head_name(repo)? else {
        return Ok(None);
    };
    let (ahead, behind) = ahead_behind(repo)?.unwrap_or_default();
    Ok(Some(Branch {
        name,
        is_head: true,
        is_remote: false,
        ahead,
        behind,
    }))
}

/// `(ahead, behind)` of `HEAD` against its upstream; `None` without an upstream.
pub fn ahead_behind(repo: &Path) -> Result<Option<(u32, u32)>> {
    let out = run::query(
        repo,
        &["rev-list", "--left-right", "--count", "HEAD...@{upstream}"],
    )?;
    if !out.ok() {
        return Ok(None);
    }
    let mut n = out.stdout.split_whitespace().map(str::parse::<u32>);
    Ok(match (n.next(), n.next()) {
        (Some(Ok(a)), Some(Ok(b))) => Some((a, b)),
        _ => None,
    })
}

fn all_branches(repo: &Path) -> Result<Vec<Branch>> {
    let text = run::query(
        repo,
        &[
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(refname)%00%(HEAD)%00%(upstream:track,nobracket)%00%(symref)",
            "refs/heads",
            "refs/remotes",
        ],
    )?
    .into_result()?;
    Ok(text.lines().filter_map(parse_ref).collect())
}

fn parse_ref(line: &str) -> Option<Branch> {
    let mut f = line.split('\0');
    let (refname, head, track, symref) = (f.next()?, f.next()?, f.next()?, f.next()?);
    if !symref.is_empty() {
        return None; // e.g. origin/HEAD
    }
    let (name, is_remote) = match refname.strip_prefix("refs/heads/") {
        Some(name) => (name, false),
        None => (refname.strip_prefix("refs/remotes/")?, true),
    };
    let count = |key: &str| {
        track
            .split(", ")
            .find_map(|p| p.strip_prefix(key)?.trim().parse().ok())
            .unwrap_or(0)
    };
    Some(Branch {
        name: name.to_owned(),
        is_head: head == "*",
        is_remote,
        ahead: count("ahead"),
        behind: count("behind"),
    })
}

/// The current branch first, then the 30 most recent local and 30 most recent remote ones.
pub fn branches(repo: &Path) -> Result<Vec<Branch>> {
    let (mut local, mut remote) = (0, 0);
    let mut list = all_branches(repo)?;
    list.retain(|b| {
        let n = if b.is_remote { &mut remote } else { &mut local };
        *n += 1;
        b.is_head || *n <= MAX_BRANCHES
    });
    list.sort_by_key(|b| !b.is_head);
    Ok(list)
}

/// Whether `name` is well formed and not already used (ignoring case).
pub fn is_valid_new_branch_name(repo: &Path, name: &str) -> Result<bool> {
    // `@{...}` would be expanded by git into another branch name.
    if name.is_empty() || name.starts_with('-') || name == "HEAD" || name.contains("@{") {
        return Ok(false);
    }
    if !run::query(repo, &["check-ref-format", "--branch", name])?.ok() {
        return Ok(false);
    }
    let lower = name.to_lowercase();
    Ok(!all_branches(repo)?
        .iter()
        .any(|b| b.name.to_lowercase() == lower))
}

fn find(repo: &Path, name: &str) -> Result<Branch> {
    all_branches(repo)?
        .into_iter()
        .find(|b| b.name == name)
        .ok_or(Error::InvalidInput("no such branch"))
}

fn full_ref(branch: &Branch) -> String {
    let kind = if branch.is_remote { "remotes" } else { "heads" };
    format!("refs/{kind}/{}", branch.name)
}

/// Creates `name` from the branch `based_on`, optionally switching to it.
pub fn create_branch(
    repo: &Path,
    name: &str,
    based_on: &str,
    checkout: Option<Changes>,
) -> Result<()> {
    if !is_valid_new_branch_name(repo, name)? {
        return Err(Error::InvalidInput(
            "the branch name is invalid or already used",
        ));
    }
    let base = full_ref(&find(repo, based_on)?);
    run::git(repo, &["branch", "--no-track", name, &base])?;
    match checkout {
        Some(changes) => switch_branch(repo, name, changes),
        None => Ok(()),
    }
}

/// Switches to a branch. A remote branch switches to the local branch of the same name,
/// creating a tracking branch if there is none.
pub fn switch_branch(repo: &Path, name: &str, changes: Changes) -> Result<()> {
    let target = find(repo, name)?;
    let mut args = vec!["switch".to_owned(), "--no-guess".to_owned()];
    if target.is_remote {
        let remote = crate::repo::remotes(repo)?
            .into_iter()
            .filter(|r| name.starts_with(&format!("{r}/")))
            .max_by_key(String::len)
            .ok_or(Error::InvalidInput("the branch has no remote"))?;
        let local = &name[remote.len() + 1..];
        if local.starts_with('-') {
            return Err(Error::InvalidInput("the branch name is not valid"));
        }
        if all_branches(repo)?
            .iter()
            .any(|b| !b.is_remote && b.name == local)
        {
            args.push(local.to_owned());
        } else {
            args.extend(["--track", "-c", local].map(str::to_owned));
            args.push(full_ref(&target));
        }
    } else if name.starts_with('-') {
        return Err(Error::InvalidInput("the branch name is not valid"));
    } else {
        args.push(name.to_owned());
    }

    if !run::git(repo, &["ls-files", "--unmerged"])?.is_empty() {
        return Err(Error::Conflicts(
            "resolve the merge conflicts before switching branches".into(),
        ));
    }

    let stashed = changes != Changes::Keep && stash(repo)?;
    if let Err(error) = run::git(repo, &args) {
        if stashed {
            restore(repo)?;
        }
        return Err(error);
    }
    if stashed && changes == Changes::Bring {
        restore(repo)?;
    }
    Ok(())
}

/// Stashes tracked changes; returns whether an entry was actually created.
fn stash(repo: &Path) -> Result<bool> {
    let top = || run::query(repo, &["rev-parse", "-q", "--verify", "refs/stash"]);
    let before = top()?.stdout;
    run::git(repo, &["stash", "push"])?;
    Ok(top()?.stdout != before)
}

fn restore(repo: &Path) -> Result<()> {
    // git keeps the stash entry whenever popping fails, so nothing is lost.
    run::git(repo, &["stash", "pop", "--index"])
        .or_else(|_| run::git(repo, &["stash", "pop"]))
        .map(drop)
        .map_err(|e| Error::StashConflict(format!("your changes are kept in the stash: {e}")))
}

/// Deletes a local branch. Refuses the current branch and unmerged work ([`Error::NotMerged`]).
pub fn delete_branch(repo: &Path, name: &str) -> Result<()> {
    let branch = find(repo, name)?;
    if branch.is_head || branch.is_remote || name.starts_with('-') {
        return Err(Error::InvalidInput("this branch cannot be deleted"));
    }
    run::git(repo, &["branch", "-d", name]).map(drop)
}
