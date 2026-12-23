//! Dragging files out of the window and receiving drops with their effect.
//!
//! winit registers a drop target of its own which always answers "copy" and reports
//! neither keys nor position. Build the window with
//! `ViewportBuilder::with_drag_and_drop(false)`, then call [`register_drop_target`].
//! `egui`'s `dropped_files` and `hovered_files` stay empty from then on.

use crate::clipboard::{decode_drop_files, format, global, read_global};
use crate::{DropEffect, Error, Result, pidl, window};
use std::cell::{Cell, RefCell};
use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{GlobalFree, HWND, LPARAM, POINT, POINTL, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, DVASPECT_CONTENT, FORMATETC, IDataObject, STGMEDIUM,
    STGMEDIUM_0, TYMED_HGLOBAL,
};
use windows::Win32::System::Ole::{
    CF_HDROP, DROPEFFECT, IDropSource, IDropTarget, IDropTarget_Impl, OleInitialize,
    RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop,
};
use windows::Win32::System::SystemServices::{
    MK_CONTROL, MK_RBUTTON, MK_SHIFT, MODIFIERKEYS_FLAGS,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::Shell::{
    BHID_DataObject, CLSID_DragDropHelper, IDropTargetHelper, SHDoDragDrop,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, PostMessageW, WM_LBUTTONUP, WM_RBUTTONUP,
};
use windows::core::{Ref, implement, w};

/// `MK_ALT`, which the headers define outside the metadata.
const ALT: u32 = 0x20;

/// The effects a drag source permits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Allowed {
    pub copy: bool,
    pub moving: bool,
    pub link: bool,
}

impl Allowed {
    pub const ALL: Self = Self {
        copy: true,
        moving: true,
        link: true,
    };

    pub fn contains(self, effect: DropEffect) -> bool {
        match effect {
            DropEffect::None => true,
            DropEffect::Copy => self.copy,
            DropEffect::Move => self.moving,
            DropEffect::Link => self.link,
        }
    }

    fn bits(self) -> DROPEFFECT {
        let mut bits = DROPEFFECT(0);
        for effect in [DropEffect::Copy, DropEffect::Move, DropEffect::Link] {
            if self.contains(effect) {
                bits |= effect.raw();
            }
        }
        bits
    }

    fn from_bits(bits: DROPEFFECT) -> Self {
        let has = |effect: DropEffect| bits.0 & effect.raw().0 != 0;
        Self {
            copy: has(DropEffect::Copy),
            moving: has(DropEffect::Move),
            link: has(DropEffect::Link),
        }
    }
}

/// A file drag over the window.
#[derive(Clone, Debug)]
pub struct DragInfo {
    pub paths: Vec<PathBuf>,
    /// Client position in physical pixels: divide by `pixels_per_point` for egui.
    pub x: i32,
    pub y: i32,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    /// Dragged with the right button: offer a menu instead of acting at once.
    pub right_button: bool,
    pub allowed: Allowed,
    /// What the source asks for, `None` if it does not say.
    pub preferred: DropEffect,
}

impl DragInfo {
    /// What Explorer would do when these files are dropped on the folder `destination`.
    pub fn default_effect(&self, destination: &Path) -> DropEffect {
        // Onto itself or into its own subfolder.
        if self.paths.iter().any(|path| destination.starts_with(path)) {
            return DropEffect::None;
        }
        let wanted = if self.alt || (self.ctrl && self.shift) {
            DropEffect::Link
        } else if self.ctrl {
            DropEffect::Copy
        } else if self.shift {
            DropEffect::Move
        } else if self.preferred != DropEffect::None {
            self.preferred
        } else if self.paths.iter().all(|path| same_volume(path, destination)) {
            DropEffect::Move
        } else {
            DropEffect::Copy
        };
        let here = self
            .paths
            .iter()
            .all(|path| path.parent() == Some(destination));
        if wanted == DropEffect::Move && here {
            return DropEffect::None;
        }
        [wanted, DropEffect::Copy, DropEffect::Move, DropEffect::Link]
            .into_iter()
            .find(|&effect| self.allowed.contains(effect))
            .unwrap_or_default()
    }
}

fn same_volume(a: &Path, b: &Path) -> bool {
    let volume = |path: &Path| {
        path.components()
            .next()
            .map(|c| c.as_os_str().to_ascii_lowercase())
    };
    volume(a) == volume(b)
}

#[derive(Debug)]
pub enum DragEvent {
    /// Entering or moving: answer with the effect the cursor should show.
    Over(DragInfo),
    /// Answer with the effect, then carry it out after returning.
    Drop(DragInfo),
    Leave,
}

type Handler = Box<dyn FnMut(&DragEvent) -> DropEffect>;

#[implement(IDropTarget)]
struct Target {
    hwnd: HWND,
    handler: RefCell<Handler>,
    /// The files of the drag in progress, empty if it carries none.
    paths: RefCell<Vec<PathBuf>>,
    preferred: Cell<DropEffect>,
    helper: Option<IDropTargetHelper>,
}

impl Target {
    fn new(hwnd: HWND, handler: Handler) -> Self {
        // Draws the image that follows the cursor. Drops work without it.
        // SAFETY: a standard in-process shell object.
        let helper =
            unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) }.ok();
        Self {
            hwnd,
            handler: RefCell::new(handler),
            paths: RefCell::default(),
            preferred: Cell::default(),
            helper,
        }
    }

    fn info(&self, keys: MODIFIERKEYS_FLAGS, point: &POINTL, allowed: DROPEFFECT) -> DragInfo {
        let mut client = POINT {
            x: point.x,
            y: point.y,
        };
        // SAFETY: a stale window leaves the screen position in place.
        let _ = unsafe { ScreenToClient(self.hwnd, &mut client) };
        DragInfo {
            paths: self.paths.borrow().clone(),
            x: client.x,
            y: client.y,
            ctrl: keys.0 & MK_CONTROL.0 != 0,
            shift: keys.0 & MK_SHIFT.0 != 0,
            alt: keys.0 & ALT != 0,
            right_button: keys.0 & MK_RBUTTON.0 != 0,
            allowed: Allowed::from_bits(allowed),
            preferred: self.preferred.get(),
        }
    }

    fn ask(&self, event: &DragEvent) -> DropEffect {
        // The handler can be running already if it opened something modal.
        self.handler
            .try_borrow_mut()
            .map_or(DropEffect::None, |mut handler| handler(event))
    }

    fn over(&self, keys: MODIFIERKEYS_FLAGS, point: &POINTL, effect: &mut DROPEFFECT) {
        if self.paths.borrow().is_empty() {
            *effect = DropEffect::None.raw();
            return;
        }
        let info = self.info(keys, point, *effect);
        let allowed = info.allowed;
        let answer = self.ask(&DragEvent::Over(info));
        *effect = if allowed.contains(answer) {
            answer.raw()
        } else {
            DropEffect::None.raw()
        };
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let data = data.ok()?;
        *self.paths.borrow_mut() = data_paths(data).unwrap_or_default();
        self.preferred.set(
            data_effect(data, format(w!("Preferred DropEffect")))
                .map_or(DropEffect::None, DropEffect::from_bits),
        );
        // SAFETY: OLE passes a valid in/out pointer.
        let effect = unsafe { &mut *effect };
        self.over(keys, point, effect);
        if let Some(helper) = &self.helper {
            let at = POINT {
                x: point.x,
                y: point.y,
            };
            // SAFETY: the data object and point live through the call.
            let _ = unsafe { helper.DragEnter(self.hwnd, data, &at, *effect) };
        }
        Ok(())
    }

    fn DragOver(
        &self,
        keys: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        // SAFETY: OLE passes a valid in/out pointer.
        let effect = unsafe { &mut *effect };
        self.over(keys, point, effect);
        if let Some(helper) = &self.helper {
            let at = POINT {
                x: point.x,
                y: point.y,
            };
            // SAFETY: the point lives through the call.
            let _ = unsafe { helper.DragOver(&at, *effect) };
        }
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        self.paths.borrow_mut().clear();
        self.ask(&DragEvent::Leave);
        if let Some(helper) = &self.helper {
            // SAFETY: pairs with DragEnter.
            let _ = unsafe { helper.DragLeave() };
        }
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let data = data.ok()?;
        // SAFETY: OLE passes a valid in/out pointer.
        let effect = unsafe { &mut *effect };
        if let Some(helper) = &self.helper {
            let at = POINT {
                x: point.x,
                y: point.y,
            };
            // SAFETY: the data object and point live through the call.
            let _ = unsafe { helper.Drop(data, &at, *effect) };
        }
        let info = self.info(keys, point, *effect);
        self.paths.borrow_mut().clear();
        let allowed = info.allowed;
        let answer = if info.paths.is_empty() {
            DropEffect::None
        } else {
            self.ask(&DragEvent::Drop(info))
        };
        let answer = if allowed.contains(answer) {
            answer
        } else {
            DropEffect::None
        };
        *effect = answer.raw();
        if answer == DropEffect::Move {
            // The app moves the files after this returns. Answering "move" would let the
            // source delete them first, so report an optimized move instead.
            *effect = DropEffect::None.raw();
            set_data_effect(data, format(w!("Performed DropEffect")), DropEffect::None);
            set_data_effect(
                data,
                format(w!("Logical Performed DropEffect")),
                DropEffect::Move,
            );
        }
        Ok(())
    }
}

/// Removes the drop target when dropped. Keep it as long as the window.
pub struct DropTargetRegistration {
    hwnd: HWND,
}

impl Drop for DropTargetRegistration {
    fn drop(&mut self) {
        // SAFETY: fails harmlessly once the window is gone.
        let _ = unsafe { RevokeDragDrop(self.hwnd) };
    }
}

/// Replaces the window's drop target. Call on the thread that owns the window.
///
/// `handler` runs inside OLE's message dispatch, possibly while [`drag_files`] is still on
/// the stack: keep it short, share state through a channel or `Rc<Cell<_>>`, and request a
/// repaint from it.
pub fn register_drop_target(
    hwnd: isize,
    handler: impl FnMut(&DragEvent) -> DropEffect + 'static,
) -> Result<DropTargetRegistration> {
    let hwnd = window(hwnd);
    // SAFETY: initializing again on the UI thread only counts up; it is never undone
    // because the registration lives as long as the window.
    unsafe {
        OleInitialize(None)?;
        // winit's own target, if the window has one.
        let _ = RevokeDragDrop(hwnd);
        let target: IDropTarget = Target::new(hwnd, Box::new(handler)).into();
        RegisterDragDrop(hwnd, &target)?;
    }
    Ok(DropTargetRegistration { hwnd })
}

/// Drags `paths` out of the window, returning when the button is released.
///
/// Call on the UI thread while a mouse button is held, once egui sees the pointer move far
/// enough. It runs a modal loop. Returns what the target reports: `None` covers a cancelled
/// drag and also a move the target carried out itself. Never delete the sources, whatever
/// the answer; refresh the folder instead.
pub fn drag_files(hwnd: isize, paths: &[PathBuf], allowed: Allowed) -> Result<DropEffect> {
    // Without a held button OLE would drop at once on whatever is under the cursor.
    // SAFETY: reads key state.
    let held = |key: u16| unsafe { GetAsyncKeyState(i32::from(key)) } < 0;
    let (left, right) = (held(VK_LBUTTON.0), held(VK_RBUTTON.0));
    if !left && !right {
        return Ok(DropEffect::None);
    }
    if hwnd == 0 {
        return Err(Error::Invalid("dragging needs a window"));
    }
    let hwnd = window(hwnd);
    // SAFETY: initializing again only counts up.
    unsafe { OleInitialize(None)? };
    let data = data_object(paths)?;
    // SAFETY: the data object is alive; a null source selects the shell's own.
    let effect = unsafe { SHDoDragDrop(Some(hwnd), &data, None::<&IDropSource>, allowed.bits()) }?;
    // The modal loop took the button release, so give winit one to end its own press.
    // SAFETY: posting to a window has no memory requirements.
    unsafe {
        let mut at = POINT::default();
        if GetCursorPos(&mut at).is_ok() && ScreenToClient(hwnd, &mut at).as_bool() {
            let position = LPARAM(((at.y << 16) | (at.x & 0xffff)) as isize);
            // These are virtual buttons; a swapped mouse reports them swapped.
            let message = if left { WM_LBUTTONUP } else { WM_RBUTTONUP };
            let _ = PostMessageW(Some(hwnd), message, WPARAM(0), position);
        }
    }
    Ok(DropEffect::from_bits(effect.0))
}

/// The same data object Explorer drags: `CF_HDROP`, shell identifiers and the rest.
fn data_object(paths: &[PathBuf]) -> Result<IDataObject> {
    let items = pidl::item_array(paths)?;
    // SAFETY: a standard handler of shell item arrays.
    Ok(unsafe { items.BindToHandler(None, &BHID_DataObject)? })
}

fn formatetc(format: u32) -> FORMATETC {
    FORMATETC {
        cfFormat: format as u16,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

fn data_bytes(data: &IDataObject, format: u32) -> Option<Vec<u8>> {
    // SAFETY: a global medium is requested, checked, read and released.
    unsafe {
        let mut medium = data.GetData(&formatetc(format)).ok()?;
        let bytes = (medium.tymed == TYMED_HGLOBAL.0 as u32)
            .then(|| read_global(medium.u.hGlobal))
            .flatten();
        ReleaseStgMedium(&mut medium);
        bytes
    }
}

fn data_paths(data: &IDataObject) -> Option<Vec<PathBuf>> {
    decode_drop_files(&data_bytes(data, u32::from(CF_HDROP.0))?)
}

fn data_effect(data: &IDataObject, format: u32) -> Option<u32> {
    let bytes = data_bytes(data, format)?;
    Some(u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?))
}

fn set_data_effect(data: &IDataObject, format: u32, effect: DropEffect) {
    let Ok(memory) = global(&effect.raw().0.to_le_bytes()) else {
        return;
    };
    let medium = STGMEDIUM {
        tymed: TYMED_HGLOBAL.0 as u32,
        u: STGMEDIUM_0 { hGlobal: memory },
        pUnkForRelease: ManuallyDrop::new(None),
    };
    // SAFETY: the object takes the memory on success, otherwise we free it.
    unsafe {
        if data.SetData(&formatetc(format), &medium, true).is_err() {
            let _ = GlobalFree(Some(memory));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    fn info(paths: &[&str]) -> DragInfo {
        DragInfo {
            paths: paths.iter().map(PathBuf::from).collect(),
            x: 0,
            y: 0,
            ctrl: false,
            shift: false,
            alt: false,
            right_button: false,
            allowed: Allowed::ALL,
            preferred: DropEffect::None,
        }
    }

    #[test]
    fn explorer_default_effects() {
        let mut drag = info(&[r"C:\a\file"]);
        assert_eq!(drag.default_effect(Path::new(r"C:\b")), DropEffect::Move);
        assert_eq!(drag.default_effect(Path::new(r"D:\b")), DropEffect::Copy);
        assert_eq!(drag.default_effect(Path::new(r"C:\a")), DropEffect::None);
        assert_eq!(
            drag.default_effect(Path::new(r"C:\a\file\sub")),
            DropEffect::None
        );
        drag.ctrl = true;
        assert_eq!(drag.default_effect(Path::new(r"C:\a")), DropEffect::Copy);
        drag.shift = true;
        assert_eq!(drag.default_effect(Path::new(r"C:\b")), DropEffect::Link);
        drag.allowed.link = false;
        assert_eq!(drag.default_effect(Path::new(r"C:\b")), DropEffect::Copy);
    }

    #[test]
    fn drop_target_reads_a_shell_data_object_and_hides_moves() {
        // SAFETY: this test thread is used by nothing else.
        unsafe { OleInitialize(None).unwrap() };
        let folder = tempfile::tempdir().unwrap();
        let paths: Vec<PathBuf> = ["one.txt", "two.txt"]
            .iter()
            .map(|name| folder.path().join(name))
            .collect();
        for path in &paths {
            std::fs::write(path, "x").unwrap();
        }
        let data = data_object(&paths).unwrap();
        assert_eq!(data_paths(&data).unwrap().len(), 2);

        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = seen.clone();
        let target: IDropTarget = Target::new(
            HWND::default(),
            Box::new(move |event: &DragEvent| {
                if let DragEvent::Over(info) | DragEvent::Drop(info) = event {
                    log.borrow_mut().push((info.paths.len(), info.ctrl));
                }
                DropEffect::Move
            }),
        )
        .into();
        let point = POINTL { x: 1, y: 2 };
        let mut effect = Allowed::ALL.bits();
        // SAFETY: the data object and out pointer live through the calls.
        unsafe {
            target
                .DragEnter(&data, MK_CONTROL, point, &mut effect)
                .unwrap();
            assert_eq!(effect, DropEffect::Move.raw());
            effect = Allowed::ALL.bits();
            target
                .Drop(&data, MODIFIERKEYS_FLAGS(0), point, &mut effect)
                .unwrap();
        }
        // Optimized move: the source must not delete anything.
        assert_eq!(effect, DropEffect::None.raw());
        assert_eq!(
            data_effect(&data, format(w!("Logical Performed DropEffect"))),
            Some(DropEffect::Move.raw().0)
        );
        assert_eq!(*seen.borrow(), [(2, true), (2, false)]);
        assert!(paths.iter().all(|path| path.exists()));
    }
}
