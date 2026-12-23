//! The file clipboard Explorer uses: `CF_HDROP` with `Preferred DropEffect`.

use crate::pidl::wide_path;
use crate::{DropEffect, Error, Result, window};
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::Globalization::{CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber,
    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{CF_HDROP, CF_UNICODETEXT};
use windows::core::w;

/// Size of the `DROPFILES` header in front of the names.
const HEADER: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileClipboard {
    pub paths: Vec<PathBuf>,
    /// `Move` after a cut, otherwise `Copy` (or `Link`).
    pub effect: DropEffect,
    /// Pass to [`clear_if_unchanged`] after pasting a cut.
    pub sequence: u32,
}

/// Encodes a `CF_HDROP` block.
pub fn encode_drop_files(paths: &[PathBuf]) -> Result<Vec<u8>> {
    if paths.is_empty() {
        return Err(Error::Invalid("no items"));
    }
    let mut bytes = vec![0u8; HEADER];
    bytes[..4].copy_from_slice(&(HEADER as u32).to_le_bytes());
    // fWide: the names are UTF-16.
    bytes[16..20].copy_from_slice(&1u32.to_le_bytes());
    for path in paths {
        for unit in wide_path(path)?.into_iter().chain([0]) {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
    }
    bytes.extend_from_slice(&[0, 0]);
    Ok(bytes)
}

/// Decodes a `CF_HDROP` block, wide or ANSI. `None` if it is malformed.
pub fn decode_drop_files(bytes: &[u8]) -> Option<Vec<PathBuf>> {
    let offset = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
    let wide = u32::from_le_bytes(bytes.get(16..HEADER)?.try_into().ok()?) != 0;
    if offset < HEADER {
        return None;
    }
    let names = bytes.get(offset..)?;
    let units: Vec<u16> = if wide {
        names
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect()
    } else {
        ansi_to_wide(names)?
    };
    let mut paths = Vec::new();
    let mut rest = units.as_slice();
    loop {
        // Every name is terminated, and an empty one ends the list.
        let end = rest.iter().position(|&unit| unit == 0)?;
        if end == 0 {
            return Some(paths);
        }
        paths.push(OsString::from_wide(&rest[..end]).into());
        rest = &rest[end + 1..];
    }
}

fn ansi_to_wide(bytes: &[u8]) -> Option<Vec<u16>> {
    if bytes.is_empty() {
        return None;
    }
    let flags = MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0);
    // SAFETY: the slices carry their own lengths.
    unsafe {
        let length = MultiByteToWideChar(CP_ACP, flags, bytes, None);
        let mut wide = vec![0; usize::try_from(length).ok()?];
        (MultiByteToWideChar(CP_ACP, flags, bytes, Some(&mut wide)) > 0).then_some(wide)
    }
}

pub fn encode_drop_effect(effect: DropEffect) -> [u8; 4] {
    // Explorer offers a copy as "copy or link".
    let bits = match effect {
        DropEffect::Copy => DropEffect::Copy.raw().0 | DropEffect::Link.raw().0,
        other => other.raw().0,
    };
    bits.to_le_bytes()
}

pub fn decode_drop_effect(bytes: &[u8]) -> Option<DropEffect> {
    let bits = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?);
    Some(DropEffect::from_bits(bits))
}

pub(crate) fn format(name: windows::core::PCWSTR) -> u32 {
    // SAFETY: the name is a terminated literal.
    unsafe { RegisterClipboardFormatW(name) }
}

pub fn sequence_number() -> u32 {
    // SAFETY: takes no arguments.
    unsafe { GetClipboardSequenceNumber() }
}

/// Whether there are files to paste. Cheap enough to call while drawing.
pub fn has_files() -> bool {
    // SAFETY: only asks about a format.
    unsafe { IsClipboardFormatAvailable(u32::from(CF_HDROP.0)).is_ok() }
}

/// Puts `paths` on the clipboard, to be copied or (`Move`) cut. Returns the sequence number.
///
/// The paths are also offered as text, one per line, so a text field can paste them.
/// Do not set the clipboard text separately: that would remove the files.
pub fn write_files(owner: isize, paths: &[PathBuf], effect: DropEffect) -> Result<u32> {
    if owner == 0 {
        // Without an owner window Windows rejects the data after emptying the clipboard.
        return Err(Error::Invalid("the clipboard needs a window"));
    }
    let files = encode_drop_files(paths)?;
    let text: Vec<u8> = paths
        .iter()
        .map(|path| path.to_string_lossy())
        .collect::<Vec<_>>()
        .join("\r\n")
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    {
        let _open = Open::new(owner)?;
        // SAFETY: the clipboard is open.
        unsafe { EmptyClipboard()? };
        set(u32::from(CF_HDROP.0), &files)?;
        set(
            format(w!("Preferred DropEffect")),
            &encode_drop_effect(effect),
        )?;
        set(u32::from(CF_UNICODETEXT.0), &text)?;
    }
    Ok(sequence_number())
}

/// The files on the clipboard, or `None` if it holds something else.
pub fn read_files(owner: isize) -> Result<Option<FileClipboard>> {
    if !has_files() {
        return Ok(None);
    }
    let _open = Open::new(owner)?;
    let Some(paths) = get(u32::from(CF_HDROP.0)).and_then(|bytes| decode_drop_files(&bytes)) else {
        return Ok(None);
    };
    let effect = get(format(w!("Preferred DropEffect")))
        .and_then(|bytes| decode_drop_effect(&bytes))
        .filter(|&effect| effect != DropEffect::None)
        .unwrap_or(DropEffect::Copy);
    Ok(Some(FileClipboard {
        paths,
        effect,
        sequence: sequence_number(),
    }))
}

/// Empties the clipboard if nothing was copied since `sequence`, as after pasting a cut.
pub fn clear_if_unchanged(owner: isize, sequence: u32) -> Result<bool> {
    let _open = Open::new(owner)?;
    if sequence_number() != sequence {
        return Ok(false);
    }
    // SAFETY: the clipboard is open.
    unsafe { EmptyClipboard()? };
    Ok(true)
}

struct Open;

impl Open {
    fn new(owner: isize) -> Result<Self> {
        let mut attempt = 0;
        loop {
            // SAFETY: a stale window handle only makes the call fail.
            match unsafe { OpenClipboard(Some(window(owner))) } {
                Ok(()) => return Ok(Self),
                Err(error) if attempt == 10 => return Err(error.into()),
                // Another program has it open for a moment.
                Err(_) => thread::sleep(Duration::from_millis(20)),
            }
            attempt += 1;
        }
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: this value exists only while we hold the clipboard.
        let _ = unsafe { CloseClipboard() };
    }
}

fn set(format: u32, bytes: &[u8]) -> Result<()> {
    let memory = global(bytes)?;
    // SAFETY: the clipboard is open; on success it owns the memory, otherwise we free it.
    unsafe {
        if let Err(error) = SetClipboardData(format, Some(HANDLE(memory.0))) {
            let _ = GlobalFree(Some(memory));
            return Err(error.into());
        }
    }
    Ok(())
}

fn get(format: u32) -> Option<Vec<u8>> {
    // SAFETY: the clipboard is open, and the handle stays its property.
    unsafe {
        let handle = GetClipboardData(format).ok()?;
        read_global(HGLOBAL(handle.0))
    }
}

/// A movable global block holding `bytes`, the currency of the clipboard and OLE.
pub(crate) fn global(bytes: &[u8]) -> Result<HGLOBAL> {
    // SAFETY: the block is as large as the data copied into it.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
        let target = GlobalLock(memory).cast::<u8>();
        if target.is_null() {
            let _ = GlobalFree(Some(memory));
            return Err(windows::core::Error::from_thread().into());
        }
        target.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
        let _ = GlobalUnlock(memory);
        Ok(memory)
    }
}

/// # Safety
/// `memory` must be a valid global block.
pub(crate) unsafe fn read_global(memory: HGLOBAL) -> Option<Vec<u8>> {
    // SAFETY: the size bounds the slice, which is copied before unlocking.
    unsafe {
        let size = GlobalSize(memory);
        let data = GlobalLock(memory).cast::<u8>();
        if data.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(data, size).to_vec();
        let _ = GlobalUnlock(memory);
        Some(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drop_files_round_trip() {
        let paths = vec![
            PathBuf::from(r"C:\a b\file.txt"),
            PathBuf::from(r"\\server\share\ünï 文件"),
        ];
        let bytes = encode_drop_files(&paths).unwrap();
        assert_eq!(&bytes[..4], &20u32.to_le_bytes());
        assert_eq!(&bytes[bytes.len() - 4..], &[0; 4]);
        assert_eq!(decode_drop_files(&bytes), Some(paths));
    }

    #[test]
    fn verbatim_prefixes_are_removed() {
        let paths = [r"\\?\C:\x", r"\\?\UNC\server\share\y"].map(PathBuf::from);
        let decoded = decode_drop_files(&encode_drop_files(&paths).unwrap()).unwrap();
        assert_eq!(
            decoded,
            [r"C:\x", r"\\server\share\y"].map(PathBuf::from).to_vec()
        );
    }

    #[test]
    fn ansi_and_malformed_blocks() {
        let mut ansi = vec![0u8; 20];
        ansi[0] = 20;
        ansi.extend_from_slice(b"C:\\a\0\0");
        assert_eq!(decode_drop_files(&ansi), Some(vec![r"C:\a".into()]));
        assert_eq!(decode_drop_files(&ansi[..ansi.len() - 2]), None);
        assert_eq!(decode_drop_files(&[1, 2, 3]), None);
    }

    #[test]
    fn relative_and_empty_lists_are_refused() {
        assert!(encode_drop_files(&[]).is_err());
        assert!(encode_drop_files(&["relative".into()]).is_err());
    }

    #[test]
    fn drop_effects() {
        for effect in [DropEffect::Copy, DropEffect::Move, DropEffect::Link] {
            assert_eq!(
                decode_drop_effect(&encode_drop_effect(effect)),
                Some(effect)
            );
        }
        assert_eq!(encode_drop_effect(DropEffect::Copy), [5, 0, 0, 0]);
        assert_eq!(decode_drop_effect(&[2]), None);
    }
}
