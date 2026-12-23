//! Paths turned into the shell's item identifiers.

use crate::{Error, Result};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows::Win32::System::Com::{CoTaskMemFree, IBindCtx};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    IShellItemArray, SHCreateShellItemArrayFromIDLists, SHParseDisplayName,
};
use windows::core::PCWSTR;

/// An absolute, NUL-free path in the form Explorer accepts, as UTF-16 without a terminator.
pub(crate) fn wide_path(path: &Path) -> Result<Vec<u16>> {
    if !path.is_absolute() {
        return Err(Error::Invalid("the path is not absolute"));
    }
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.contains(&0) {
        return Err(Error::Invalid("the path contains a NUL"));
    }
    // `std::fs::canonicalize` adds a verbatim prefix which the shell does not parse.
    let prefix: Vec<u16> = r"\\?\".encode_utf16().collect();
    let unc: Vec<u16> = r"\\?\UNC\".encode_utf16().collect();
    if wide.starts_with(&unc) {
        wide.splice(..unc.len(), r"\\".encode_utf16());
    } else if wide.starts_with(&prefix) && wide.get(prefix.len() + 1) == Some(&u16::from(b':')) {
        wide.drain(..prefix.len());
    }
    Ok(wide)
}

pub(crate) struct Pidl(*mut ITEMIDLIST);

impl Pidl {
    pub(crate) fn parse(path: &Path) -> Result<Self> {
        let mut wide = wide_path(path)?;
        wide.push(0);
        let mut pidl = std::ptr::null_mut();
        // SAFETY: `wide` is terminated and `pidl` receives an allocation we free on drop.
        unsafe {
            SHParseDisplayName(PCWSTR(wide.as_ptr()), None::<&IBindCtx>, &mut pidl, 0, None)?;
        }
        Ok(Self(pidl))
    }

    pub(crate) fn as_ptr(&self) -> *const ITEMIDLIST {
        self.0
    }
}

impl Drop for Pidl {
    fn drop(&mut self) {
        // SAFETY: allocated by SHParseDisplayName and freed once.
        unsafe { CoTaskMemFree(Some(self.0.cast_const().cast())) }
    }
}

/// Needs COM to be initialized on the calling thread.
pub(crate) fn item_array(paths: &[PathBuf]) -> Result<IShellItemArray> {
    if paths.is_empty() {
        return Err(Error::Invalid("no items"));
    }
    let pidls = paths
        .iter()
        .map(|path| Pidl::parse(path))
        .collect::<Result<Vec<_>>>()?;
    let pointers: Vec<_> = pidls.iter().map(Pidl::as_ptr).collect();
    // SAFETY: the identifiers outlive the call, which copies them.
    Ok(unsafe { SHCreateShellItemArrayFromIDLists(&pointers)? })
}
