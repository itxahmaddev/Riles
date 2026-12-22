# Third-party notices

## Files

Riles is a Rust reimplementation inspired by the
[Files app](https://github.com/files-community/Files). Riles is an independent project and is
not affiliated with or endorsed by Files Community.

The Files repository contains source under two licenses, MIT and MPL-2.0, stated in the header
of each file. The material listed here comes from MIT-licensed files.

| In Riles | Taken from Files | License |
| --- | --- | --- |
| `crates/riles-app/src/icon_data.rs` (icon path data) | `src/Files.App.Controls/ThemedIcon/Styles/Icons.*.xaml` | MIT |
| `crates/riles-app/src/theme.rs` (some colors and sizes) | `src/Files.App/App.xaml`, `src/Files.App.Controls/ThemedIcon/ThemedIcon.ThemeResources.xaml` | MIT |
| `crates/riles-data/src/tags.rs` (ids, names and colors of the four default tags) | `src/Files.App/Services/Settings/FileTagsSettingsService.cs` | MIT |
| `crates/riles-data/src/layout.rs` (column identifier strings and default widths, kept for compatibility) | `src/Files.App/Data/Items/DetailsLayoutColumnIds.cs` and related column definitions | MPL-2.0 (names and values only; no code) |

The layout of the window, the command names, the keyboard shortcuts and the behavior of
archives, Git, tags and undo follow the behavior of Files. No MPL-2.0 source code is copied or
translated into Riles, and no Files logo, image or store badge is included in this part of Riles.
The only material listed above that comes from MPL-2.0 files is the column names and widths. The application icon is covered separately in the Credits section of `README.md`.

### MIT License (Files)

Copyright (c) 2018 - present Files Community

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
