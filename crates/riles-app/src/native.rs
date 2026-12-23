//! The window side of drag and drop: the drop target, and starting drags from a window
//! message, so that the window keeps drawing while the drag runs.

use crate::dnd;
use eframe::egui;
use riles_shell::dragdrop::{self, Allowed, DropTargetRegistration};
use std::cell::RefCell;
use std::rc::Rc;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP, WM_NCDESTROY};

const START_DRAG: u32 = WM_APP + 0x52;
const SUBCLASS: usize = 0x5249;

struct Context {
    state: Rc<RefCell<dnd::State>>,
    ctx: egui::Context,
}

pub struct Window {
    hwnd: isize,
    context: *mut Context,
    _target: DropTargetRegistration,
}

fn window(hwnd: isize) -> HWND {
    HWND(hwnd as *mut std::ffi::c_void)
}

impl Window {
    /// Call on the thread that owns the window.
    pub fn new(
        hwnd: isize,
        state: Rc<RefCell<dnd::State>>,
        ctx: egui::Context,
    ) -> Result<Self, String> {
        let (shared, painter) = (state.clone(), ctx.clone());
        let target = dragdrop::register_drop_target(hwnd, move |event| {
            let scale = painter.pixels_per_point();
            painter.request_repaint();
            shared
                .try_borrow_mut()
                .map(|mut state| dnd::handle(&mut state, event, scale))
                .unwrap_or_default()
        })
        .map_err(|error| error.to_string())?;
        let context = Box::into_raw(Box::new(Context { state, ctx }));
        // SAFETY: the context lives until the subclass is removed in `drop`.
        let installed =
            unsafe { SetWindowSubclass(window(hwnd), Some(procedure), SUBCLASS, context as usize) };
        if !installed.as_bool() {
            // SAFETY: nothing else holds the pointer.
            drop(unsafe { Box::from_raw(context) });
            return Err("cannot watch the window".to_owned());
        }
        Ok(Self {
            hwnd,
            context,
            _target: target,
        })
    }

    /// Drags the files in `State::outgoing` once the current frame is over.
    pub fn start_drag(&self) {
        // SAFETY: posting has no memory requirements.
        let _ = unsafe { PostMessageW(Some(window(self.hwnd)), START_DRAG, WPARAM(0), LPARAM(0)) };
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: after removal the procedure is not called again; a drag cannot be on the
        // stack here, since the app is not dropped from inside one.
        unsafe {
            if RemoveWindowSubclass(window(self.hwnd), Some(procedure), SUBCLASS).as_bool() {
                drop(Box::from_raw(self.context));
            }
        }
    }
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    data: usize,
) -> LRESULT {
    if message == START_DRAG {
        // SAFETY: `data` is the context installed with this procedure.
        let context = unsafe { &*(data as *const Context) };
        let (state, ctx) = (context.state.clone(), context.ctx.clone());
        // Nothing stays borrowed during the drag, which redraws and receives drops.
        let paths = std::mem::take(&mut state.borrow_mut().outgoing);
        if !paths.is_empty() {
            let result = dragdrop::drag_files(hwnd.0 as isize, &paths, Allowed::ALL);
            let mut state = state.borrow_mut();
            // Whatever the answer, nothing is deleted here; the folders are read again.
            state.finished = true;
            state.hover = None;
            state.hover_tab = None;
            state.failed = result.err().map(|e| format!("Cannot drag: {e}"));
            drop(state);
            ctx.request_repaint();
        }
        return LRESULT(0);
    }
    if message == WM_NCDESTROY {
        // SAFETY: the window is going away.
        let _ = unsafe { RemoveWindowSubclass(hwnd, Some(procedure), SUBCLASS) };
    }
    // SAFETY: the messages of a window being subclassed.
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}
