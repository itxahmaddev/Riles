<p align="center">
  <img src="assets/riles.png" alt="Riles logo" width="128">
</p>

# Riles

Riles is a file manager for Windows, written in Rust with [egui](https://github.com/emilk/egui). The goal is a small, responsive app for browsing, searching and managing files.

> **Early version.** Riles is young and may have bugs or missing pieces. It works on your real files, so keep backups of anything important.

## Features

- Browse folders, with a drive sidebar
- Go back, forward and up
- Search the current folder and its subfolders
- Sort by name, date modified, type or size, with folders first
- Show or hide hidden files
- Create folders and rename items
- Copy, cut and paste; existing items are not overwritten
- Delete to the Recycle Bin

## Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| `Enter` | Open the selected item |
| `Backspace` | Go up one folder |
| `Alt` + `Left` / `Alt` + `Right` | Back / forward |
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
| `crates/riles-core` | The engine: folder listing, sorting, search and file operations. No UI code. |
| `crates/riles-app` | The egui desktop app; builds the `riles` binary. |
| `assets` | Logo, icon and the script that generates them. |

## Roadmap

None of these are available yet:

- [ ] Tabs
- [ ] File previews
- [ ] Tags
- [ ] Archive support
- [ ] Git integration
- [ ] FTP

## Contributing

Bug reports and pull requests are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md).

## Credits

Riles is inspired by the [Files app](https://github.com/files-community/Files) (MIT). Riles is an independent project and is not affiliated with or endorsed by Files Community. The Riles icon is adapted from the Files icon; rights to that artwork remain with its owners.

## License

The source code is released under the [MIT License](LICENSE). See [Credits](#credits) about the icon artwork.
