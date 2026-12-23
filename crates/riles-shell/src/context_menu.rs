//! The Explorer context menu, read as data so the app can draw it itself.
//!
//! Every menu lives on a thread of its own in a single-threaded apartment, because the
//! handlers in it are third-party DLLs that may take seconds or never return. Calls give a
//! [`Pending`] answer to poll; nothing here blocks the UI thread.
//!
//! What this cannot protect against:
//! - A handler that **crashes** (access violation, abort, stack overflow) takes Riles with
//!   it. Only a separate helper process would isolate that, as Files does.
//! - A **hung** handler cannot be stopped. Its thread is abandoned and keeps its memory and
//!   any locks it holds; after [`MAX_BUSY`] of them no more menus are opened.
//! - A handler holding the loader lock can still freeze the whole process.
//! - Owner-drawn entries without text are left out.
//! - Only the classic menu is read, not the Windows 11 packaged commands.

use crate::{Error, Result, pidl, window};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, GetDC, GetDIBits, GetObjectW,
    HBITMAP, ReleaseDC,
};
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::UI::Shell::{
    BHID_SFUIObject, BHID_SFViewObject, CMF_EXTENDEDVERBS, CMF_NORMAL, CMINVOKECOMMANDINFO,
    CMINVOKECOMMANDINFOEX, GCS_VERBW, IContextMenu, IContextMenu2, IShellItem, SEE_MASK_NOASYNC,
    SEE_MASK_UNICODE, SHCreateItemFromParsingName,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CreatePopupMenu, DestroyMenu, DispatchMessageW, EnumThreadWindows,
    GetMenuItemCount, GetMenuItemInfoW, HMENU, IsWindowVisible, MENUITEMINFOW, MFS_CHECKED,
    MFS_DEFAULT, MFS_DISABLED, MFT_SEPARATOR, MIIM_BITMAP, MIIM_FTYPE, MIIM_ID, MIIM_STATE,
    MIIM_STRING, MIIM_SUBMENU, MSG, PM_REMOVE, PeekMessageW, SW_SHOWNORMAL, TranslateMessage,
    WM_INITMENUPOPUP,
};
use windows::core::{BOOL, HSTRING, Interface, PCSTR, PCWSTR, PSTR, PWSTR};

/// Menus that may be waiting on handlers at once, hung ones included.
pub const MAX_BUSY: usize = 8;

/// Verbs Files leaves out of the shell menu because it has commands of its own for them.
pub const FILES_OWN_VERBS: &[&str] = &[
    "opennew",
    "opencontaining",
    "opennewprocess",
    "runas",
    "runasuser",
    "pintohome",
    "PinToStartScreen",
    "cut",
    "copy",
    "paste",
    "delete",
    "properties",
    "link",
    "New",
    "Windows.ModernShare",
    "setdesktopwallpaper",
    "eject",
    "rename",
    "explore",
    "openinfiles",
    "extract",
    "copyaspath",
    "undelete",
    "empty",
    "format",
    "rotate90",
    "rotate270",
    "{9F156763-7844-4DC4-B2B1-901F640F5155}",
];

const FIRST_ID: u32 = 1;
const LAST_ID: u32 = 0x7FFF;
static BUSY: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Debug)]
pub enum Target {
    /// Selected files and folders, which must share their parent folder.
    Items(Vec<PathBuf>),
    /// The empty space of a folder.
    Background(PathBuf),
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// The longer menu Explorer shows with Shift held.
    pub extended: bool,
    /// How long opening the menu or a submenu may take.
    pub timeout: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            extended: false,
            timeout: Duration::from_secs(5),
        }
    }
}

/// Top-down RGBA with straight alpha.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Icon {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Clone, Debug, Default)]
pub struct MenuItem {
    /// Pass to [`Menu::invoke`]. `None` for separators and entries that only open a submenu.
    pub id: Option<u32>,
    pub label: String,
    /// The language-independent name, such as `open`, when the handler has one.
    pub verb: Option<String>,
    pub separator: bool,
    pub enabled: bool,
    pub checked: bool,
    /// Drawn bold: what a double click does.
    pub default: bool,
    pub icon: Option<Icon>,
    /// Pass to [`Menu::load_submenu`].
    pub submenu: Option<u32>,
}

type Job = Box<dyn FnOnce(&mut Option<Shell>) + Send>;

/// An answer that arrives later.
pub struct Pending<T> {
    reply: Receiver<Result<T>>,
    deadline: Option<Instant>,
}

impl<T> Pending<T> {
    /// The answer once it is there, `TimedOut` once it is late. Call each frame.
    pub fn poll(&mut self) -> Option<Result<T>> {
        match self.reply.try_recv() {
            Ok(answer) => Some(answer),
            Err(TryRecvError::Disconnected) => Some(Err(Error::Lost)),
            Err(TryRecvError::Empty) => self
                .deadline
                .is_some_and(|deadline| Instant::now() >= deadline)
                .then_some(Err(Error::TimedOut)),
        }
    }

    /// Blocks until the answer or the deadline. Not for the UI thread.
    pub fn wait(self) -> Result<T> {
        let Some(deadline) = self.deadline else {
            return self.reply.recv().unwrap_or(Err(Error::Lost));
        };
        match self
            .reply
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            Ok(answer) => answer,
            Err(RecvTimeoutError::Timeout) => Err(Error::TimedOut),
            Err(RecvTimeoutError::Disconnected) => Err(Error::Lost),
        }
    }
}

fn request<T: Send + 'static>(
    jobs: &Sender<Job>,
    timeout: Option<Duration>,
    work: impl FnOnce(&mut Option<Shell>) -> Result<T> + Send + 'static,
) -> Pending<T> {
    let (answer, reply) = mpsc::channel();
    // A dead worker drops the job, and with it the sender: the caller sees `Lost`.
    let _ = jobs.send(Box::new(move |shell| {
        let _ = answer.send(work(shell));
    }));
    Pending {
        reply,
        deadline: timeout.map(|timeout| Instant::now() + timeout),
    }
}

/// An open context menu. Dropping it releases the handlers.
pub struct Menu {
    jobs: Sender<Job>,
    timeout: Duration,
    items: Vec<MenuItem>,
}

impl Menu {
    /// Starts asking the shell for the menu of `target`.
    pub fn open(target: Target, options: Options) -> Result<Pending<Menu>> {
        let slot = Slot::take().ok_or(Error::TimedOut)?;
        let (jobs, queue) = mpsc::channel::<Job>();
        thread::Builder::new()
            .name("shell menu".into())
            .spawn(move || serve(queue))
            .map_err(|_| Error::Lost)?;
        let own = jobs.clone();
        Ok(request(&jobs, Some(options.timeout), move |shell| {
            let _slot = slot;
            let flags = if options.extended {
                CMF_NORMAL | CMF_EXTENDEDVERBS
            } else {
                CMF_NORMAL
            };
            let mut opened = Shell::open(&target, flags)?;
            let items = opened.read(opened.menu);
            *shell = Some(opened);
            Ok(Menu {
                jobs: own,
                timeout: options.timeout,
                items,
            })
        }))
    }

    pub fn items(&self) -> &[MenuItem] {
        &self.items
    }

    /// Fills a submenu, which many handlers ("Send to", "Open with") only do when asked.
    pub fn load_submenu(&self, submenu: u32) -> Pending<Vec<MenuItem>> {
        let slot = Slot::take();
        request(&self.jobs, Some(self.timeout), move |shell| {
            let _slot = slot.ok_or(Error::TimedOut)?;
            shell.as_mut().ok_or(Error::Lost)?.submenu(submenu)
        })
    }

    /// Runs the entry with this [`MenuItem::id`], with dialogs owned by `owner`.
    ///
    /// There is no deadline: the command may be showing a dialog. Dropping the `Menu` does
    /// not cancel it. Some handlers disable or block their owner window while they work;
    /// pass 0 to keep the app independent of them.
    pub fn invoke(&self, id: u32, owner: isize) -> Pending<()> {
        allow_foreground();
        request(&self.jobs, None, move |shell| {
            shell
                .as_ref()
                .ok_or(Error::Lost)?
                .invoke(Command::Id(id), window(owner))
        })
    }

    /// Runs a command by its verb, such as `properties`.
    pub fn invoke_verb(&self, verb: &str, owner: isize) -> Pending<()> {
        allow_foreground();
        let verb = verb.to_owned();
        request(&self.jobs, None, move |shell| {
            shell
                .as_ref()
                .ok_or(Error::Lost)?
                .invoke(Command::Verb(&verb), window(owner))
        })
    }
}

/// Lets the program a command starts come to the front. Only works from the UI thread.
fn allow_foreground() {
    const ANY: u32 = u32::MAX;
    // SAFETY: grants a permission, nothing more.
    let _ = unsafe { AllowSetForegroundWindow(ANY) };
}

/// Counts a thread as busy with handlers until the job ends, which may be never.
struct Slot;

impl Slot {
    fn take() -> Option<Self> {
        BUSY.try_update(Ordering::SeqCst, Ordering::SeqCst, |busy| {
            (busy < MAX_BUSY).then_some(busy + 1)
        })
        .ok()
        .map(|_| Self)
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        BUSY.fetch_sub(1, Ordering::SeqCst);
    }
}

fn serve(queue: Receiver<Job>) {
    // SAFETY: this thread is ours from start to end.
    if unsafe { OleInitialize(None) }.is_err() {
        return;
    }
    let mut shell = None;
    loop {
        match queue.recv_timeout(Duration::from_millis(15)) {
            Ok(job) => job(&mut shell),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        pump();
    }
    drop(shell);
    // Commands may have left dialogs or a data object that live on this apartment.
    let closed = Instant::now();
    while closed.elapsed() < Duration::from_secs(10) || has_visible_window() {
        pump();
        thread::sleep(Duration::from_millis(15));
    }
    // SAFETY: balances the call above, after every COM object is released.
    unsafe { OleUninitialize() };
}

fn pump() {
    let mut message = MSG::default();
    // SAFETY: a standard message loop over this thread's queue.
    unsafe {
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

fn has_visible_window() -> bool {
    unsafe extern "system" fn visible(hwnd: HWND, found: LPARAM) -> BOOL {
        // SAFETY: `found` points at the flag below for the whole enumeration.
        unsafe {
            if IsWindowVisible(hwnd).as_bool() {
                *(found.0 as *mut bool) = true;
            }
        }
        true.into()
    }
    let mut found = false;
    // SAFETY: the callback only runs during the call.
    unsafe {
        let thread = windows::Win32::System::Threading::GetCurrentThreadId();
        let _ = EnumThreadWindows(thread, Some(visible), LPARAM(&raw mut found as isize));
    }
    found
}

enum Command<'a> {
    Id(u32),
    Verb(&'a str),
}

/// The COM side of a menu, confined to its thread.
struct Shell {
    context: IContextMenu,
    menu: HMENU,
    directory: Option<HSTRING>,
    /// Submenus by the id handed out, with their position in the parent.
    submenus: HashMap<u32, (HMENU, u32)>,
    next_submenu: u32,
}

impl Drop for Shell {
    fn drop(&mut self) {
        // SAFETY: created by `open` and destroyed once, submenus with it.
        let _ = unsafe { DestroyMenu(self.menu) };
    }
}

impl Shell {
    fn open(target: &Target, flags: u32) -> Result<Self> {
        let (context, directory) = match target {
            Target::Items(paths) => {
                let parent = paths.first().and_then(|path| path.parent());
                if paths.iter().any(|path| path.parent() != parent) {
                    return Err(Error::Invalid("the items are in different folders"));
                }
                let items = pidl::item_array(paths)?;
                // SAFETY: the standard context menu handler of an item array.
                let context = unsafe { items.BindToHandler(None, &BHID_SFUIObject) }?;
                (context, parent)
            }
            Target::Background(folder) => {
                let mut name = pidl::wide_path(folder)?;
                name.push(0);
                // SAFETY: `name` is terminated; the view object provides the background menu.
                let context = unsafe {
                    let item: IShellItem =
                        SHCreateItemFromParsingName(PCWSTR(name.as_ptr()), None)?;
                    item.BindToHandler(None, &BHID_SFViewObject)?
                };
                (context, Some(folder.as_path()))
            }
        };
        let context: IContextMenu = context;
        // SAFETY: the menu is owned by the returned value from here on.
        let shell = unsafe {
            Self {
                context,
                menu: CreatePopupMenu()?,
                directory: directory.map(|path| HSTRING::from(path.as_os_str())),
                submenus: HashMap::new(),
                next_submenu: 0,
            }
        };
        // SAFETY: a valid menu and an id range of our own.
        unsafe {
            shell
                .context
                .QueryContextMenu(shell.menu, 0, FIRST_ID, LAST_ID, flags)
                .ok()?;
        }
        Ok(shell)
    }

    fn submenu(&mut self, id: u32) -> Result<Vec<MenuItem>> {
        let &(menu, position) = self
            .submenus
            .get(&id)
            .ok_or(Error::Invalid("no such submenu"))?;
        if let Ok(context) = self.context.cast::<IContextMenu2>() {
            // SAFETY: the message Windows would send before showing this submenu.
            // Handlers that do not care return an error, which is fine.
            let _ = unsafe {
                context.HandleMenuMsg(
                    WM_INITMENUPOPUP,
                    WPARAM(menu.0 as usize),
                    LPARAM(position as isize),
                )
            };
        }
        Ok(self.read(menu))
    }

    fn read(&mut self, menu: HMENU) -> Vec<MenuItem> {
        // SAFETY: `menu` belongs to the tree this value owns.
        let count = unsafe { GetMenuItemCount(Some(menu)) };
        let mut items: Vec<MenuItem> = Vec::new();
        for position in 0..u32::try_from(count).unwrap_or(0) {
            let mut text = [0u16; 512];
            let mut info = MENUITEMINFOW {
                cbSize: size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_BITMAP | MIIM_FTYPE | MIIM_ID | MIIM_STATE | MIIM_STRING | MIIM_SUBMENU,
                dwTypeData: PWSTR(text.as_mut_ptr()),
                cch: text.len() as u32 - 1,
                ..Default::default()
            };
            // SAFETY: the buffer is as long as `cch` says.
            if unsafe { GetMenuItemInfoW(menu, position, true, &mut info) }.is_err() {
                continue;
            }
            if info.fType.0 & MFT_SEPARATOR.0 != 0 {
                // No leading or doubled separators.
                if items.last().is_some_and(|item| !item.separator) {
                    items.push(MenuItem {
                        separator: true,
                        ..MenuItem::default()
                    });
                }
                continue;
            }
            let length = text.iter().position(|&unit| unit == 0).unwrap_or(0);
            let label = plain_label(&String::from_utf16_lossy(&text[..length]));
            if label.is_empty() {
                continue;
            }
            let offset = (FIRST_ID..=LAST_ID)
                .contains(&info.wID)
                .then(|| info.wID - FIRST_ID);
            let submenu = (!info.hSubMenu.is_invalid()).then(|| {
                self.next_submenu += 1;
                self.submenus
                    .insert(self.next_submenu, (info.hSubMenu, position));
                self.next_submenu
            });
            items.push(MenuItem {
                id: offset.filter(|_| submenu.is_none()),
                label,
                verb: offset.and_then(|offset| self.verb(offset)),
                separator: false,
                enabled: info.fState.0 & MFS_DISABLED.0 == 0,
                checked: info.fState.0 & MFS_CHECKED.0 != 0,
                default: info.fState.0 & MFS_DEFAULT.0 != 0,
                icon: icon(info.hbmpItem),
                submenu,
            });
        }
        if items.last().is_some_and(|item| item.separator) {
            items.pop();
        }
        items
    }

    fn verb(&self, offset: u32) -> Option<String> {
        // Some handlers (NVIDIA's among them) crash on large offsets.
        if offset > 5000 {
            return None;
        }
        let mut buffer = [0u16; 512];
        // SAFETY: with the wide flag the buffer is filled as UTF-16; its length is in units.
        unsafe {
            self.context
                .GetCommandString(
                    offset as usize,
                    GCS_VERBW,
                    None,
                    PSTR(buffer.as_mut_ptr().cast()),
                    buffer.len() as u32 - 1,
                )
                .ok()?;
        }
        let length = buffer.iter().position(|&unit| unit == 0)?;
        (length > 0).then(|| String::from_utf16_lossy(&buffer[..length]))
    }

    fn invoke(&self, command: Command<'_>, owner: HWND) -> Result<()> {
        let (ansi, wide);
        let (verb, verb_wide) = match command {
            // An id travels in place of the string pointer.
            Command::Id(id) if id <= LAST_ID => (
                PCSTR(id as usize as *const u8),
                PCWSTR(id as usize as *const u16),
            ),
            Command::Id(_) => return Err(Error::Invalid("no such menu entry")),
            Command::Verb(verb) => {
                if verb.is_empty() || !verb.is_ascii() || verb.contains('\0') {
                    return Err(Error::Invalid("not a verb"));
                }
                ansi = format!("{verb}\0");
                wide = HSTRING::from(verb);
                (PCSTR(ansi.as_ptr()), PCWSTR(wide.as_ptr()))
            }
        };
        let info = CMINVOKECOMMANDINFOEX {
            cbSize: size_of::<CMINVOKECOMMANDINFOEX>() as u32,
            // Finish before returning, since the apartment may go away afterwards.
            fMask: SEE_MASK_UNICODE | SEE_MASK_NOASYNC,
            hwnd: owner,
            lpVerb: verb,
            lpVerbW: verb_wide,
            lpDirectoryW: self
                .directory
                .as_ref()
                .map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        // SAFETY: the extended structure starts with the plain one and states its size;
        // every string outlives the call.
        unsafe {
            self.context
                .InvokeCommand((&raw const info).cast::<CMINVOKECOMMANDINFO>())?;
        }
        Ok(())
    }
}

/// Removes the `&` that marks a shortcut letter, and any shortcut after a tab.
fn plain_label(text: &str) -> String {
    let text = text.split('\t').next().unwrap_or_default();
    let mut label = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '&' {
            label.push(c);
        } else if let Some(next) = chars.next() {
            label.push(next);
        }
    }
    label
}

fn icon(bitmap: HBITMAP) -> Option<Icon> {
    // Small values and -1 are the system's predefined pictures, not bitmaps.
    let value = bitmap.0 as isize;
    if (-1..=16).contains(&value) {
        return None;
    }
    let mut info = BITMAP::default();
    // SAFETY: `info` is as large as the size passed.
    let copied = unsafe {
        GetObjectW(
            bitmap.into(),
            size_of::<BITMAP>() as i32,
            Some((&raw mut info).cast()),
        )
    };
    let (width, height) = (info.bmWidth, info.bmHeight.abs());
    if copied == 0 || !(1..=256).contains(&width) || !(1..=256).contains(&height) {
        return None;
    }
    let mut header = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // Negative: rows from the top down.
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut pixels = vec![0u8; width as usize * height as usize * 4];
    // SAFETY: the buffer holds `height` rows of `width` 32-bit pixels, as the header says.
    let lines = unsafe {
        let screen = GetDC(None);
        let lines = GetDIBits(
            screen,
            bitmap,
            0,
            height as u32,
            Some(pixels.as_mut_ptr().cast()),
            &mut header,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, screen);
        lines
    };
    if lines == 0 {
        return None;
    }
    to_straight_rgba(&mut pixels);
    Some(Icon {
        width: width as u32,
        height: height as u32,
        rgba: pixels,
    })
}

/// From the shell's premultiplied BGRA. A bitmap without any alpha is opaque.
fn to_straight_rgba(pixels: &mut [u8]) {
    let opaque = pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 0);
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        if opaque {
            pixel[3] = 255;
        } else if pixel[3] > 0 {
            let alpha = u16::from(pixel[3]);
            for channel in &mut pixel[..3] {
                *channel = (u16::from(*channel) * 255 / alpha).min(255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(target: Target) -> Result<Menu> {
        let options = Options {
            timeout: Duration::from_secs(60),
            ..Options::default()
        };
        Menu::open(target, options)?.wait()
    }

    #[test]
    fn file_and_background_menus_are_listed() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("menu test.txt");
        std::fs::write(&file, "x").unwrap();

        let menu = open(Target::Items(vec![file.clone()])).unwrap();
        let verbs: Vec<_> = menu.items().iter().filter_map(|i| i.verb.clone()).collect();
        assert!(verbs.iter().any(|verb| verb == "copy"), "{verbs:?}");
        assert!(menu.items().iter().any(|item| item.submenu.is_some()));
        for item in menu.items() {
            if let Some(submenu) = item.submenu {
                menu.load_submenu(submenu).wait().unwrap();
            }
        }
        assert!(menu.load_submenu(u32::MAX).wait().is_err());
        // Neither names a command, so nothing runs.
        assert!(menu.invoke(u32::MAX, 0).wait().is_err());
        assert!(menu.invoke_verb("", 0).wait().is_err());

        let background = open(Target::Background(folder.path().to_owned())).unwrap();
        assert!(!background.items().is_empty());
        assert!(file.exists());
    }

    #[test]
    fn items_must_share_a_folder() {
        let folder = tempfile::tempdir().unwrap();
        let paths = vec![folder.path().join("a"), folder.path().join("sub").join("b")];
        assert!(matches!(open(Target::Items(paths)), Err(Error::Invalid(_))));
    }

    #[test]
    fn a_hung_job_times_out() {
        let (jobs, queue) = mpsc::channel::<Job>();
        thread::spawn(move || serve(queue));
        let (release, held) = mpsc::channel::<()>();
        let stuck = request(&jobs, Some(Duration::from_millis(50)), move |_| {
            let _ = held.recv();
            Ok(())
        });
        assert!(matches!(stuck.wait(), Err(Error::TimedOut)));
        release.send(()).unwrap();
    }

    #[test]
    fn labels_and_pixels() {
        assert_eq!(plain_label("&Open\tEnter"), "Open");
        assert_eq!(plain_label("Fish && chips"), "Fish & chips");
        let mut translucent = [0, 0, 128, 128];
        to_straight_rgba(&mut translucent);
        assert_eq!(translucent, [255, 0, 0, 128]);
        let mut no_alpha = [1, 2, 3, 0];
        to_straight_rgba(&mut no_alpha);
        assert_eq!(no_alpha, [3, 2, 1, 255]);
    }
}
