//! Detection, initialisation and cloning.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{Error, Result};
use crate::{Op, run};

/// Finds the working tree containing `path`, ignoring the filesystem root as Files does.
///
/// Folders without a `.git` entry above them cost no process launch.
pub fn discover(path: &Path) -> Result<Option<PathBuf>> {
    for dir in path.ancestors().filter(|d| d.parent().is_some()) {
        if !dir.join(".git").exists() {
            continue;
        }
        let out = run::query(dir, &["rev-parse", "--is-inside-work-tree"])?;
        if out.ok() && out.stdout.trim() == "true" {
            return Ok(Some(dir.to_path_buf()));
        }
        // Surface git's ownership protection instead of hiding the repository.
        if out.stderr.contains("dubious ownership") {
            out.into_result()?;
        }
    }
    Ok(None)
}

/// Repository name taken from the first remote's URL.
pub fn origin_repository_name(repo: &Path) -> Result<Option<String>> {
    let remotes = remotes(repo)?;
    let Some(remote) = remotes
        .iter()
        .find(|r| *r == "origin")
        .or_else(|| remotes.first())
    else {
        return Ok(None);
    };
    let out = run::query(repo, &["config", "--get", &format!("remote.{remote}.url")])?;
    let url = out.stdout.trim().trim_end_matches(['/', '\\']);
    let name = url.rsplit(['/', '\\', ':']).next().unwrap_or_default();
    let name = name.strip_suffix(".git").unwrap_or(name);
    Ok((!name.is_empty()).then(|| name.to_owned()))
}

/// Names of the configured remotes.
pub fn remotes(repo: &Path) -> Result<Vec<String>> {
    let text = run::query(repo, &["remote"])?.into_result()?;
    Ok(text.lines().map(str::to_owned).collect())
}

/// Creates a repository in `path`. Existing history is left untouched.
pub fn init(path: &Path) -> Result<()> {
    if path.as_os_str().is_empty() {
        return Err(Error::InvalidInput("the folder is empty"));
    }
    let args: [&OsStr; 3] = ["init".as_ref(), "--".as_ref(), path.as_os_str()];
    run::output(None, &args)?.into_result().map(drop)
}

/// Splits a GitHub or GitLab address into its clean HTTPS URL and repository name.
pub fn parse_repo_url(url: &str) -> Option<(String, String)> {
    let mut rest = url.trim();
    for prefix in ["https://", "http://", "www."] {
        if rest
            .get(..prefix.len())
            .is_some_and(|p| p.eq_ignore_ascii_case(prefix))
        {
            rest = &rest[prefix.len()..];
        }
    }
    let mut parts = rest.split('/');
    let (host, user, repo) = (parts.next()?, parts.next()?, parts.next()?);
    let host = host.to_ascii_lowercase();
    let repo = repo.split(['?', '#']).next()?;
    let repo = repo.strip_suffix(".git").unwrap_or(repo);
    let known = host == "github.com" || host == "gitlab.com";
    (known && !user.is_empty() && !repo.is_empty())
        .then(|| (format!("https://{host}/{user}/{repo}"), repo.to_owned()))
}

/// Refuses URLs that could be read as options or would save a secret in `.git/config`.
fn check_url(url: &str) -> Result<()> {
    if url.is_empty() || url.starts_with('-') || url.contains(['\0', '\n', '\r']) {
        return Err(Error::InvalidInput("the repository address is not valid"));
    }
    if let Some((scheme, rest)) = url.split_once("://") {
        let authority = rest.split('/').next().unwrap_or_default();
        if let Some((user, _)) = authority.rsplit_once('@') {
            let web = scheme.to_ascii_lowercase().starts_with("http");
            let token = ["ghp_", "gho_", "ghs_", "github_pat_", "glpat-"]
                .iter()
                .any(|p| user.starts_with(p));
            if token || user.contains(':') || (web && user.starts_with("oauth")) {
                return Err(Error::InvalidInput(
                    "remove the password or token from the address; git will ask for it",
                ));
            }
        }
    }
    Ok(())
}

/// Clones `url` into `target`, which must be missing or empty.
///
/// A cancelled or failed clone removes `target` only if this call created it.
pub fn clone(url: &str, target: &Path, op: &Op<'_>) -> Result<()> {
    check_url(url)?;
    if target.as_os_str().is_empty() {
        return Err(Error::InvalidInput("the destination folder is empty"));
    }
    let existed = fs::symlink_metadata(target).is_ok();
    let args: [&OsStr; 5] = [
        "clone".as_ref(),
        "--progress".as_ref(),
        "--".as_ref(),
        url.as_ref(),
        target.as_os_str(),
    ];
    let result = run::run(None, &args, op);
    if result.is_err() && !existed {
        remove_partial(target);
    }
    result
}

/// Deletes a partial clone without following links out of it.
fn remove_partial(path: &Path) {
    fn writable(dir: &Path) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                writable(&entry.path());
            } else if meta.is_file() && meta.permissions().readonly() {
                let mut perms = meta.permissions();
                #[allow(clippy::permissions_set_readonly_false)]
                perms.set_readonly(false);
                let _ = fs::set_permissions(entry.path(), perms);
            }
        }
    }
    if fs::symlink_metadata(path).is_ok_and(|m| m.is_dir()) {
        writable(path);
        let _ = fs::remove_dir_all(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repo_urls() {
        assert_eq!(
            parse_repo_url("www.GitHub.com/me/tool.git/"),
            Some(("https://github.com/me/tool".into(), "tool".into()))
        );
        assert_eq!(parse_repo_url("https://example.com/me/tool"), None);
        assert_eq!(parse_repo_url("https://github.com/me"), None);
    }

    #[test]
    fn unsafe_addresses() {
        for bad in [
            "--upload-pack=x",
            "",
            "https://u:secret@host/r",
            "https://ghp_abc@github.com/a/b",
        ] {
            assert!(check_url(bad).is_err(), "{bad}");
        }
        check_url("git@github.com:a/b.git").unwrap();
        check_url("https://me@dev.azure.com/o/p").unwrap();
    }
}
