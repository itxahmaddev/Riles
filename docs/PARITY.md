# Riles parity checklist

Every user-facing feature of the Files app, to be ported to Rust.

**Status as of 2026-12-23.** Clipboard, drag and drop, context menu, cloud, FTP, archive browsing and tag rows were updated in the latest round. Earlier, sections 10, 12, 15 and 17 and the Git controls row of section 19
were updated when the archive, data and Git crates were connected to the app. Other rows were
written before that and may understate what works.

Status means **what a user can do in the app**.

| Mark | Meaning |
| --- | --- |
| Done | Behaves like Files for the normal case |
| Partial | Some of it works; the note says what is missing or different |
| Missing | Not implemented in any reachable UI |

Reference paths are relative to `Files/src/Files.App/` unless they start with another `Files.` project. Hotkeys are the Files defaults. "Rust" notes refer to `crates/riles-app` and `crates/riles-core`.

## Contents

1. Navigation and address bar
2. Tabs, panes and windows
3. Sidebar
4. Home page and widgets
5. Layouts and file list
6. Selection
7. Sorting and grouping
8. File operations
9. Clipboard, drag and drop, shelf
10. Status center and undo
11. Recycle Bin
12. Archives
13. Search, filter and command palette
14. Preview, info pane
15. Tags
16. Properties window
17. Git and developer tools
18. Context menus and toolbar
19. Status bar
20. Drives, cloud, network, FTP, libraries
21. Settings
22. Dialogs
23. App, window and theme
24. Services, background process, tray
25. Shell integration: launcher, Open/Save dialogs, command line

## 1. Navigation and address bar

| Feature (hotkey) | Reference | Status | Notes |
| --- | --- | --- | --- |
| Back (Alt+Left, Backspace, Mouse4, Browser Back) | Actions/Navigation/NavigateBackAction.cs | Partial | Alt+Left, Mouse4, button. Rust binds Backspace to Up, not Back; no Browser Back key |
| Forward (Alt+Right, Mouse5, Browser Forward) | Actions/Navigation/NavigateForwardAction.cs | Partial | No Browser Forward key |
| Up (Alt+Up) | Actions/Navigation/NavigateUpAction.cs | Done | Also reselects the child folder |
| Home (go to Home page) | Actions/Navigation/NavigateHomeAction.cs | Missing | Sidebar "Home" is the user profile folder, not a Home page |
| Refresh (Ctrl+R, F5) | Actions/Content/RefreshItemsAction.cs | Partial | F5 and button; no Ctrl+R |
| Auto-refresh on folder changes (watcher) | ViewModels/ShellViewModel.cs | Missing | |
| Back/forward history flyouts | UserControls/NavigationToolbar.xaml.cs | Missing | |
| Breadcrumb address bar | UserControls/NavigationToolbar.xaml | Missing | Plain path text box only |
| Breadcrumb chevron menus (list subfolders, ellipsis, root) | UserControls/NavigationToolbar.xaml.cs | Missing | |
| Drop files on breadcrumb; breadcrumb context menu | UserControls/NavigationToolbar.xaml.cs | Missing | |
| Edit path (Ctrl+L, Alt+D) | Actions/Global/EditPathAction.cs | Partial | Box is clickable; no hotkey |
| Path autocomplete suggestions | ViewModels/UserControls/NavigationToolbarViewModel.cs | Missing | |
| Path history | ViewModels/UserControls/NavigationToolbarViewModel.cs | Missing | |
| Type a file path to open it; `::{CLSID}` and `shell:` paths; environment variables; run commands | ViewModels/UserControls/NavigationToolbarViewModel.cs | Missing | Rust accepts folder paths only (relative and `C:` handled) |
| Folder aliases (go to alias) | Actions/Global/GoToFolderAliasAction.cs, Helpers/Navigation/FolderAliasHelpers.cs | Missing | |
| Overflow of navigation buttons at narrow width | UserControls/NavigationToolbar.xaml.cs | Missing | |
| Location unavailable state, auto-restore when it returns | UserControls/LocationUnavailableIndicator.xaml, ViewModels/ShellViewModel.cs | Partial | Error text only; no watcher |
| Empty folder / no results indicator | UserControls/FolderEmptyIndicator.xaml | Done | |
| Network-unavailable info bar | ViewModels/ShellViewModel.cs | Missing | |

## 2. Tabs, panes and windows

| Feature (hotkey) | Reference | Status | Notes |
| --- | --- | --- | --- |
| Tab bar with icons and titles | UserControls/TabBar/ | Missing | |
| New tab (Ctrl+T) | Actions/Navigation/NewTabAction.cs | Missing | |
| Duplicate tab (Ctrl+Shift+K) | Actions/Navigation/DuplicateSelectedTabAction.cs | Missing | |
| Close tab (Ctrl+W, Ctrl+F4) | Actions/Navigation/CloseSelectedTabAction.cs | Missing | |
| Close other / left / right tabs | Actions/Navigation/CloseOtherTabsSelectedAction.cs and siblings | Missing | |
| Close all tabs (Ctrl+Shift+W) | Actions/Navigation/CloseAllTabsAction.cs | Missing | |
| Reopen closed tab (Ctrl+Shift+T) | Actions/Navigation/ReopenClosedTabAction.cs | Missing | |
| Next / previous tab (Ctrl+Tab, Ctrl+Shift+Tab) | Actions/Navigation/NextTabAction.cs, PreviousTabAction.cs | Missing | |
| Reorder tabs; drag out to new window; drag between windows | UserControls/TabBar/TabBar.xaml.cs | Missing | |
| Hover-switch and drop files on tabs; wheel scrolls tabs | UserControls/TabBar/TabBar.xaml.cs | Missing | |
| Open in new tab (folder, sidebar, Home item; middle click) | Actions/Navigation/OpenInNewTab/ | Missing | |
| New window (Ctrl+N) | Actions/Navigation/NewWindowAction.cs | Missing | |
| Open in new window (Ctrl+Alt+Enter) | Actions/Navigation/OpenInNewWindow/ | Missing | |
| Dual pane toggle (Ctrl+Shift+S) | Actions/Show/ToggleDualPaneAction.cs, Views/ShellPanesPage.xaml | Missing | |
| Split vertically (Alt+Shift+V) / horizontally (Alt+Shift+H) | Actions/Navigation/SplitPane*.cs | Missing | |
| Arrange panes vertically / horizontally | Actions/Navigation/ArrangePanes*.cs | Missing | |
| Close active pane (Ctrl+Alt+W) | Actions/Navigation/CloseActivePaneAction.cs | Missing | |
| Focus other pane (Ctrl+Shift+Right) | Actions/Navigation/FocusOtherPane.cs | Missing | |
| Open in new pane / other pane; open current folder in other pane | Actions/Navigation/OpenInNewPane/, OpenInOtherPane/, OpenCurrentFolderInOtherPane/ | Missing | |

## 3. Sidebar

| Feature | Reference | Status | Notes |
| --- | --- | --- | --- |
| Home entry | ViewModels/UserControls/SidebarViewModel.cs | Partial | Profile folder, not Home page |
| Pinned section (Windows Quick Access) | Utils/Global/QuickAccessManager.cs, Services/Windows/WindowsQuickAccessService.cs | Partial | Fixed Desktop/Documents/Downloads/Pictures list; does not read pins |
| Pin / unpin folder | Actions/Sidebar/PinFolderToSidebarAction.cs, UnpinFolderToSidebarAction.cs | Missing | **Engine:** `riles-data` pinned |
| Reorder pins (drag, reorder dialog) | ViewModels/UserControls/SidebarViewModel.cs | Missing | |
| Drives section | ViewModels/UserControls/SidebarViewModel.cs | Partial | Drive letters only: no labels, icons, free space, hot-plug (rescans on refresh) |
| Libraries section | Utils/Library/LibraryManager.cs | Missing | |
| Cloud drives section | Utils/Cloud/ | Partial | Detected folders are listed; not tried against real installs |
| Network section | Services/Storage/StorageNetworkService.cs | Missing | |
| WSL section | Utils/Global/WSLDistroManager.cs | Missing | |
| File tags section | ViewModels/UserControls/SidebarViewModel.cs | Missing | |
| Expandable folder tree, expand to current tab | ViewModels/UserControls/SidebarViewModel.FlatTree.cs, .TabExpansion.cs | Missing | |
| Hide / show sections | ViewModels/UserControls/SidebarViewModel.cs | Missing | |
| Toggle sidebar (Ctrl+B), compact/minimal modes, resize | Actions/Show/ToggleSidebarAction.cs, Views/MainPage.xaml | Partial | Panel can be resized only |
| Drag and drop onto items (move, copy, link, tag) | ViewModels/UserControls/SidebarViewModel.cs | Missing | |
| Item context menu: open in tab/window/pane, copy, pin, properties, eject, terminal, Storage Sense, format, empty/restore bin, hide section, manage tags, new library, restore libraries, shell items | ViewModels/UserControls/SidebarViewModel.cs, Actions/Sidebar/ | Missing | |
| Settings button at bottom | Views/MainPage.xaml | Missing | |

## 4. Home page and widgets

| Feature | Reference | Status | Notes |
| --- | --- | --- | --- |
| Home page with collapsible, reorderable widgets; show/hide each | Views/HomePage.xaml, ViewModels/HomeViewModel.cs | Missing | |
| Quick Access widget | UserControls/Widgets/QuickAccessWidget.xaml | Missing | |
| Drives widget (capacity bars, map network drive, eject, BitLocker, Storage Sense, format) | UserControls/Widgets/DrivesWidget.xaml | Missing | |
| Network locations widget | UserControls/Widgets/NetworkLocationsWidget.xaml | Missing | |
| File tags widget (view more, open all tagged) | UserControls/Widgets/FileTagsWidget.xaml | Missing | |
| Recent files widget (open, open location, remove, clear all, disabled-in-Windows notice) | UserControls/Widgets/RecentFilesWidget.xaml, Services/Windows/WindowsRecentItemsService.cs | Missing | **Engine:** `riles-data` recent items (not Windows Recent) |
| Widget item context menus (tab, pane, pin, properties, Open with, Send to, shell items) | ViewModels/UserControls/Widgets/ | Missing | |
| Sponsor / review prompts | Views/MainPage.xaml | Missing | Product decision: probably not wanted |

## 5. Layouts and file list

| Feature (hotkey) | Reference | Status | Notes |
| --- | --- | --- | --- |
| Details layout | Views/Layouts/DetailsLayoutPage.xaml | Partial | Name, Date modified, Type, Size; only visible rows built |
| List layout (Ctrl+Shift+2) | Views/Layouts/GridLayoutPage.xaml, Actions/Display/LayoutAction.cs | Missing | Details is Ctrl+Shift+1 |
| Cards layout (Ctrl+Shift+3) | Views/Layouts/GridLayoutPage.xaml | Missing | |
| Grid layout (Ctrl+Shift+4) | Views/Layouts/GridLayoutPage.xaml | Missing | |
| Columns (Miller) layout (Ctrl+Shift+5) | Views/Layouts/ColumnsLayoutPage.xaml, Views/Shells/ColumnShellPage.xaml | Missing | |
| Adaptive layout (Ctrl+Shift+6) | Helpers/Layout/AdaptiveLayoutHelpers.cs | Missing | |
| Increase / decrease item size (Ctrl+Plus / Ctrl+Minus, Ctrl+wheel) | Actions/Display/LayoutAction.cs | Missing | Any egui UI zoom is not item sizing |
| Per-folder layout/sort preferences, optional global sync | Helpers/Layout/LayoutPreferencesManager.cs | Missing | Nothing is persisted. **Engine:** `riles-data` layout store |
| Extra columns: tag, date created, path, original path, date deleted, git status, git last commit, sync status, and any Windows shell property | Views/Settings/ColumnCustomizationPage.xaml, Utils/Shell/ShellPropertyCatalog.cs | Missing | |
| Show/hide, reorder, customize columns | Actions/Display/CustomizeColumnsAction.cs | Missing | |
| Resize columns | UserControls/DataGridHeader.xaml | Done | Widths not saved |
| Auto-fit columns | Actions/Display/AutoFitColumnsAction.cs | Missing | |
| Real file icons | Services/Storage/IconCacheService.cs, UserControls/FileIcon.xaml | Partial | Two painted shapes: folder, file |
| Thumbnails (with disk cache) | Utils/Storage/Helpers/FileThumbnailHelper.cs | Missing | |
| Cloud sync status icons | Utils/Cloud/CloudDriveSyncStatusUI.cs | Missing | |
| Inline rename in the list | Views/Layouts/BaseGroupableLayoutPage.cs | Partial | Modal box; stem preselected. No Tab-to-next, no extension-change warning |
| Single-click open options | ViewModels/Settings/FoldersViewModel.cs | Missing | Double click opens |
| Double-click blank space to go up | Views/Layouts/BaseGroupableLayoutPage.cs | Missing | |
| Folder background image / custom folder icon (desktop.ini) | ViewModels/ShellViewModel.cs | Missing | |
| Folder size calculation shown in list | Services/SizeProvider/ | Missing | |
| Smooth scrolling option | Views/Settings/GeneralPage.xaml | Missing | |

## 6. Selection

| Feature (hotkey) | Reference | Status | Notes |
| --- | --- | --- | --- |
| Click, Ctrl+click, Shift+click, arrows, Shift+arrows, Home, End | Views/Layouts/BaseLayoutPage.cs | Done | |
| Page Up / Page Down, Left/Right in grid | Views/Layouts/ | Missing | |
| Select all (Ctrl+A) | Actions/Content/Selection/SelectAllAction.cs | Done | |
| Toggle selection of focused item (Ctrl+Space) | Actions/Content/Selection/ToggleSelectAction.cs | Missing | |
| Clear selection (Esc, click blank) | Actions/Content/Selection/ClearSelectionAction.cs | Done | |
| Invert selection | Actions/Content/Selection/InvertSelectionAction.cs | Missing | |
| Rectangle (drag) selection | UserControls/Selection/ | Partial | Not tried by hand |
| Selection checkboxes; select on hover | Views/Settings/FoldersPage.xaml | Missing | |
| Type to jump to name | Views/Layouts/BaseLayoutPage.cs (JumpString) | Missing | |

## 7. Sorting and grouping

| Feature | Reference | Status | Notes |
| --- | --- | --- | --- |
| Sort by name (natural), date modified, type, size | Actions/Display/SortAction.cs | Done | Header click only |
| Sort by date created, sync status, tag, path, original folder, date deleted | Actions/Display/SortAction.cs | Missing | |
| Ascending / descending / toggle direction | Actions/Display/SortAction.cs | Done | By clicking the header again |
| Sort menu (toolbar and context menu) | Data/Factories/ContentPageContextFlyoutFactory.cs | Missing | |
| Folders first | Actions/Display/SortFoldersFirstAction.cs | Done | Always on |
| Files first / mixed together | Actions/Display/SortFilesFirstAction.cs, SortFilesAndFoldersTogetherAction.cs | Missing | |
| Group by none, name, date modified, size, type, sync status, tag, original folder, date deleted, folder path | Actions/Display/GroupAction.cs | Missing | |
| Group date unit (year, month, day), group direction, group headers | Actions/Display/GroupAction.cs, Utils/Storage/Collection/GroupingHelper.cs | Missing | |

## 8. File operations

| Feature (hotkey) | Reference | Status | Notes |
| --- | --- | --- | --- |
| Open (Enter, double click) | Actions/FileSystem/OpenItemAction.cs | Partial | Default app; limit of 15 files; several selected folders are ignored |
| Open with (app picker and submenu) | Actions/FileSystem/OpenItemAction.cs, Utils/Shell/OpenWithMenu.cs | Missing | |
| Open parent folder | Actions/FileSystem/OpenItemAction.cs | Missing | |
| Open file location (search result) | Actions/FileSystem/OpenFileLocationAction.cs | Done | |
| Follow .lnk shortcuts inside the app | Utils/Storage/ | Missing | OS opens them externally |
| New folder (Ctrl+Shift+N) | Actions/FileSystem/CreateFolderAction.cs | Done | |
| New item menu / dialog (Ctrl+Shift+I) | Actions/FileSystem/AddItemAction.cs, Dialogs/AddItemDialog.xaml | Missing | |
| New file, including Windows ShellNew templates | Actions/FileSystem/CreateFileAction.cs, Utils/Shell/ShellNewMenuHelper.cs | Missing | |
| New shortcut (dialog) | Actions/FileSystem/CreateShortcutFromDialogAction.cs | Missing | |
| Create shortcut to selection | Actions/FileSystem/CreateShortcutAction.cs | Missing | |
| New folder with selection | Actions/FileSystem/CreateFolderWithSelectionAction.cs | Missing | |
| Create alternate data stream; show streams | Actions/FileSystem/CreateAlternateDataStreamAction.cs | Missing | |
| Rename (F2) | Actions/FileSystem/RenameAction.cs | Partial | Single item; refuses overwrite |
| Bulk rename | Dialogs/BulkRenameDialog.xaml | Missing | |
| Delete to Recycle Bin (Delete, Ctrl+D) | Actions/FileSystem/DeleteItemAction.cs | Partial | No Ctrl+D, no confirmation dialog or setting |
| Delete permanently (Shift+Delete) | Actions/FileSystem/DeleteItemPermanentlyAction.cs | Missing | |
| Copy path (Ctrl+Shift+C), with quotes (Ctrl+Alt+C); current-folder variants | Actions/FileSystem/CopyItemPath*.cs, CopyPath*.cs | Missing | |
| Flatten folder | Actions/FileSystem/FlattenFolderAction.cs | Missing | |
| Calculate folder size | Actions/FileSystem/CalculateFolderSizeAction.cs | Missing | |
| Format drive | Actions/FileSystem/FormatDrive*.cs | Missing | |
| Run as administrator / another user | Actions/Content/Run/ | Missing | |
| Run with PowerShell | Actions/Content/Run/RunWithPowershellAction.cs | Missing | |
| Install font / certificate / INF driver | Actions/Content/Install/ | Missing | |
| Set as wallpaper / lock screen / slideshow / app background | Actions/Content/Background/ | Missing | |
| Rotate image left / right | Actions/Content/ImageManipulation/ | Missing | |
| Play all media | Actions/Content/PlayAllAction.cs | Missing | |
| Share (Windows share sheet) | Actions/Content/Share/ShareItemAction.cs, Helpers/ShareItemHelpers.cs | Missing | |
| Send to | Utils/Shell/ContextMenu.cs | Missing | |
| Pin / unpin to Start | Actions/Start/ | Missing | |
| Edit in Notepad | Actions/Open/EditInNotepadAction.cs | Missing | |
| Elevation prompt for protected locations | Dialogs/ElevateConfirmDialog.xaml, Utils/Storage/Operations/ | Missing | Error text only |
| BitLocker unlock / turn on / manage | ViewModels/ShellViewModel.cs | Missing | |

## 9. Clipboard, drag and drop, shelf

| Feature (hotkey) | Reference | Status | Notes |
| --- | --- | --- | --- |
| Copy (Ctrl+C) / cut (Ctrl+X) | Actions/FileSystem/Transfer/ | Partial | Windows file clipboard; exchange with Explorer not tried by hand |
| Paste (Ctrl+V) | Actions/FileSystem/PasteItemAction.cs | Partial | Pastes files; no images or text pasted as a new file |
| Paste into selected folder (Ctrl+Shift+V) | Actions/FileSystem/PasteItemToSelectionAction.cs | Missing | |
| Paste as shortcut | Actions/FileSystem/PasteItemAsShortcutAction.cs | Missing | |
| Name conflict dialog (replace, skip, new name, apply to all) | Dialogs/FilesystemOperationDialog.xaml | Partial | Always keeps both as `name (2)`; no dialog or choice |
| Cross-drive move | Utils/Storage/Operations/ | Done | |
| Copy symbolic links / junctions | Utils/Storage/Operations/ | Missing | Fails with an error |
| Destination cannot take large file warning | Dialogs/FileTooLargeDialog.xaml | Missing | |
| Drag and drop within the app (copy/move/link with modifiers, hover to open) | Views/Layouts/BaseLayoutPage.cs | Partial | Not tried with a real mouse |
| Drag and drop to and from other apps | Utils/Shell/ShellDataObject.cs | Partial | Files only; not tried with a real mouse |
| Shelf pane: collect items, batch copy/cut/delete, clear | UserControls/Pane/ShelfPane.xaml, ViewModels/UserControls/ShelfViewModel.cs | Missing | |
| Toggle shelf pane | Actions/Show/ToggleShelfPaneAction.cs | Missing | |
| Shelf item copy / cut / delete | Actions/Shelf/ | Missing | |
| Copy item from Home / sidebar | Actions/FileSystem/CopyItemFromHomeAction.cs, Actions/Sidebar/CopyItemFromSidebarAction.cs | Missing | |

## 10. Status center and undo

| Feature (hotkey) | Reference | Status | Notes |
| --- | --- | --- | --- |
| Operations run in the background | Utils/Storage/Operations/ | Partial | One queue for file operations; archive and Git jobs run beside it |
| Status center list with per-operation cards | UserControls/StatusCenter/StatusCenter.xaml, Utils/StatusCenter/ | Partial | Floating cards for archive and Git jobs only |
| Progress, items/bytes, speed graph | UserControls/StatusCenter/SpeedGraph.cs | Partial | Progress bar for archive and Git jobs; no speed graph |
| Cancel operation; clear completed | ViewModels/UserControls/StatusCenterViewModel.cs | Partial | Archive jobs and Git network jobs; not copy, move or delete |
| Toolbar progress button, banners, toasts | UserControls/NavigationToolbar.xaml | Missing | |
| Guard against closing during operations | App.xaml.cs | Done | Refuses to close |
| Undo (Ctrl+Z): copy, move, rename, create, link, recycle, restore, extract | Actions/Global/UndoAction.cs, Utils/Storage/History/ | Partial | Create, rename, copy, move, recycle. Not extract or compress |
| Redo (Ctrl+Y) | Actions/Global/RedoAction.cs | Done | For the operations above |

## 11. Recycle Bin

| Feature | Reference | Status | Notes |
| --- | --- | --- | --- |
| Browse Recycle Bin (original folder, date deleted columns) | Services/Storage/StorageTrashBinService.cs | Missing | |
| Restore selected | Actions/FileSystem/RestoreRecycleBinAction.cs | Missing | |
| Restore all | Actions/FileSystem/RestoreAllRecycleBinAction.cs | Missing | |
| Empty Recycle Bin | Actions/FileSystem/EmptyRecycleBinAction.cs | Missing | |
| Live bin state (empty/full icon) | Services/Storage/ServerTrashWatcher.cs | Missing | |

## 12. Archives

| Feature (hotkey) | Reference | Status | Notes |
| --- | --- | --- | --- |
| Browse inside archives as folders | Utils/Storage/StorageItems/ZipStorageFolder.cs | Partial | ZIP and 7z, browse and copy out; no changes inside |
| Password prompt for archives | Dialogs/CredentialDialog.xaml | Done |  |
| Archive filename encoding selector | UserControls/StatusBar.xaml | Partial | In the extract dialog; not in the status bar |
| Compress to ZIP / 7z | Actions/Content/Archives/Compress/ | Done |  |
| Create archive dialog (format, level, split, dictionary, word, threads, password) | Dialogs/CreateArchiveDialog.xaml | Partial | Name, format, level, password; no split, dictionary, word or thread options |
| Skipped-items prompt while compressing | Dialogs/CompressSkippedItemsDialog.xaml | Done |  |
| Extract files... (Ctrl+E): destination, password, encoding, open when done | Actions/Content/Archives/Decompress/DecompressArchive.cs, Dialogs/DecompressArchiveDialog.xaml | Done | Ctrl+E |
| Extract here / smart (Ctrl+Shift+E) / to child folder | Actions/Content/Archives/Decompress/ | Done |  |

## 13. Search, filter and command palette

| Feature (hotkey) | Reference | Status | Notes |
| --- | --- | --- | --- |
| Recursive search (Ctrl+F, F3) | Actions/Global/SearchAction.cs, Utils/Storage/Search/FolderSearch.cs | Partial | Parallel, streaming, cancellable name substring; no hotkey; capped at 50,000 |
| Windows Search index, AQS syntax, wildcards, content search | Utils/Storage/Search/FolderSearch.cs | Missing | |
| Tag search (`tag:` expressions) | Utils/Storage/Search/TagQueryExpression.cs | Missing | |
| Natural language search (Windows AI) | Utils/Storage/Search/NaturalLanguageSearch.cs | Missing | |
| Search suggestions and saved queries; search from Home | ViewModels/UserControls/NavigationToolbarViewModel.cs | Missing | |
| Filter header (Ctrl+Shift+F) | Actions/Show/ToggleFilterHeaderAction.cs | Missing | |
| Command palette (Ctrl+Shift+P) | Actions/Open/OpenCommandPaletteAction.cs | Missing | |
| Settings search | ViewModels/Settings/SettingsSearchIndexer.cs | Missing | |

## 14. Preview and info pane

| Feature (hotkey) | Reference | Status | Notes |
| --- | --- | --- | --- |
| Info pane toggle (Ctrl+Alt+I), resize, right or bottom | Actions/Show/ToggleInfoPaneAction.cs, UserControls/Pane/InfoPane.xaml | Missing | |
| Details tab (properties, tags, thumbnail, drive space) | ViewModels/UserControls/InfoPaneViewModel.cs | Missing | |
| Preview tab toggle | Actions/Show/ToggleDetailsPaneAction.cs, TogglePreviewPaneAction.cs | Missing | |
| Image / media preview | UserControls/FilePreviews/ImagePreview.xaml, MediaPreview.xaml | Missing | |
| Text / code (highlighted) preview | UserControls/FilePreviews/TextPreview.xaml, CodePreview.xaml | Missing | |
| Markdown / HTML / rich text preview | UserControls/FilePreviews/ | Missing | |
| PDF preview | UserControls/FilePreviews/PDFPreview.xaml | Missing | |
| Folder, archive, shortcut, basic preview | ViewModels/UserControls/Previews/ | Missing | |
| Windows shell preview handlers | UserControls/FilePreviews/ShellPreview.xaml | Missing | |
| Load cloud-only file for preview | UserControls/Pane/InfoPane.xaml | Missing | |
| Popup preview (Space): QuickLook, Seer, PowerToys Peek | Actions/Content/PreviewPopup/, Services/PreviewPopupProviders/ | Missing | |

## 15. Tags

| Feature | Reference | Status | Notes |
| --- | --- | --- | --- |
| Tag database stored with files (NTFS stream) | Utils/FileTags/ | Done | NTFS stream `:files` plus an index |
| Create / edit / delete tags with colors | Views/Settings/TagsPage.xaml | Done | Settings, Tags page |
| Assign tags from context menu and info pane | UserControls/Menus/FileTagsContextMenu.cs | Done |  |
| Remove all tags | Actions/Content/Tags/RemoveTagsAction.cs | Done |  |
| Open all tagged items | Actions/Content/Tags/OpenAllTaggedActions.cs | Missing | **Engine:** `riles-data` tag index |
| Tag page / search results, column, sort, group | Utils/Storage/Search/ | Partial | Tag view from the sidebar or `tag:Name`, tags column; no sort or group by tag |

## 16. Properties window

Open properties is Alt+Enter; classic Windows properties is Alt+Shift+Enter. All reference `Views/Properties/`.

| Feature | Reference | Status | Notes |
| --- | --- | --- | --- |
| Properties window (file, folder, multi-select, drive, library) | Actions/Open/OpenPropertiesAction.cs, MainPropertiesPage.xaml | Missing | |
| Classic properties | Actions/Open/OpenClassicPropertiesAction.cs | Missing | |
| General: name, type, location, sizes, counts, dates, attributes, unblock, compress, drive usage, cleanup, format, album cover | GeneralPage.xaml | Missing | |
| Details: editable shell properties, clear properties | DetailsPage.xaml | Missing | |
| Hashes with compare | HashesPage.xaml | Missing | |
| Security permissions | SecurityPage.xaml | Missing | |
| Advanced security: owner, ACEs, inheritance | SecurityAdvancedPage.xaml | Missing | |
| Digital signatures | SignaturesPage.xaml, Utils/Signatures/ | Missing | |
| Shortcut target, arguments, start in, window, run as admin | ShortcutPage.xaml | Missing | |
| Compatibility mode | CompatibilityPage.xaml, Services/Windows/WindowsCompatibilityService.cs | Missing | |
| Custom folder / shortcut icon | CustomizationPage.xaml | Missing | |
| Library locations and default save folder | LibraryPage.xaml | Missing | |

## 17. Git and developer tools

| Feature (hotkey) | Reference | Status | Notes |
| --- | --- | --- | --- |
| Git repo detection, status and last-commit columns | Services/Git/LibGit2Service.cs, Utils/Git/ | Done | Status, last commit date and message; author and hash in a tooltip |
| Branch switcher (local, remote), create, delete | UserControls/StatusBar.xaml, Dialogs/AddBranchDialog.xaml | Done | Delete refuses unmerged branches |
| Fetch / pull / push / sync | Actions/Git/ | Done | Never automatic; nothing forced |
| Init / clone | Actions/Git/GitInitAction.cs, GitCloneAction.cs, Dialogs/CloneRepoDialog.xaml | Done |  |
| GitHub device login / logout | Dialogs/GitHubLoginDialog.xaml, Views/Settings/DevToolsPage.xaml | Missing | |
| Open folder / repo in IDE (configurable) | Actions/Open/OpenInIDEAction.cs, OpenRepoInIDEAction.cs | Missing | |
| Open terminal (Ctrl+backtick), also from sidebar and Home | Actions/Open/OpenTerminal*.cs | Missing | |
| Open terminal as admin (Ctrl+Shift+backtick) | Actions/Open/OpenTerminalAsAdminAction.cs | Missing | |

## 18. Context menus and toolbar

| Feature | Reference | Status | Notes |
| --- | --- | --- | --- |
| Item context menu | Data/Factories/ContentPageContextFlyoutFactory.cs | Partial | Riles commands plus classic Explorer entries |
| Folder background context menu | Data/Factories/ContentPageContextFlyoutFactory.cs | Partial | New folder, Paste, Select all, Refresh; no Layout, Sort, Group, New, Terminal, Properties |
| Quick-action icon row at top of menu | Data/Factories/ContentPageContextFlyoutFactory.cs | Missing | |
| Third-party shell extension items, "Show more options" | Files.App.Server/Shell/ | Missing | |
| Show/hide individual menu entries | Views/Settings/GeneralPage.xaml | Missing | |
| Contextual toolbar: New, Cut, Copy, Paste, Rename, Share, Delete, Properties, Selection, Sort, Group, Layout | UserControls/Toolbar.xaml, Data/Items/ToolbarSections.cs | Missing | Rust toolbar is navigation, path and search only |
| Context-specific buttons (archive, batch, PowerShell, image, media, font, driver, certificate, Recycle Bin) | Data/Items/ToolbarSections.cs | Missing | |
| Customize toolbar (per context, icon/label) | Actions/Open/CustomizeToolbarAction.cs, Views/Settings/ToolbarCustomizationPage.xaml | Missing | |
| Show / hide toolbar (Ctrl+Shift+B) | Actions/Show/ToggleToolbarAction.cs | Missing | |

## 19. Status bar

| Feature | Reference | Status | Notes |
| --- | --- | --- | --- |
| Item count | UserControls/StatusBar.xaml | Done | |
| Selected count and size | UserControls/StatusBar.xaml | Partial | Size hidden when a folder is selected |
| Hide status bar; item count format option | Views/Settings/AppearancePage.xaml | Missing | |
| Git controls and zip encoding | UserControls/StatusBar.xaml | Partial | Git controls only |

## 20. Drives, cloud, network, FTP, libraries

| Feature | Reference | Status | Notes |
| --- | --- | --- | --- |
| Removable device detection, eject | Services/Storage/StorageDevicesService.cs, ServerDriveWatcher.cs | Missing | |
| Portable (MTP) devices and other shell namespaces | Utils/Storage/StorageItems/ShellStorageFolder.cs | Missing | |
| Cloud providers (OneDrive, Google Drive, Dropbox, Box, Synology, OXDrive, generic) | Files.App.Server/Cloud/ | Partial | Detection only; not tried against real installs |
| Network shortcuts, UNC credentials, map drive | Services/Storage/StorageNetworkService.cs, Helpers/CredentialsHelpers.cs | Missing | A reachable UNC path can be typed |
| FTP / FTPS browsing and transfer | Utils/Storage/StorageItems/FtpStorageFolder.cs, Utils/Storage/Helpers/FtpManager.cs | Partial | Not tried against a real server; no app-level tests |
| Windows libraries | Utils/Library/LibraryManager.cs | Missing | |
| WSL distributions | Utils/Global/WSLDistroManager.cs | Missing | |
| Storage Sense (cleanup) | Actions/Open/OpenStorageSense*.cs | Missing | |

## 21. Settings

The settings window (Ctrl+,) and persisted settings do not exist in Rust. References are in `Views/Settings/`, `ViewModels/Settings/` and `Services/Settings/`.

| Feature | Reference | Status | Notes |
| --- | --- | --- | --- |
| Settings window with navigation and search | Actions/Open/OpenSettingsAction.cs, SettingsPage.xaml | Missing | |
| General: language, date format | GeneralPage.xaml | Missing | |
| General: startup (new tab, restore session, specific pages) | GeneralPage.xaml | Missing | Only an optional folder argument |
| General: open in existing instance, switch to new tab, always dual pane and split direction | GeneralPage.xaml | Missing | |
| General: widget toggles | GeneralPage.xaml | Missing | |
| General: context menu entry toggles (new tab/window/pane, copy path, folder with selection, ADS, shortcut, pin, compression, flatten, Send to, terminal, tags, Start) | GeneralPage.xaml | Missing | |
| General: smooth and reversed tab scrolling | GeneralPage.xaml | Missing | |
| Appearance: theme, backdrop (Mica/Acrylic), background color, background image (opacity, fit, alignment), font | AppearancePage.xaml | Missing | |
| Appearance: tab actions, shelf and status center buttons, toolbar, status bar, count format | AppearancePage.xaml | Missing | |
| Layout: default layout, sort, sort priority, grouping, adaptive, per-folder sync, auto-size, default columns | LayoutPage.xaml, LayoutPropertyPickerPage.xaml | Missing | |
| Folders: hidden files (Ctrl+H) | FoldersPage.xaml, Actions/Show/ToggleShowHiddenItemsAction.cs | Partial | Status bar checkbox; no hotkey, not saved |
| Folders: dot files | Actions/Show/ToggleDotFilesSettingAction.cs | Missing | |
| Folders: protected system files, alternate streams | FoldersPage.xaml | Missing | |
| Folders: file extensions toggle | Actions/Show/ToggleShowFileExtensionsAction.cs | Missing | Always shown |
| Folders: thumbnails, checkboxes, single click, open folders in new tab | FoldersPage.xaml | Missing | |
| Folders: delete confirmation mode, extension warning, select on hover, double-click to go up, scroll to previous folder | FoldersPage.xaml | Missing | Previous folder is always selected on Up only |
| Folders: size format, calculate folder sizes, natural language search | FoldersPage.xaml | Missing | |
| Folders: folder aliases editor | FoldersPage.xaml | Missing | |
| Actions: list, search, add/edit/delete key bindings, restore defaults | ActionsPage.xaml, Dialogs/KeyBindingEditorDialog.xaml | Missing | Shortcuts are hard-coded |
| Tags page | TagsPage.xaml | Missing | |
| Dev tools: IDE integration and test, GitHub connection | DevToolsPage.xaml | Missing | |
| Advanced: export / import settings | AdvancedPage.xaml | Missing | |
| Advanced: edit settings file (Ctrl+Shift+,) | Actions/Open/OpenSettingsFileAction.cs | Missing | |
| Advanced: open at login, leave running, tray icon | AdvancedPage.xaml | Missing | |
| Advanced: default file manager, replace Open dialog | AdvancedPage.xaml | Missing | |
| Advanced: thumbnail cache limit and clear; flatten flag; experimental flags | AdvancedPage.xaml | Missing | |
| About: versions, user ID, sponsor, docs, discussions, feature/bug links, logs, translation, third-party licenses, repo, privacy | AboutPage.xaml | Missing | Links must point to Riles |

## 22. Dialogs

Feature behavior is tracked above; this is the dialog inventory, all under `Dialogs/`.

| Dialog | Reference | Status | Notes |
| --- | --- | --- | --- |
| New folder (name input) | Dialogs/DynamicDialog.xaml, Helpers/Dialog/DynamicDialogFactory.cs | Done | |
| Rename | Helpers/Dialog/DynamicDialogFactory.cs | Partial | See section 8 |
| Generic message / confirmation dialogs | Dialogs/DynamicDialog.xaml, Services/App/AppDialogService.cs | Missing | Errors show in status bar |
| Add item | Dialogs/AddItemDialog.xaml | Missing | |
| Add branch | Dialogs/AddBranchDialog.xaml | Missing | |
| Bulk rename | Dialogs/BulkRenameDialog.xaml | Missing | |
| Clone repository | Dialogs/CloneRepoDialog.xaml | Missing | |
| Compress skipped items | Dialogs/CompressSkippedItemsDialog.xaml | Missing | |
| Create archive | Dialogs/CreateArchiveDialog.xaml | Missing | |
| Create shortcut | Dialogs/CreateShortcutDialog.xaml | Missing | |
| Credentials | Dialogs/CredentialDialog.xaml | Missing | |
| Decompress archive | Dialogs/DecompressArchiveDialog.xaml | Missing | |
| Elevate confirm | Dialogs/ElevateConfirmDialog.xaml | Missing | |
| File too large | Dialogs/FileTooLargeDialog.xaml | Missing | |
| File operation conflicts / delete confirmation | Dialogs/FilesystemOperationDialog.xaml | Missing | |
| Folder alias editor | Dialogs/FolderAliasEditorDialog.xaml | Missing | |
| GitHub login | Dialogs/GitHubLoginDialog.xaml | Missing | |
| Key binding editor | Dialogs/KeyBindingEditorDialog.xaml | Missing | |

## 23. App, window and theme

| Feature (hotkey) | Reference | Status | Notes |
| --- | --- | --- | --- |
| Main window, title, icon, minimum size | MainWindow.xaml.cs | Done | |
| Remember window size and position | MainWindow.xaml.cs | Missing | |
| Splash screen | Views/SplashScreenPage.xaml | Missing | |
| Follow system theme (default) | Actions/Global/SetDefaultThemeAction.cs | Partial | egui default only; no setting |
| Light / dark / toggle theme (Ctrl+Alt+T) | Actions/Global/SetLightThemeAction.cs, SetDarkThemeAction.cs, ToggleAppThemeAction.cs | Missing | |
| Full screen (F11) | Actions/Global/ToggleFullScreenAction.cs | Missing | |
| Compact overlay (F12, Ctrl+Alt+Up / Down) | Actions/Global/*CompactOverlayAction.cs | Missing | |
| Help (F1) | Actions/Global/OpenHelpAction.cs | Missing | |
| Release notes page | Actions/Open/OpenReleaseNotesAction.cs, Views/ReleaseNotesPage.xaml | Missing | |
| Open log file (Ctrl+.) / location (Ctrl+Shift+.) | Actions/Open/OpenLogFile*.cs | Missing | No logging |
| Updates (store, sideload) | Services/App/AppUpdate*Service.cs | Missing | |
| Localization (47+ languages) | Strings/ | Missing | English only |
| Accessibility and access keys | XAML throughout | Partial | Whatever eframe provides; no access keys |
| Non-Latin file names | n/a | Done | System fonts |
| Crash reporting | Utils/Logger/, App.xaml.cs | Missing | Sentry; product decision |

## 24. Services, background process, tray

Files splits shell work into `Files.App.Server`, an out-of-process host. A Rust port may keep this in-process, but the user-visible behaviour below still has to exist.

| Feature | Reference | Status | Notes |
| --- | --- | --- | --- |
| Shell context menu host (classic and Windows 11 commands, packaged apps, cloud commands, timeouts) | Files.App.Server/Shell/ | Partial | Classic menu only, in-process |
| ShellNew entries with registry monitoring | Files.App.Server/Services/ShellService.cs, Caching/ShellNewRegistryMonitor.cs | Missing | |
| Drive catalog, properties, device removal | Files.App.Server/Services/DriveService.cs, Caching/DeviceRemovalMonitor.cs | Partial | One-off letter probe |
| Icon service and cache | Files.App.Server/Services/IconService.cs | Missing | |
| Pinned folders, libraries, recent items, network locations | Files.App.Server/Services/PinnedFoldersService.cs, LocationService.cs | Missing | |
| Recycle Bin watching and queries | Files.App.Server/Services/RecycleBinService.cs | Missing | |
| Settings store, change monitoring, import | Files.App.Server/Services/SettingsService.cs, Settings/ | Missing | |
| Tagged files catalog | Files.App.Server/Services/FileTagsService.cs, Tags/ | Missing | |
| Jump list (taskbar recent and pinned folders) | Files.App.Server/Services/JumpListService.cs, Services/Windows/WindowsJumpListService.cs | Missing | |
| Update and release-notes checks, launcher update | Files.App.Server/Services/UpdateService.cs | Missing | |
| Tray icon: click to open; menu Documentation, Quit | Files.App.Server/Tray/ | Missing | |
| Keep running in background for fast reopen, with first-time toast | App.xaml.cs, Helpers/Application/AppToastNotificationHelper.cs | Missing | |
| Post-update task (refresh jump list, delete old logs) | Files.App.BackgroundTasks/UpdateTask.cs | Missing | |

## 25. Shell integration: launcher, Open/Save dialogs, command line

| Feature | Reference | Status | Notes |
| --- | --- | --- | --- |
| Command line: open a folder | Utils/CommandLine/CommandLineParser.cs | Partial | `riles <folder>` only |
| Command line: `-Directory`, `-Select`, `-Tag`, `-OutputPath`, shell paths | Utils/CommandLine/CommandLineParser.cs, MainWindow.xaml.cs | Missing | |
| Protocol activation, execution alias, single instance routing | Package.appxmanifest, Program.cs | Missing | |
| Archive file type association | Package.appxmanifest | Missing | |
| Start at login | Package.appxmanifest (windows.startupTask) | Missing | |
| Default file manager launcher (Win+E, open folder, select item, fall back to Explorer, self-remove after uninstall) | Files.App.Launcher/FilesLauncher.cpp, OpenInFolder.cpp | Missing | |
| Custom Open dialog (COM `IFileOpenDialog` replacement; filters, multi-select, returns paths) | Files.App.OpenDialog/ | Missing | |
| Custom Save dialog (COM `IFileSaveDialog` replacement; name, type, extension) | Files.App.SaveDialog/ | Missing | |
| Install / distribution package | Package.appxmanifest | Partial | `.github/workflows/release.yml` exists; not verified here |

## Rust behaviour that differs from Files

- Backspace goes Up; in Files it goes Back.
- Delete never asks for confirmation.
- Name conflicts on copy or move are resolved silently as `name (2)`.
