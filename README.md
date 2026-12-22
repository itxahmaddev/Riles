<p align="center">
  <img src="assets/riles.png" alt="Riles logo" width="128">
</p>

# Riles

Riles is a file manager for Windows, written in Rust with [egui](https://github.com/emilk/egui). The goal is a small, responsive app for browsing, searching and managing files.

> **Early version.** Riles is young and may have bugs or missing pieces. It works on your real files, so keep backups of anything important.

## Features

- Tabs, breadcrumb path bar, command palette and dual pane
- Home page with quick access, drives and recent files
- Details, List, Grid and Columns layouts, with a preview pane
- Search the current folder and its subfolders
- Compress to ZIP or 7z (with a password if wanted) and extract ZIP, 7z, TAR and GZ archives, with progress and cancel
- Git: branch and changes in the status bar, status and last commit columns, fetch, pull, push, sync, init, clone, and creating, switching and deleting branches. Uses your installed `git`; opening a folder never fetches
- Tags on files and folders, with a sidebar section, tag views and a Home widget
- Pinned folders, recent files and a layout and sort order remembered for each folder
- Undo and redo of rename, copy, move, create and delete to the Recycle Bin
- Light and dark themes, saved settings
- Create, rename, copy, cut, paste and delete to the Recycle Bin; existing items are not overwritten, and an item that cannot go to the Recycle Bin is left in place

## Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| `Enter` | Open the selected item |
| `Backspace` / `Alt` + `Left` | Back |
| `Alt` + `Right` | Forward |
| `Alt` + `Up` | Up one folder |
| `Ctrl` + `L` | Edit the path |
| `Ctrl` + `Shift` + `P` | Command palette |
| `F2` | Rename |
| `Delete` | Move to the Recycle Bin |
| `Ctrl` + `C` / `X` / `V` | Copy / cut / paste |
| `Ctrl` + `Shift` + `N` | New folder |
| `Ctrl` + `Z` / `Y` | Undo / redo |
| `Ctrl` + `E` | Extract files |
| `Ctrl` + `Shift` + `E` | Extract here (smart) |
| `F5` | Refresh |

## Build from source

Git features need [Git](https://git-scm.com/) on your `PATH`.

You need Windows, a recent stable [Rust toolchain](https://rustup.rs/) and the Microsoft C++ Build Tools.

```powershell
# From the root of your clone
cargo run --release -p riles
```

To build the executable without running it:

```powershell
cargo build --release
```

The result is `target\release\riles.exe`.

## Project layout

| Path | Contents |
| --- | --- |
| `crates/riles-core` | Folder listing, sorting, search and file operations |
| `crates/riles-app` | The egui desktop app; builds the `riles` binary |
| `crates/riles-archive` | ZIP, 7z, TAR and GZ engine |
| `crates/riles-git` | Git engine, driving the installed `git` |
| `crates/riles-data` | Tags, pins, recents, folder layouts and undo history |
| `assets` | Logo, icon and the script that generates them |

## Roadmap

Riles does not yet have everything Files has. [docs/PARITY.md](docs/PARITY.md) lists features one by one (sections outside archives, undo, tags and Git predate the latest changes). Still missing from the app:

- [ ] Browsing inside archives; choosing split size for new archives
- [ ] Creating, editing and deleting tags; tag search and grouping
- [ ] Progress and cancel for copy, move and delete
- [ ] Permanent delete and browsing the Recycle Bin
- [ ] GitHub sign-in (Git uses your own credential helper or SSH key)
- [ ] Drag and drop, and file copy/paste with Explorer
- [ ] Explorer context menus and Open/Save dialogs
- [ ] FTP and cloud features

## Contributing

Bug reports and pull requests are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md).

## Credits

Riles is inspired by the [Files app](https://github.com/files-community/Files) (MIT). Riles is an independent project and is not affiliated with or endorsed by Files Community. The Riles icon is adapted from the Files icon; rights to that artwork remain with its owners. See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for ported material.

## License

The source code is released under the [MIT License](LICENSE). See [Credits](#credits) about the icon artwork.
