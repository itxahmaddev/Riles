//! The Windows Recycle Bin, remembering where each item went so that undo can bring it back.
//!
//! Nothing here deletes permanently: if Windows says an item cannot go to the bin, the
//! operation is refused and the item stays where it is.

use riles_data::history::Shell;
use std::io;
use std::path::{Path, PathBuf};

/// Used on the operations thread only.
pub struct RecycleBin;

impl Shell for RecycleBin {
    fn recycle(&self, path: &Path) -> io::Result<PathBuf> {
        system::recycle(path)
    }

    fn restore(&self, bin_path: &Path, to: &Path) -> io::Result<()> {
        system::restore(bin_path, to)
    }

    fn create_link(&self, _target: &Path, _link: &Path) -> io::Result<()> {
        // Riles cannot create shortcuts yet, so the history never holds one.
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// The metadata file Windows keeps next to a binned item: `$R…` is described by `$I…`.
/// `None` if `bin_path` is not an item directly inside a Recycle Bin.
fn metadata_file(bin_path: &Path) -> Option<PathBuf> {
    let name = bin_path.file_name()?.to_str()?;
    let rest = name.strip_prefix("$R")?;
    let bin = bin_path.parent()?.parent()?.file_name()?;
    bin.eq_ignore_ascii_case("$Recycle.Bin")
        .then(|| bin_path.with_file_name(format!("$I{rest}")))
}

#[cfg(windows)]
mod system {
    use super::metadata_file;
    use std::cell::RefCell;
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use windows::Win32::Foundation::{E_ABORT, RPC_E_CHANGED_MODE};
    use windows::Win32::Storage::FileSystem::{MOVE_FILE_FLAGS, MoveFileExW};
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    };
    use windows::Win32::UI::Shell::{
        FILEOPERATION_FLAGS, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
        FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE, FileOperation, IFileOperation,
        IFileOperationProgressSink, IFileOperationProgressSink_Impl, IShellItem,
        SHCreateItemFromParsingName, SIGDN_FILESYSPATH, TSF_DELETE_RECYCLE_IF_POSSIBLE,
    };
    use windows::core::{HRESULT, HSTRING, PCWSTR, Ref, Result, implement};

    #[derive(Default)]
    struct Outcome {
        /// Windows was about to delete permanently and was stopped.
        refused: bool,
        /// Where the item now is.
        binned: Option<PathBuf>,
    }

    #[implement(IFileOperationProgressSink)]
    struct Watcher(Rc<RefCell<Outcome>>);

    fn path_of(item: &IShellItem) -> Option<PathBuf> {
        // SAFETY: the returned string is owned here and freed once.
        unsafe {
            let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let path = name.to_string().ok().map(PathBuf::from);
            CoTaskMemFree(Some(name.0.cast_const().cast()));
            path
        }
    }

    impl IFileOperationProgressSink_Impl for Watcher_Impl {
        fn PreDeleteItem(&self, flags: u32, _item: Ref<IShellItem>) -> Result<()> {
            if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
                self.0.borrow_mut().refused = true;
                return Err(E_ABORT.into());
            }
            Ok(())
        }

        fn PostDeleteItem(
            &self,
            _flags: u32,
            _item: Ref<IShellItem>,
            result: HRESULT,
            binned: Ref<IShellItem>,
        ) -> Result<()> {
            if result.is_ok()
                && let Some(item) = binned.as_ref()
            {
                self.0.borrow_mut().binned = path_of(item);
            }
            Ok(())
        }

        fn StartOperations(&self) -> Result<()> {
            Ok(())
        }
        fn FinishOperations(&self, _: HRESULT) -> Result<()> {
            Ok(())
        }
        fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
            Ok(())
        }
        fn PostRenameItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            _: &PCWSTR,
            _: HRESULT,
            _: Ref<IShellItem>,
        ) -> Result<()> {
            Ok(())
        }
        fn PreMoveItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            _: Ref<IShellItem>,
            _: &PCWSTR,
        ) -> Result<()> {
            Ok(())
        }
        fn PostMoveItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            _: Ref<IShellItem>,
            _: &PCWSTR,
            _: HRESULT,
            _: Ref<IShellItem>,
        ) -> Result<()> {
            Ok(())
        }
        fn PreCopyItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            _: Ref<IShellItem>,
            _: &PCWSTR,
        ) -> Result<()> {
            Ok(())
        }
        fn PostCopyItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            _: Ref<IShellItem>,
            _: &PCWSTR,
            _: HRESULT,
            _: Ref<IShellItem>,
        ) -> Result<()> {
            Ok(())
        }
        fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
            Ok(())
        }
        fn PostNewItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            _: &PCWSTR,
            _: &PCWSTR,
            _: u32,
            _: HRESULT,
            _: Ref<IShellItem>,
        ) -> Result<()> {
            Ok(())
        }
        fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
            Ok(())
        }
        fn ResetTimer(&self) -> Result<()> {
            Ok(())
        }
        fn PauseTimer(&self) -> Result<()> {
            Ok(())
        }
        fn ResumeTimer(&self) -> Result<()> {
            Ok(())
        }
    }

    pub fn recycle(path: &Path) -> io::Result<PathBuf> {
        // Also reports a missing item as such, which the history relies on.
        path.symlink_metadata()?;
        // SAFETY: COM is initialised for this thread, and every argument outlives its call.
        let outcome = unsafe {
            let started = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            if started.is_err() && started != RPC_E_CHANGED_MODE {
                return Err(io::Error::other(windows::core::Error::from(started)));
            }
            let outcome = Rc::new(RefCell::new(Outcome::default()));
            let done = (|| -> Result<()> {
                let operation: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
                let flags: FILEOPERATION_FLAGS = FOF_ALLOWUNDO
                    | FOF_NOCONFIRMATION
                    | FOF_NOERRORUI
                    | FOF_SILENT
                    | FOFX_EARLYFAILURE
                    | FOFX_RECYCLEONDELETE;
                operation.SetOperationFlags(flags)?;
                let item: IShellItem =
                    SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None)?;
                let sink: IFileOperationProgressSink = Watcher(outcome.clone()).into();
                operation.DeleteItem(&item, &sink)?;
                operation.PerformOperations()
            })();
            if let Err(error) = done
                && !outcome.borrow().refused
            {
                return Err(io::Error::other(error));
            }
            outcome
        };
        let outcome = outcome.take();
        if outcome.refused {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Windows cannot put this item in the Recycle Bin, so it was left in place",
            ));
        }
        outcome
            .binned
            .ok_or_else(|| io::Error::other("The item was not moved to the Recycle Bin"))
    }

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain([0]).collect()
    }

    pub fn restore(bin_path: &Path, to: &Path) -> io::Result<()> {
        let metadata = metadata_file(bin_path)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Not a Recycle Bin item"))?;
        // A move within the drive that fails, rather than replaces, if `to` exists.
        // SAFETY: both strings are terminated and live through the call.
        unsafe {
            MoveFileExW(
                PCWSTR(wide(bin_path).as_ptr()),
                PCWSTR(wide(to).as_ptr()),
                MOVE_FILE_FLAGS(0),
            )
        }
        .map_err(|error| match bin_path.symlink_metadata() {
            // Emptied from the bin, for example.
            Err(missing) => missing,
            Ok(_) => io::Error::other(error),
        })?;
        // Without its item the bin entry is only a leftover.
        let _ = std::fs::remove_file(metadata);
        Ok(())
    }
}

#[cfg(not(windows))]
mod system {
    use std::io;
    use std::path::{Path, PathBuf};

    pub fn recycle(_path: &Path) -> io::Result<PathBuf> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn restore(_bin_path: &Path, _to: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::fs;

    /// Puts a file of its own making in the real Recycle Bin and takes it out again.
    #[test]
    fn a_recycled_file_comes_back_without_overwriting() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("riles-recycle-test.txt");
        fs::write(&file, "keep me").unwrap();

        let binned = RecycleBin.recycle(&file).unwrap();
        assert!(!file.exists());
        assert!(binned.exists());
        let metadata = metadata_file(&binned).expect("inside $Recycle.Bin");
        assert!(metadata.exists());

        // Something else took the name: restoring must fail and leave both alone.
        fs::write(&file, "newer").unwrap();
        assert!(RecycleBin.restore(&binned, &file).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "newer");

        let back = temp.path().join("back.txt");
        RecycleBin.restore(&binned, &back).unwrap();
        assert_eq!(fs::read_to_string(&back).unwrap(), "keep me");
        assert!(!binned.exists() && !metadata.exists());
    }

    #[test]
    fn only_bin_items_can_be_restored() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("$Rnot-in-a-bin");
        fs::write(&file, "x").unwrap();
        assert!(RecycleBin.restore(&file, &temp.path().join("y")).is_err());
        assert!(file.exists());
    }
}
