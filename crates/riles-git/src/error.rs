use std::fmt;

/// Why a git operation failed.
#[derive(Debug)]
pub enum Error {
    /// The `git` executable could not be started.
    GitUnavailable(std::io::Error),
    /// The remote refused the credentials, or none were available.
    Authentication(String),
    /// Local changes would be overwritten.
    UncommittedChanges(String),
    /// The working tree has unresolved merge conflicts.
    Conflicts(String),
    /// Restoring carried changes conflicted; they are still in the stash.
    StashConflict(String),
    /// A push was rejected, usually because the remote has newer commits.
    Rejected(String),
    /// The current branch has no upstream, or `HEAD` is detached.
    NoUpstream(String),
    /// The branch has commits that would be lost by deleting it.
    NotMerged(String),
    /// A user-supplied value was refused before reaching git.
    InvalidInput(&'static str),
    /// The caller cancelled the operation.
    Cancelled,
    /// Any other git failure, with credentials redacted.
    Other(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub(crate) fn spawn(e: std::io::Error) -> Self {
        Error::GitUnavailable(e)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::GitUnavailable(e) => write!(f, "could not run git: {e}"),
            Error::Authentication(m)
            | Error::UncommittedChanges(m)
            | Error::Conflicts(m)
            | Error::StashConflict(m)
            | Error::Rejected(m)
            | Error::NoUpstream(m)
            | Error::NotMerged(m)
            | Error::Other(m) => f.write_str(m),
            Error::InvalidInput(m) => f.write_str(m),
            Error::Cancelled => f.write_str("the operation was cancelled"),
        }
    }
}

impl std::error::Error for Error {}

pub(crate) fn classify(message: &str) -> Error {
    let message = message.trim().to_owned();
    let lower = message.to_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|n| lower.contains(n));
    if has(&[
        "authentication failed",
        "could not read username",
        "could not read password",
        "terminal prompts disabled",
        "permission denied (publickey",
        "returned error: 401",
        "returned error: 403",
    ]) {
        Error::Authentication(message)
    } else if has(&[
        "would be overwritten",
        "please commit your changes or stash",
    ]) {
        Error::UncommittedChanges(message)
    } else if has(&[
        "automatic merge failed",
        "unmerged files",
        "need to resolve your current index",
        "needs merge",
        "you have not concluded your merge",
    ]) {
        Error::Conflicts(message)
    } else if has(&["[rejected]", "[remote rejected]"]) {
        Error::Rejected(message)
    } else if has(&["not fully merged"]) {
        Error::NotMerged(message)
    } else {
        Error::Other(message)
    }
}

/// Removes `user:secret@` from any URL appearing in git's output.
pub(crate) fn redact(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("://") {
        let (head, tail) = rest.split_at(start + 3);
        out.push_str(head);
        let end = tail
            .find(|c: char| c.is_whitespace() || matches!(c, '/' | '\'' | '"'))
            .unwrap_or(tail.len());
        match tail[..end].rfind('@') {
            Some(at) => {
                out.push_str("***");
                rest = &tail[at..];
            }
            None => rest = tail,
        }
    }
    out.push_str(rest);
    out
}
