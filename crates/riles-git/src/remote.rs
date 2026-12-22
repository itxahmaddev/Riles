//! Fetch, pull, push and sync.

use std::ffi::OsStr;
use std::path::Path;

use crate::error::{Error, Result};
use crate::{Op, run};

fn network(repo: &Path, args: &[&str], op: &Op<'_>) -> Result<()> {
    let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
    run::run(Some(repo), &args, op)
}

/// Fetches and prunes every remote. One unreachable remote does not stop the others;
/// the returned list holds the remotes that failed.
pub fn fetch(repo: &Path, op: &Op<'_>) -> Result<Vec<(String, Error)>> {
    let mut failed = Vec::new();
    for remote in crate::repo::remotes(repo)? {
        let args = [
            "fetch",
            "--prune",
            "--progress",
            "--no-recurse-submodules",
            "--",
            &remote,
        ];
        match network(repo, &args, op) {
            Ok(()) => {}
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Err(e) => failed.push((remote, e)),
        }
    }
    Ok(failed)
}

fn config(repo: &Path, key: &str) -> Result<Option<String>> {
    let out = run::query(repo, &["config", "--get", key])?;
    Ok(out.ok().then(|| out.stdout.trim().to_owned()))
}

fn current_branch(repo: &Path) -> Result<String> {
    let out = run::query(repo, &["symbolic-ref", "-q", "--short", "HEAD"])?;
    if out.ok() {
        Ok(out.stdout.trim().to_owned())
    } else {
        Err(Error::NoUpstream("HEAD is not on a branch".into()))
    }
}

/// Fetches the upstream and merges it (fast-forward when possible).
/// Conflicts are left in the working tree for the user to resolve.
pub fn pull(repo: &Path, op: &Op<'_>) -> Result<()> {
    let branch = current_branch(repo)?;
    if config(repo, &format!("branch.{branch}.merge"))?.is_none() {
        return Err(Error::NoUpstream(format!(
            "branch {branch} has no upstream to pull from"
        )));
    }
    let args = [
        "pull",
        "--no-rebase",
        "--ff",
        "--no-edit",
        "--prune",
        "--progress",
        "--no-recurse-submodules",
    ];
    network(repo, &args, op)
}

/// Pushes a local branch to its upstream, or to `origin` (which becomes its upstream).
/// Never forces.
pub fn push(repo: &Path, branch: &str, op: &Op<'_>) -> Result<()> {
    let local = format!("refs/heads/{branch}");
    if branch.starts_with('-')
        || !run::query(repo, &["show-ref", "--verify", "--quiet", &local])?.ok()
    {
        return Err(Error::InvalidInput("no such local branch"));
    }
    let remote = config(repo, &format!("branch.{branch}.remote"))?;
    let merge = config(repo, &format!("branch.{branch}.merge"))?;
    let mut args = vec!["push", "--progress", "--no-force-with-lease"];
    let (remote, target) = match (remote, merge) {
        (Some(remote), Some(merge)) if merge.starts_with("refs/") => (remote, merge),
        _ => {
            if !crate::repo::remotes(repo)?.iter().any(|r| r == "origin") {
                return Err(Error::NoUpstream("there is no remote named origin".into()));
            }
            args.push("--set-upstream");
            ("origin".to_owned(), local.clone())
        }
    };
    let refspec = format!("{local}:{target}");
    args.extend(["--", &remote, &refspec]);
    network(repo, &args, op)
}

/// [`pull`], then [`push`] only if the pull succeeded.
pub fn sync(repo: &Path, op: &Op<'_>) -> Result<()> {
    pull(repo, op)?;
    push(repo, &current_branch(repo)?, op)
}
