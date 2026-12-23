//! Reading the registry.

use windows::Win32::System::Registry::{
    HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_DWORD,
    RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegEnumValueW, RegGetValueW, RegOpenKeyExW,
};
use windows::core::{HSTRING, PWSTR};

pub(super) const CLASSES_ROOT: HKEY = HKEY_CLASSES_ROOT;
pub(super) const CURRENT_USER: HKEY = HKEY_CURRENT_USER;
pub(super) const LOCAL_MACHINE: HKEY = HKEY_LOCAL_MACHINE;

pub(super) struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: opened by this type and closed once.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

impl Key {
    pub(super) fn open(root: HKEY, path: &str) -> Option<Self> {
        let mut key = HKEY::default();
        // SAFETY: the name is terminated and `key` receives the handle.
        unsafe { RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &mut key) }
            .ok()
            .ok()?;
        Some(Self(key))
    }

    pub(super) fn child(&self, path: &str) -> Option<Self> {
        Self::open(self.0, path)
    }

    /// A string value, expandable ones expanded. The name `""` is the default value.
    pub(super) fn string(&self, name: &str) -> Option<String> {
        let name = HSTRING::from(name);
        let mut buffer = vec![0u16; 2048];
        let mut bytes = (buffer.len() * 2) as u32;
        // SAFETY: `bytes` is the size of the buffer.
        unsafe {
            RegGetValueW(
                self.0,
                None,
                &name,
                RRF_RT_REG_SZ,
                None,
                Some(buffer.as_mut_ptr().cast()),
                Some(&mut bytes),
            )
        }
        .ok()
        .ok()?;
        buffer.truncate(bytes as usize / 2);
        let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
        Some(String::from_utf16_lossy(&buffer[..end]))
    }

    pub(super) fn number(&self, name: &str) -> Option<u32> {
        let mut value = 0u32;
        let mut bytes = 4;
        // SAFETY: a DWORD fits the four bytes offered.
        unsafe {
            RegGetValueW(
                self.0,
                None,
                &HSTRING::from(name),
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut value).cast()),
                Some(&mut bytes),
            )
        }
        .ok()
        .ok()?;
        Some(value)
    }

    pub(super) fn subkeys(&self) -> Vec<String> {
        self.names(|index, name, length| {
            // SAFETY: `length` is the capacity of the buffer behind `name`.
            unsafe { RegEnumKeyExW(self.0, index, Some(name), length, None, None, None, None) }
                .is_ok()
        })
    }

    pub(super) fn value_names(&self) -> Vec<String> {
        self.names(|index, name, length| {
            // SAFETY: as above.
            unsafe { RegEnumValueW(self.0, index, Some(name), length, None, None, None, None) }
                .is_ok()
        })
    }

    fn names(&self, mut next: impl FnMut(u32, PWSTR, &mut u32) -> bool) -> Vec<String> {
        let mut names = Vec::new();
        // The longest value name there can be.
        let mut buffer = vec![0u16; 16_384];
        for index in 0.. {
            let mut length = buffer.len() as u32;
            if !next(index, PWSTR(buffer.as_mut_ptr()), &mut length) {
                break;
            }
            names.push(String::from_utf16_lossy(&buffer[..length as usize]));
        }
        names
    }
}
