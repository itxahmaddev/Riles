//! End-to-end tests against throwaway local repositories only.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use riles_git::*;

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "riles-git-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        fn writable(dir: &Path) {
            for e in fs::read_dir(dir).into_iter().flatten().flatten() {
                let Ok(meta) = e.metadata() else { continue };
                if meta.is_dir() {
                    writable(&e.path());
                } else {
                    let mut p = meta.permissions();
                    #[allow(clippy::permissions_set_readonly_false)]
                    p.set_readonly(false);
                    let _ = fs::set_permissions(e.path(), p);
                }
            }
        }
        writable(&self.0);
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Isolates a test repository from the machine's global settings.
fn configure(dir: &Path) {
    for (k, v) in [
        ("user.name", "Tester"),
        ("user.email", "tester@example.invalid"),
        ("commit.gpgsign", "false"),
        ("core.autocrlf", "false"),
        ("core.hooksPath", "no-hooks"),
    ] {
        git(dir, &["config", k, v]);
    }
}

fn commit(dir: &Path, file: &str, text: &str) {
    let path = dir.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    git(dir, &["add", "."]);
    git(dir, &["commit", "-m", &format!("write {file}")]);
}

fn new_repo(t: &Temp) -> PathBuf {
    let dir = t.path("repo");
    init(&dir).unwrap();
    configure(&dir);
    git(&dir, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    dir
}

fn read(path: PathBuf) -> String {
    fs::read_to_string(path).unwrap()
}

#[test]
fn detection_status_and_history() {
    let t = Temp::new();
    let repo = new_repo(&t);
    assert_eq!(head(&repo).unwrap(), None);
    assert_eq!(last_commit(&repo, "").unwrap(), None);

    commit(&repo, "sub/a b.txt", "one");
    commit(&repo, ".gitignore", "out/\n");
    assert_eq!(discover(&repo.join("sub")).unwrap(), Some(repo.clone()));
    assert_eq!(discover(&t.0).unwrap(), None);
    assert_eq!(head_name(&repo).unwrap().as_deref(), Some("main"));
    assert_eq!(status(&repo).unwrap().of(""), ChangeKind::Unmodified);

    fs::write(repo.join("sub/a b.txt"), "two").unwrap();
    fs::write(repo.join("new.txt"), "n").unwrap();
    fs::create_dir(repo.join("out")).unwrap();
    fs::write(repo.join("out/x"), "x").unwrap();
    let s = status(&repo).unwrap();
    assert_eq!(s.of("sub"), ChangeKind::Modified);
    assert_eq!(s.of("new.txt"), ChangeKind::Untracked);
    assert_eq!(s.of("out"), ChangeKind::Ignored);

    let c = last_commit(&repo, "sub/a b.txt").unwrap().unwrap();
    assert_eq!(c.message, "write sub/a b.txt");
    assert_eq!(c.author, "Tester");
    let many = last_commits(&repo, &["sub", ".gitignore", "new.txt"]);
    assert_eq!(many[0].as_ref().unwrap().as_ref(), Some(&c));
    assert!(many[2].as_ref().unwrap().is_none());
}

#[test]
fn repository_filters_and_monitors_do_not_run_on_status() {
    let t = Temp::new();
    let repo = new_repo(&t);
    commit(&repo, ".gitattributes", "*.txt filter=evil\n");
    commit(&repo, "a.txt", "one");
    git(
        &repo,
        &["config", "filter.evil.clean", "echo>ran-filter; cat"],
    );
    git(&repo, &["config", "core.fsmonitor", "echo>ran-monitor"]);
    fs::write(repo.join("a.txt"), "two").unwrap();
    assert_eq!(status(&repo).unwrap().of("a.txt"), ChangeKind::Modified);
    assert!(!repo.join("ran-filter").exists());
    assert!(!repo.join("ran-monitor").exists());
}

#[test]
fn branches_never_lose_changes() {
    let t = Temp::new();
    let repo = new_repo(&t);
    commit(&repo, "f", "base\n");
    create_branch(&repo, "other", "main", Some(Changes::Keep)).unwrap();
    commit(&repo, "f", "other\n");
    switch_branch(&repo, "main", Changes::Keep).unwrap();

    for bad in ["-x", "a..b", "a b", "MAIN", "@{-1}", ""] {
        assert!(!is_valid_new_branch_name(&repo, bad).unwrap(), "{bad}");
    }
    assert!(switch_branch(&repo, "--detach", Changes::Keep).is_err());

    fs::write(repo.join("f"), "dirty\n").unwrap();
    assert!(matches!(
        switch_branch(&repo, "other", Changes::Keep),
        Err(Error::UncommittedChanges(_))
    ));
    assert_eq!(read(repo.join("f")), "dirty\n");

    // Carrying a conflicting change keeps it in the stash.
    assert!(matches!(
        switch_branch(&repo, "other", Changes::Bring),
        Err(Error::StashConflict(_))
    ));
    assert!(git(&repo, &["stash", "show", "-p"]).contains("+dirty"));
    assert!(matches!(
        switch_branch(&repo, "main", Changes::Keep),
        Err(Error::Conflicts(_))
    ));
    git(&repo, &["reset", "--hard"]);
    switch_branch(&repo, "main", Changes::Keep).unwrap();

    // Untracked files alone create no stash, so the older entry must stay put.
    fs::write(repo.join("u"), "u").unwrap();
    switch_branch(&repo, "other", Changes::Bring).unwrap();
    assert_eq!(git(&repo, &["stash", "list"]).lines().count(), 1);
    assert_eq!(head_name(&repo).unwrap().as_deref(), Some("other"));

    assert!(delete_branch(&repo, "other").is_err());
    switch_branch(&repo, "main", Changes::Keep).unwrap();
    assert!(matches!(
        delete_branch(&repo, "other"),
        Err(Error::NotMerged(_))
    ));
    let list = branches(&repo).unwrap();
    assert_eq!(list[0].name, "main");
    assert_eq!(list.len(), 2);
}

#[test]
fn clone_fetch_pull_push_sync() {
    let t = Temp::new();
    let origin = t.path("tool.git");
    git(&t.0, &["init", "--bare", "tool.git"]);
    git(&origin, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    let a = new_repo(&t);
    commit(&a, "f", "1"); // no newline: immune to a global autocrlf
    git(&a, &["remote", "add", "origin", origin.to_str().unwrap()]);
    let op = Op::default();
    push(&a, "main", &op).unwrap();
    assert_eq!(ahead_behind(&a).unwrap(), Some((0, 0)));
    assert_eq!(origin_repository_name(&a).unwrap().as_deref(), Some("tool"));

    let b = t.path("b");
    clone(origin.to_str().unwrap(), &b, &op).unwrap();
    configure(&b);

    commit(&a, "f", "2");
    push(&a, "main", &op).unwrap();
    assert!(fetch(&b, &op).unwrap().is_empty());
    assert_eq!(ahead_behind(&b).unwrap(), Some((0, 1)));
    assert_eq!(head(&b).unwrap().unwrap().behind, 1);

    commit(&b, "g", "g\n");
    assert!(matches!(push(&b, "main", &op), Err(Error::Rejected(_))));
    fs::write(b.join("f"), "local\n").unwrap();
    assert!(matches!(pull(&b, &op), Err(Error::UncommittedChanges(_))));
    assert_eq!(read(b.join("f")), "local\n");
    git(&b, &["checkout", "f"]);
    sync(&b, &op).unwrap();
    assert_eq!(ahead_behind(&b).unwrap(), Some((0, 0)));

    // Remote branches become local tracking branches.
    create_branch(&b, "feature/x", "main", Some(Changes::Keep)).unwrap();
    push(&b, "feature/x", &op).unwrap();
    fetch(&a, &op).unwrap();
    switch_branch(&a, "origin/feature/x", Changes::Keep).unwrap();
    assert_eq!(head_name(&a).unwrap().as_deref(), Some("feature/x"));
    assert_eq!(ahead_behind(&a).unwrap(), Some((0, 0)));

    git(
        &a,
        &["remote", "add", "gone", t.path("missing").to_str().unwrap()],
    );
    let failed = fetch(&a, &op).unwrap();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].0, "gone");

    git(&a, &["switch", "--detach"]);
    assert!(matches!(pull(&a, &op), Err(Error::NoUpstream(_))));
}

#[test]
fn clone_refusals_and_cancel() {
    let t = Temp::new();
    let target = t.path("c");
    let op = Op::default();
    assert!(clone("--upload-pack=calc", &target, &op).is_err());
    assert!(clone("ext::sh -c calc", &target, &op).is_err());
    assert!(!target.exists());

    let cancel = AtomicBool::new(true);
    let cancelled = Op {
        cancel: Some(&cancel),
        ..Op::default()
    };
    let src = new_repo(&t);
    let result = clone(src.to_str().unwrap(), &target, &cancelled);
    assert!(matches!(result, Err(Error::Cancelled)));
    assert!(!target.exists());

    // A folder that already had content is never deleted.
    fs::create_dir(&target).unwrap();
    fs::write(target.join("keep"), "k").unwrap();
    assert!(clone(src.to_str().unwrap(), &target, &op).is_err());
    assert_eq!(read(target.join("keep")), "k");
}
