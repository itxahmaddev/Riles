use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

/// The folder that holds all persisted data.
#[derive(Debug, Clone)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    /// Uses `dir` as the data folder. It is created on the first save.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// `%APPDATA%\Riles`.
    pub fn open_default() -> io::Result<Self> {
        let base = std::env::var_os("APPDATA")
            .filter(|value| !value.is_empty())
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "APPDATA is not set"))?;
        Ok(Self::new(PathBuf::from(base).join("Riles")))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Returns `None` if the file does not exist. A file that cannot be parsed
    /// is renamed to `*.corrupt` (keeping earlier ones) and treated as missing.
    pub(crate) fn load<T: DeserializeOwned>(&self, name: &str) -> io::Result<Option<T>> {
        let path = self.dir.join(name);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        match serde_json::from_slice(&bytes) {
            Ok(value) => Ok(Some(value)),
            Err(_) => {
                let aside = crate::fsx::free_path(&self.dir.join(format!("{name}.corrupt")), false);
                crate::fsx::move_no_replace(&path, &aside)?;
                Ok(None)
            }
        }
    }

    /// Writes to a temporary file first so a crash never leaves half a file.
    pub(crate) fn save<T: Serialize + ?Sized>(&self, name: &str, value: &T) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let bytes = serde_json::to_vec_pretty(value).map_err(io::Error::other)?;
        let temp = self.dir.join(format!("{name}.{}.tmp", std::process::id()));
        fs::write(&temp, bytes)?;
        fs::rename(&temp, self.dir.join(name)).inspect_err(|_| {
            let _ = fs::remove_file(&temp);
        })
    }
}
