//! Git features for Riles, driven by the installed `git` command.
//!
//! Using the user's own git keeps their credential helper, SSH keys and settings working;
//! this crate never handles secrets. Nothing is forced or discarded. All functions block,
//! so call them off the UI thread. `repo` arguments are the root returned by [`discover`].
//!
//! Note that fetch, pull, push and switching honour the repository's own hooks and
//! settings, like git on the command line: only run them when the user asks.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};

mod branch;
mod error;
mod remote;
mod repo;
mod run;
mod status;

pub use branch::{
    Branch, Changes, ahead_behind, branches, create_branch, delete_branch, head, head_name,
    is_valid_new_branch_name, switch_branch,
};
pub use error::{Error, Result};
pub use remote::{fetch, pull, push, sync};
pub use repo::{clone, discover, init, origin_repository_name, parse_repo_url, remotes};
pub use status::{ChangeKind, Commit, Status, last_commit, last_commits, status};

/// Progress of one phase of a network operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    /// Git's own label, such as `Receiving objects`.
    pub phase: String,
    /// 0 to 100 within that phase.
    pub percent: u8,
}

/// Optional cancellation and progress reporting; `Op::default()` uses neither.
#[derive(Clone, Copy, Default)]
pub struct Op<'a> {
    pub cancel: Option<&'a AtomicBool>,
    pub progress: Option<&'a (dyn Fn(Progress) + Sync)>,
}

impl Op<'_> {
    fn cancelled(&self) -> bool {
        self.cancel.is_some_and(|c| c.load(Ordering::Relaxed))
    }
}

impl fmt::Debug for Op<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Op")
            .field("cancel", &self.cancel)
            .field("progress", &self.progress.is_some())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_and_parses() {
        assert_eq!(
            error::redact("fatal: 'https://u:tok@h.com/r' and https://h.com/a@b"),
            "fatal: 'https://***@h.com/r' and https://h.com/a@b"
        );
        let p = run::parse_progress("remote: Counting objects:  45% (9/20)").unwrap();
        assert_eq!((p.phase.as_str(), p.percent), ("Counting objects", 45));
        assert!(run::parse_progress("fatal: nope").is_none());
    }
}
