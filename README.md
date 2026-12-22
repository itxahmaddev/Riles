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
- Light and dark themes, saved settings
- Create, rename, copy, cut, paste and delete to the Recycle Bin; existing items are not overwritten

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
| `F5` | Refresh |

## Build from source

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
| `crates/riles-archive` | ZIP and 7z engine (not yet used by the app) |
| `crates/riles-git` | Git engine (not yet used by the app) |
| `crates/riles-data` | Tags, pins, recents and undo history (not yet used by the app) |
| `assets` | Logo, icon and the script that generates them |

## Roadmap

Riles does not yet have everything Files has. [docs/PARITY.md](docs/PARITY.md) lists features one by one (it predates the latest interface update). Still missing from the app:

- [ ] Archive, Git, tag and undo/redo support in the interface
- [ ] Drag and drop, and file copy/paste with Explorer
- [ ] Explorer context menus and Open/Save dialogs
- [ ] FTP and cloud features

## Contributing

Bug reports and pull requests are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md).

## Credits

Riles is inspired by the [Files app](https://github.com/files-community/Files) (MIT). Riles is an independent project and is not affiliated with or endorsed by Files Community. The Riles icon is adapted from the Files icon; rights to that artwork remain with its owners. See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for ported material.

## License

The source code is released under the [MIT License](LICENSE). See [Credits](#credits) about the icon artwork.
