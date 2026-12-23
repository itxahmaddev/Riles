//! Archives, Git, tags and recent files: what the app does with the engines.

use super::{Action, Dialog, RilesApp, pane};
use crate::data::Request;
use crate::jobs::{Ask, CompressRequest, ExtractRequest, ExtractTarget, GitTask, Outcome};
use crate::location;
use crate::tasks::Message;
use riles_archive::{CompressOptions, ExtractHere, Level, WriteFormat};
use riles_data::tags::Tag;
use riles_git::Changes;
use std::path::{Path, PathBuf};

pub enum ArchiveAction {
    /// Compress the selection straight away.
    Compress(WriteFormat),
    AskCompress,
    Start(CompressRequest),
    AskExtract,
    ExtractHere,
    ExtractSmart,
    ExtractToFolder,
    Extract(ExtractRequest),
}

pub enum GitAction {
    Fetch,
    Pull,
    Push,
    Sync,
    Init,
    AskClone,
    Clone {
        url: String,
        folder: PathBuf,
    },
    LoadBranches,
    /// Asks what to do with uncommitted changes, if there are any.
    AskSwitch(String),
    Switch {
        repo: PathBuf,
        branch: String,
        changes: Changes,
    },
    AskNewBranch,
    CreateBranch {
        repo: PathBuf,
        name: String,
        base: String,
        checkout: bool,
    },
    AskDeleteBranch(String),
    DeleteBranch {
        repo: PathBuf,
        branch: String,
    },
}

/// The "Create archive" dialog.
pub struct CompressForm {
    pub sources: Vec<PathBuf>,
    pub folder: PathBuf,
    pub name: String,
    pub format: WriteFormat,
    pub level: Level,
    pub password: String,
}

/// The "Extract files" dialog.
pub struct ExtractForm {
    pub archives: Vec<PathBuf>,
    pub folder: PathBuf,
    pub destination: String,
    pub encrypted: bool,
    pub password: String,
    /// Set when old zip names need an encoding.
    pub encoding: Option<String>,
    pub open_when_done: bool,
}

/// Paths compare as Windows compares them.
pub fn key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

/// The folder name a repository address gives, if it is safe to use as one.
fn repository_folder(url: &str) -> Option<String> {
    let name = riles_git::parse_repo_url(url)
        .map(|(_, name)| name)
        .or_else(|| {
            let url = url.trim().trim_end_matches(['/', '\\']);
            let name = url.rsplit(['/', '\\', ':']).next()?;
            Some(name.strip_suffix(".git").unwrap_or(name).to_owned())
        })?;
    let unsafe_name = name.is_empty()
        || name.chars().all(|c| c == '.')
        || name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']);
    (!unsafe_name).then_some(name)
}

impl RilesApp {
    /// Opens a file with its app and remembers it.
    pub(super) fn open_file(&mut self, file: PathBuf) {
        // Windows' own recent list is made of shortcuts, which are not worth remembering.
        if !file
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
        {
            self.tasks.data(Request::AddRecent(file.clone()));
        }
        self.tasks.open(file);
    }

    pub(super) fn save_view(&mut self) {
        let pane = self.pane();
        if !pane.is_virtual() {
            self.tasks.data(Request::SetLayout {
                folder: pane.current.clone(),
                layout: pane.layout,
                sorted_by: (pane.sort_key, pane.ascending),
            });
        }
    }

    /// A pane's folder has been listed: read what is not part of the listing.
    pub(super) fn listed(&mut self, id: u64) {
        let Some(pane) = self
            .tabs
            .iter_mut()
            .flat_map(|tab| &mut tab.panes)
            .find(|pane| pane.listing_id == id)
        else {
            return;
        };
        let items: Vec<PathBuf> = pane.entries.iter().map(|e| e.path.clone()).collect();
        if let Some(cancel) = pane.git_cancel.take() {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        if !pane.is_virtual() {
            pane.git_cancel = Some(self.tasks.git_info(id, pane.current.clone(), items.clone()));
        }
        if !location::is_remote(&pane.current) {
            self.tasks.read_tags(items);
        }
    }

    /// The tags on a file, in the order of the tag list.
    pub fn tags_of(&self, path: &Path) -> Vec<&Tag> {
        // Called for every row drawn; most users have tagged nothing.
        if self.file_tags.is_empty() {
            return Vec::new();
        }
        let Some((_, ids)) = self.file_tags.get(&key(path)) else {
            return Vec::new();
        };
        self.tags
            .iter()
            .filter(|tag| ids.contains(&tag.id))
            .collect()
    }

    /// The files with a tag, in a steady order.
    pub fn files_with_tag(&self, id: &str) -> Vec<&PathBuf> {
        let mut files: Vec<&PathBuf> = self
            .file_tags
            .values()
            .filter(|(_, ids)| ids.iter().any(|i| i == id))
            .map(|(path, _)| path)
            .collect();
        files.sort();
        files
    }

    /// The selected archives, if the selection is nothing but archive files.
    pub fn selected_archives(&self) -> Vec<PathBuf> {
        let mut archives = Vec::new();
        for entry in self.pane().selected() {
            if entry.is_dir || !riles_archive::is_archive_path(&entry.path) {
                return Vec::new();
            }
            archives.push(entry.path.clone());
        }
        archives
    }

    /// Where new archives and extracted files go: the folder shown, or in search results
    /// and tag views the folder of the first item.
    fn output_folder(&self, first: &Path) -> Option<PathBuf> {
        let pane = self.pane();
        if pane.search.is_none() && !pane.is_virtual() {
            Some(pane.current.clone())
        } else {
            first.parent().map(Path::to_path_buf)
        }
    }

    fn start_compress(&mut self, request: CompressRequest) {
        let job = self.tasks.compress(request);
        self.jobs.push(job);
    }

    fn start_extract(&mut self, request: ExtractRequest) {
        let job = self.tasks.extract(request);
        self.jobs.push(job);
    }

    fn extract_here(&mut self, mode: ExtractHere) {
        let archives = self.selected_archives();
        let Some(folder) = archives.first().and_then(|a| self.output_folder(a)) else {
            return;
        };
        self.start_extract(ExtractRequest {
            archives,
            folder,
            target: ExtractTarget::Here(mode),
            password: None,
            encoding: None,
            open_when_done: false,
        });
    }

    pub(super) fn archive(&mut self, action: ArchiveAction) {
        match action {
            ArchiveAction::Compress(format) => {
                let sources = self.pane().selected_paths();
                let Some(folder) = sources.first().and_then(|s| self.output_folder(s)) else {
                    return;
                };
                let name = riles_archive::archive_name_for(&sources);
                self.start_compress(CompressRequest {
                    sources,
                    folder,
                    name,
                    options: CompressOptions {
                        format,
                        ..Default::default()
                    },
                });
            }
            ArchiveAction::AskCompress => {
                let sources = self.pane().selected_paths();
                let Some(folder) = sources.first().and_then(|s| self.output_folder(s)) else {
                    return;
                };
                self.dialog = Some(Dialog::Compress(CompressForm {
                    name: riles_archive::archive_name_for(&sources),
                    sources,
                    folder,
                    format: WriteFormat::Zip,
                    level: Level::Normal,
                    password: String::new(),
                }));
            }
            ArchiveAction::Start(request) => self.start_compress(request),
            ArchiveAction::AskExtract => {
                let archives = self.selected_archives();
                if !archives.is_empty() {
                    self.tasks.probe(archives);
                }
            }
            ArchiveAction::ExtractHere => self.extract_here(ExtractHere::Here),
            ArchiveAction::ExtractSmart => self.extract_here(ExtractHere::Smart),
            ArchiveAction::ExtractToFolder => self.extract_here(ExtractHere::ChildFolder),
            ArchiveAction::Extract(request) => self.start_extract(request),
        }
    }

    /// Starts a Git job, one at a time for each repository.
    fn start_git(&mut self, task: GitTask, folder: PathBuf) {
        if self
            .jobs
            .iter()
            .any(|job| job.repo.as_ref() == Some(&folder))
        {
            self.error = Some("Git is still busy with this repository".to_owned());
            return;
        }
        let job = self.tasks.git(task, folder);
        self.jobs.push(job);
    }

    pub(super) fn git(&mut self, action: GitAction) {
        let info = self.pane().git.clone();
        let folder = (!self.pane().is_virtual()).then(|| self.pane().current.clone());
        let repo = info.as_ref().map(|info| info.repo.clone());
        let head = info
            .as_ref()
            .and_then(|info| info.branch.as_ref())
            .map(|b| b.name.clone());
        match action {
            GitAction::Fetch | GitAction::Pull | GitAction::Push | GitAction::Sync => {
                let Some(repo) = repo else {
                    self.error = Some("This folder is not in a Git repository".to_owned());
                    return;
                };
                let task = match action {
                    GitAction::Fetch => GitTask::Fetch,
                    GitAction::Pull => GitTask::Pull,
                    GitAction::Sync => GitTask::Sync,
                    _ => match head {
                        Some(branch) => GitTask::Push(branch),
                        None => {
                            self.error = Some("There is nothing to push yet".to_owned());
                            return;
                        }
                    },
                };
                self.start_git(task, repo);
            }
            GitAction::Init => match folder {
                Some(folder) if repo.is_none() => self.start_git(GitTask::Init, folder),
                _ => self.error = Some("This folder cannot be initialized".to_owned()),
            },
            GitAction::AskClone => {
                if let Some(folder) = folder {
                    self.dialog = Some(Dialog::Clone {
                        url: String::new(),
                        folder,
                    });
                }
            }
            GitAction::Clone { url, folder } => {
                let url = url.trim().to_owned();
                match repository_folder(&url) {
                    // Git itself refuses a folder that already has something in it.
                    Some(name) => {
                        let target = folder.join(name);
                        self.start_git(GitTask::Clone { url, target }, folder);
                    }
                    None => self.error = Some("That is not a repository address".to_owned()),
                }
            }
            GitAction::LoadBranches => {
                if let Some(repo) = repo {
                    self.tasks.git_branches(repo);
                }
            }
            GitAction::AskSwitch(branch) => {
                let Some(info) = info else {
                    return;
                };
                if info.has_changes() {
                    self.dialog = Some(Dialog::SwitchBranch {
                        repo: info.repo,
                        branch,
                    });
                } else {
                    let task = GitTask::Switch {
                        branch,
                        changes: Changes::Keep,
                    };
                    self.start_git(task, info.repo);
                }
            }
            GitAction::Switch {
                repo,
                branch,
                changes,
            } => self.start_git(GitTask::Switch { branch, changes }, repo),
            GitAction::AskNewBranch => match (repo, head) {
                (Some(repo), Some(base)) => {
                    self.tasks.git_branches(repo.clone());
                    self.dialog = Some(Dialog::NewBranch {
                        repo,
                        name: String::new(),
                        base,
                        checkout: true,
                    });
                }
                _ => self.error = Some("There is no branch to start from here".to_owned()),
            },
            GitAction::CreateBranch {
                repo,
                name,
                base,
                checkout,
            } => self.start_git(
                GitTask::CreateBranch {
                    name,
                    base,
                    checkout,
                },
                repo,
            ),
            GitAction::AskDeleteBranch(branch) => {
                if let Some(repo) = repo {
                    self.dialog = Some(Dialog::DeleteBranch { repo, branch });
                }
            }
            GitAction::DeleteBranch { repo, branch } => {
                self.start_git(GitTask::DeleteBranch(branch), repo);
            }
        }
    }

    /// The files each open tag view should list, by tab and pane.
    fn tag_views(&self) -> Vec<(usize, usize, Vec<PathBuf>)> {
        let mut views = Vec::new();
        for (t, tab) in self.tabs.iter().enumerate() {
            for (p, pane) in tab.panes.iter().enumerate() {
                let Some(name) = pane::tag_name(&pane.current) else {
                    continue;
                };
                let mut files: Vec<PathBuf> = self
                    .tags
                    .iter()
                    .filter(|tag| tag.name.eq_ignore_ascii_case(name))
                    .flat_map(|tag| self.files_with_tag(&tag.id))
                    .cloned()
                    .collect();
                files.sort();
                views.push((t, p, files));
            }
        }
        views
    }

    /// Shows the next question a job asked, once no other box is open.
    pub(super) fn next_question(&mut self) {
        if self.dialog.is_none()
            && let Some((ask, text)) = self.asks.pop_front()
        {
            self.dialog = Some(Dialog::Job(ask, text));
        }
    }

    fn job_done(&mut self, id: u64, outcome: Outcome) {
        self.jobs.retain(|job| job.id != id);
        if let Some(ask) = outcome.ask {
            self.asks.push_back((ask, String::new()));
        }
        if outcome.error.is_some() {
            self.error = outcome.error;
        }
        // Show what changed.
        self.icons.refresh();
        let focused = (self.active, self.tab().focused);
        for (t, tab) in self.tabs.iter_mut().enumerate() {
            for (p, pane) in tab.panes.iter_mut().enumerate() {
                pane.columns.clear();
                if pane.search.is_some() {
                    continue;
                }
                if (t, p) == focused
                    && outcome
                        .created
                        .iter()
                        .any(|path| path.parent() == Some(pane.current.as_path()))
                {
                    pane.select_when_listed.clone_from(&outcome.created);
                }
                pane.reload(&self.tasks);
            }
        }
        if let Some(file) = outcome.launch {
            self.tasks.open(file);
        }
        if let Some(folder) = outcome.open {
            self.apply(Action::NewTabAt(folder));
        }
        if outcome.notice.is_some() {
            self.notice = outcome.notice;
        }
    }

    pub(super) fn handle_extra(&mut self, message: Message) {
        match message {
            Message::Data(data) => {
                let shown = self.tag_views();
                self.tags = data.tags;
                self.pins = data.pinned;
                self.recent_files = data.recent;
                self.file_tags = data
                    .tagged
                    .into_iter()
                    .map(|(path, ids)| (key(&path), (path, ids)))
                    .collect();
                // Tag views list again only when their files changed.
                for ((t, p, before), (_, _, after)) in shown.into_iter().zip(self.tag_views()) {
                    if before != after {
                        self.tabs[t].panes[p].reload(&self.tasks);
                    }
                }
            }
            Message::FolderView { id, view } => {
                let default = self.settings.layout;
                let tasks = &self.tasks;
                let Some(pane) = self
                    .tabs
                    .iter_mut()
                    .flat_map(|tab| &mut tab.panes)
                    .find(|pane| pane.view_request == id)
                else {
                    return;
                };
                pane.view_request = 0;
                // Columns span folders, so walking through them keeps that layout.
                if pane.layout == crate::settings::Layout::Columns {
                    return;
                }
                let (layout, sort_key, ascending) = view
                    .map_or((default, riles_core::SortKey::Name, true), |view| {
                        (view.layout, view.sort_key, view.ascending)
                    });
                if pane.layout != layout {
                    pane.set_layout(layout, tasks);
                }
                if (pane.sort_key, pane.ascending) != (sort_key, ascending) {
                    pane.sort_key = sort_key;
                    pane.ascending = ascending;
                    pane.sort();
                }
            }
            Message::Repo { id, info } => {
                for pane in self.tabs.iter_mut().flat_map(|tab| &mut tab.panes) {
                    if pane.listing_id == id {
                        if info.is_none() {
                            pane.commits.clear();
                        }
                        if pane.git.as_ref().map(|g| &g.repo) != info.as_ref().map(|g| &g.repo) {
                            pane.branches = None;
                        }
                        pane.git.clone_from(&info);
                    }
                }
            }
            Message::Commits { id, found } => {
                for pane in self.tabs.iter_mut().flat_map(|tab| &mut tab.panes) {
                    if pane.listing_id == id {
                        pane.commits.extend(found.clone());
                    }
                }
            }
            Message::Branches { repo, list } => {
                for pane in self.tabs.iter_mut().flat_map(|tab| &mut tab.panes) {
                    if pane.git.as_ref().is_some_and(|g| g.repo == repo) {
                        pane.branches = Some(list.clone());
                    }
                }
            }
            Message::JobProgress {
                id,
                detail,
                fraction,
            } => {
                if let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) {
                    job.detail = detail;
                    job.fraction = fraction;
                }
            }
            Message::JobDone { id, outcome } => self.job_done(id, *outcome),
            Message::Probed {
                archives,
                encrypted,
                encoding,
            } => {
                let Some(first) = archives.first() else {
                    return;
                };
                let Some(folder) = self.output_folder(first) else {
                    return;
                };
                let destination = match archives.as_slice() {
                    [one] => folder.join(riles_archive::child_folder_name(one)),
                    _ => folder.clone(),
                };
                if self.dialog.is_none() {
                    self.dialog = Some(Dialog::Extract(ExtractForm {
                        destination: destination.display().to_string(),
                        archives,
                        folder,
                        encrypted,
                        password: String::new(),
                        encoding,
                        open_when_done: false,
                    }));
                }
            }
            Message::GoTo(folder) => self.apply(Action::Navigate(folder)),
            Message::Opened(path) => self.tasks.data(Request::AddRecent(path)),
            _ => {}
        }
    }

    /// The questions jobs ask, answered.
    pub fn answer(ask: Ask, password: String) -> Option<Action> {
        match ask {
            Ask::Password { mut request, .. } => {
                request.password = Some(password);
                Some(Action::Archive(ArchiveAction::Extract(request)))
            }
            Ask::EntryPassword {
                items,
                folder,
                launch,
                ..
            } => {
                // Remembered, so the listing and later copies use it too.
                let (archive, _) = location::in_archive(items.first()?)?;
                Some(Action::UnlockAndExtract {
                    archive,
                    password,
                    items,
                    folder,
                    launch,
                })
            }
            Ask::Unreadable { mut request, .. } => {
                request.options.unreadable = riles_archive::Unreadable::Skip;
                Some(Action::Archive(ArchiveAction::Start(request)))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn repository_folder_names() {
        let name = super::repository_folder;
        assert_eq!(name("https://github.com/me/tool.git"), Some("tool".into()));
        assert_eq!(name("git@host:me/tool"), Some("tool".into()));
        assert_eq!(name("https://host/.."), None);
        assert_eq!(name(""), None);
    }
}
