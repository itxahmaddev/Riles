//! The only place that starts `git`.
//!
//! Credentials are left entirely to the installed git (credential helper, SSH agent):
//! this crate never reads, asks for, stores or logs them. Error text is redacted.

use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use crate::error::{Error, Result, classify, redact};
use crate::{Op, Progress};

/// Variables that would silently redirect a command to another repository.
const INHERITED: &[&str] = &[
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_NAMESPACE",
];

/// Settings for queries that run automatically while the user browses, so that opening
/// a folder cannot execute commands configured inside an untrusted repository.
const QUIET: &[&str] = &[
    "--no-optional-locks",
    "-c",
    "core.fsmonitor=false",
    "-c",
    "core.hooksPath=/dev/null",
];

fn command(dir: Option<&Path>) -> Command {
    let mut cmd = Command::new("git");
    if let Some(dir) = dir {
        cmd.current_dir(dir);
    }
    for var in INHERITED {
        cmd.env_remove(var);
    }
    cmd.env("LC_ALL", "C")
        // Never block on a terminal prompt; graphical credential helpers still work.
        .env("GIT_TERMINAL_PROMPT", "0")
        // Also rejects `ext::` and other transports that run arbitrary commands.
        .env("GIT_ALLOW_PROTOCOL", "file:git:http:https:ssh")
        .env("GIT_LITERAL_PATHSPECS", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd
}

pub(crate) struct Output {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl Output {
    pub fn ok(&self) -> bool {
        self.code == Some(0)
    }

    pub fn into_result(self) -> Result<String> {
        if self.ok() {
            Ok(self.stdout)
        } else {
            Err(classify(&redact(&format!(
                "{}{}",
                self.stderr, self.stdout
            ))))
        }
    }
}

/// Runs a short local command.
pub(crate) fn output<S: AsRef<std::ffi::OsStr>>(dir: Option<&Path>, args: &[S]) -> Result<Output> {
    let out = command(dir).args(args).output().map_err(Error::spawn)?;
    Ok(Output {
        code: out.status.code(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    })
}

pub(crate) fn git<S: AsRef<std::ffi::OsStr>>(dir: &Path, args: &[S]) -> Result<String> {
    output(Some(dir), args)?.into_result()
}

/// Runs a read-only query with repository hooks and monitors disabled.
pub(crate) fn query(dir: &Path, args: &[&str]) -> Result<Output> {
    let all: Vec<&str> = QUIET.iter().chain(args).copied().collect();
    output(Some(dir), &all)
}

/// Runs a long command (network or hooks) with progress and cancellation.
pub(crate) fn run(dir: Option<&Path>, args: &[&std::ffi::OsStr], op: &Op<'_>) -> Result<()> {
    if op.cancelled() {
        return Err(Error::Cancelled);
    }
    let mut child = command(dir).args(args).spawn().map_err(Error::spawn)?;
    let mut stdout = child.stdout.take().expect("piped");
    let stderr = child.stderr.take().expect("piped");
    let done = AtomicBool::new(false);

    thread::scope(|scope| {
        let out = scope.spawn(move || {
            let mut text = Vec::new();
            let _ = stdout.read_to_end(&mut text);
            String::from_utf8_lossy(&text).into_owned()
        });
        let err = scope.spawn(|| read_progress(stderr, op));
        let watcher = scope.spawn(|| {
            while !done.load(Ordering::Acquire) {
                if op.cancelled() {
                    kill_tree(&mut child);
                    break;
                }
                thread::sleep(Duration::from_millis(30));
            }
            child.wait()
        });
        // The pipes close once git and its helpers have exited.
        let stdout = out.join().unwrap_or_default();
        let stderr = err.join().unwrap_or_default();
        done.store(true, Ordering::Release);
        let status = watcher
            .join()
            .map_err(|_| Error::Other("git watcher failed".into()))?
            .map_err(Error::spawn)?;
        if status.success() {
            Ok(())
        } else if op.cancelled() {
            Err(Error::Cancelled)
        } else {
            Err(classify(&redact(&format!("{stderr}{stdout}"))))
        }
    })
}

/// Kills git together with the transport and helper processes it started.
fn kill_tree(child: &mut Child) {
    let id = child.id().to_string();
    #[cfg(windows)]
    let mut killer = {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new("taskkill");
        c.args(["/T", "/F", "/PID", &id])
            .creation_flags(0x0800_0000);
        c
    };
    #[cfg(unix)]
    let mut killer = {
        let mut c = Command::new("kill");
        c.args(["-TERM", "--", &format!("-{id}")]);
        c
    };
    let _ = killer.stdout(Stdio::null()).stderr(Stdio::null()).status();
    let _ = child.kill();
}

fn read_progress(mut pipe: impl Read, op: &Op<'_>) -> String {
    let mut all = Vec::new();
    let mut line = Vec::new();
    let mut buf = [0u8; 4096];
    while let Ok(n) = pipe.read(&mut buf) {
        if n == 0 {
            break;
        }
        for &b in &buf[..n] {
            if b != b'\r' && b != b'\n' {
                line.push(b);
                continue;
            }
            match parse_progress(&String::from_utf8_lossy(&line)) {
                Some(p) => {
                    if let Some(report) = op.progress {
                        report(p);
                    }
                }
                None => {
                    all.extend_from_slice(&line);
                    all.push(b'\n');
                }
            }
            line.clear();
        }
    }
    all.extend_from_slice(&line);
    String::from_utf8_lossy(&all).into_owned()
}

/// Parses lines such as `Receiving objects:  45% (9/20)`.
pub(crate) fn parse_progress(line: &str) -> Option<Progress> {
    let line = line.strip_prefix("remote: ").unwrap_or(line);
    let (phase, rest) = line.split_once(':')?;
    let (percent, _) = rest.trim_start().split_once('%')?;
    Some(Progress {
        phase: phase.trim().to_owned(),
        percent: percent.parse().ok().filter(|p| *p <= 100)?,
    })
}
