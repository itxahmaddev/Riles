//! The commands offered by the command palette.

use crate::app::{Action, ArchiveAction, GitAction};
use crate::settings::Layout;
use riles_archive::WriteFormat;

pub struct Command {
    pub name: &'static str,
    pub shortcut: &'static str,
    pub action: fn() -> Action,
}

macro_rules! commands {
    ($(($name:literal, $shortcut:literal, $action:expr)),* $(,)?) => {
        pub const COMMANDS: &[Command] = &[
            $(Command { name: $name, shortcut: $shortcut, action: || $action }),*
        ];
    };
}

commands![
    ("New tab", "Ctrl+T", Action::NewTab),
    ("Duplicate tab", "Ctrl+Shift+K", Action::DuplicateTab),
    ("Close tab", "Ctrl+W", Action::CloseCurrentTab),
    ("Close all tabs", "Ctrl+Shift+W", Action::CloseAllTabs),
    ("Reopen closed tab", "Ctrl+Shift+T", Action::ReopenTab),
    ("Next tab", "Ctrl+Tab", Action::CycleTab(1)),
    ("Previous tab", "Ctrl+Shift+Tab", Action::CycleTab(-1)),
    ("New window", "Ctrl+N", Action::NewWindow),
    ("Back", "Alt+Left", Action::Back),
    ("Forward", "Alt+Right", Action::Forward),
    ("Up one folder", "Alt+Up", Action::Up),
    ("Refresh", "F5", Action::Refresh),
    ("Edit path", "Ctrl+L", Action::EditPath),
    ("Search", "Ctrl+F", Action::FocusSearch),
    ("New folder", "Ctrl+Shift+N", Action::AskNewFolder),
    ("New text document", "", Action::AskNewFile),
    ("Cut", "Ctrl+X", Action::Cut),
    ("Copy", "Ctrl+C", Action::Copy),
    ("Paste", "Ctrl+V", Action::Paste),
    ("Copy path", "Ctrl+Shift+C", Action::CopyPath),
    ("Rename", "F2", Action::AskRename),
    ("Delete", "Del", Action::Trash),
    ("Select all", "Ctrl+A", Action::SelectAll),
    ("Undo", "Ctrl+Z", Action::Undo),
    ("Redo", "Ctrl+Y", Action::Redo),
    (
        "Compress to ZIP",
        "",
        Action::Archive(ArchiveAction::Compress(WriteFormat::Zip))
    ),
    (
        "Compress to 7z",
        "",
        Action::Archive(ArchiveAction::Compress(WriteFormat::SevenZip))
    ),
    (
        "Create archive",
        "",
        Action::Archive(ArchiveAction::AskCompress)
    ),
    (
        "Extract files",
        "Ctrl+E",
        Action::Archive(ArchiveAction::AskExtract)
    ),
    (
        "Extract here",
        "",
        Action::Archive(ArchiveAction::ExtractHere)
    ),
    (
        "Extract here (smart)",
        "Ctrl+Shift+E",
        Action::Archive(ArchiveAction::ExtractSmart)
    ),
    (
        "Extract to new folder",
        "",
        Action::Archive(ArchiveAction::ExtractToFolder)
    ),
    ("Git: Fetch", "", Action::Git(GitAction::Fetch)),
    ("Git: Pull", "", Action::Git(GitAction::Pull)),
    ("Git: Push", "", Action::Git(GitAction::Push)),
    ("Git: Sync", "", Action::Git(GitAction::Sync)),
    (
        "Git: Initialize repository",
        "",
        Action::Git(GitAction::Init)
    ),
    (
        "Git: Clone repository",
        "",
        Action::Git(GitAction::AskClone)
    ),
    ("Git: New branch", "", Action::Git(GitAction::AskNewBranch)),
    ("Invert selection", "", Action::InvertSelection),
    ("Clear selection", "Esc", Action::ClearSelection),
    ("Properties", "Alt+Enter", Action::Properties),
    (
        "Layout: Details",
        "Ctrl+Shift+1",
        Action::SetLayout(Layout::Details)
    ),
    (
        "Layout: List",
        "Ctrl+Shift+2",
        Action::SetLayout(Layout::List)
    ),
    (
        "Layout: Grid",
        "Ctrl+Shift+4",
        Action::SetLayout(Layout::Grid)
    ),
    (
        "Layout: Columns",
        "Ctrl+Shift+5",
        Action::SetLayout(Layout::Columns)
    ),
    ("Increase size", "Ctrl++", Action::IconSize(1)),
    ("Decrease size", "Ctrl+-", Action::IconSize(-1)),
    ("Toggle sidebar", "Ctrl+B", Action::ToggleSidebar),
    ("Toggle toolbar", "Ctrl+Shift+B", Action::ToggleToolbar),
    ("Toggle details pane", "Ctrl+Alt+I", Action::ToggleInfoPane),
    ("Toggle dual pane", "Ctrl+Shift+S", Action::ToggleDualPane),
    (
        "Focus other pane",
        "Ctrl+Shift+Right",
        Action::FocusOtherPane
    ),
    ("Close active pane", "Ctrl+Alt+W", Action::CloseActivePane),
    ("Show hidden items", "Ctrl+H", Action::ToggleHidden),
    ("Filter items", "Ctrl+Shift+F", Action::ToggleFilter),
    ("Open terminal", "Ctrl+`", Action::OpenTerminal),
    (
        "Toggle light and dark theme",
        "Ctrl+Alt+T",
        Action::ToggleTheme
    ),
    ("Full screen", "F11", Action::ToggleFullScreen),
    ("Settings", "Ctrl+,", Action::OpenSettings),
];

/// Commands whose name contains every word of `query`.
pub fn matching(query: &str) -> Vec<&'static Command> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    COMMANDS
        .iter()
        .filter(|c| {
            let name = c.name.to_lowercase();
            words.iter().all(|w| name.contains(w))
        })
        .collect()
}
