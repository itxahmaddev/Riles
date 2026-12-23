//! Windows shell integration for Riles: the file clipboard, drag and drop, the
//! Explorer context menu and cloud drive detection.
//!
//! Window handles are passed as `isize`, the value of
//! `raw_window_handle::Win32WindowHandle::hwnd`. The crate is empty on other systems.
#![cfg(windows)]

pub mod clipboard;
pub mod cloud;
pub mod context_menu;
pub mod dragdrop;
mod effect;
mod pidl;

pub use effect::DropEffect;

use std::fmt;

#[derive(Debug)]
pub enum Error {
    /// An argument the shell cannot work with.
    Invalid(&'static str),
    /// A third-party handler did not answer in time, or too many are still stuck.
    TimedOut,
    /// The thread talking to the shell ended, usually because a handler panicked.
    Lost,
    Windows(windows::core::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(what) => f.write_str(what),
            Self::TimedOut => f.write_str("a shell extension is not responding"),
            Self::Lost => f.write_str("the shell menu is no longer available"),
            Self::Windows(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Windows(error) => Some(error),
            _ => None,
        }
    }
}

impl From<windows::core::Error> for Error {
    fn from(error: windows::core::Error) -> Self {
        Self::Windows(error)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

fn window(handle: isize) -> windows::Win32::Foundation::HWND {
    windows::Win32::Foundation::HWND(handle as *mut std::ffi::c_void)
}
