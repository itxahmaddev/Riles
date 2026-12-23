//! Just enough of the SQLite that ships with Windows to read sync programs' settings.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::Path;

const OK: c_int = 0;
const ROW: c_int = 100;
const OPEN_READONLY: c_int = 1;
#[cfg(test)]
const OPEN_READWRITE: c_int = 2;
#[cfg(test)]
const OPEN_CREATE: c_int = 4;

#[link(name = "winsqlite3", kind = "raw-dylib")]
unsafe extern "system" {
    fn sqlite3_open_v2(
        name: *const c_char,
        db: *mut *mut c_void,
        flags: c_int,
        vfs: *const c_char,
    ) -> c_int;
    fn sqlite3_close(db: *mut c_void) -> c_int;
    fn sqlite3_busy_timeout(db: *mut c_void, milliseconds: c_int) -> c_int;
    fn sqlite3_prepare_v2(
        db: *mut c_void,
        sql: *const c_char,
        length: c_int,
        statement: *mut *mut c_void,
        tail: *mut *const c_char,
    ) -> c_int;
    fn sqlite3_step(statement: *mut c_void) -> c_int;
    fn sqlite3_column_count(statement: *mut c_void) -> c_int;
    fn sqlite3_column_text(statement: *mut c_void, column: c_int) -> *const c_char;
    fn sqlite3_finalize(statement: *mut c_void) -> c_int;
}

pub(super) struct Database(*mut c_void);

impl Drop for Database {
    fn drop(&mut self) {
        // SAFETY: every statement is finalized before `rows` returns.
        unsafe { sqlite3_close(self.0) };
    }
}

impl Database {
    /// Opens an existing database for reading.
    pub(super) fn open(path: &Path) -> Option<Self> {
        if !path.is_file() {
            return None;
        }
        Self::with_flags(path, OPEN_READONLY)
    }

    #[cfg(test)]
    pub(super) fn create(path: &Path) -> Option<Self> {
        Self::with_flags(path, OPEN_READWRITE | OPEN_CREATE)
    }

    fn with_flags(path: &Path, flags: c_int) -> Option<Self> {
        let name = CString::new(path.to_str()?).ok()?;
        let mut db = std::ptr::null_mut();
        // SAFETY: the name is terminated; the handle is closed by `drop`, even on failure.
        let code = unsafe { sqlite3_open_v2(name.as_ptr(), &mut db, flags, std::ptr::null()) };
        let database = Self(db);
        if code != OK {
            return None;
        }
        // SAFETY: an open handle. The owner of the database may be writing.
        unsafe { sqlite3_busy_timeout(database.0, 500) };
        Some(database)
    }

    /// The rows of one statement as text, `None` for null. Empty if it fails.
    pub(super) fn rows(&self, sql: &str) -> Vec<Vec<Option<String>>> {
        let mut rows = Vec::new();
        let Ok(sql) = CString::new(sql) else {
            return rows;
        };
        let mut statement = std::ptr::null_mut();
        // SAFETY: the SQL is terminated; the statement is finalized below.
        unsafe {
            if sqlite3_prepare_v2(
                self.0,
                sql.as_ptr(),
                -1,
                &mut statement,
                std::ptr::null_mut(),
            ) != OK
            {
                return rows;
            }
            while sqlite3_step(statement) == ROW {
                let row = (0..sqlite3_column_count(statement))
                    .map(|column| {
                        let text = sqlite3_column_text(statement, column);
                        // The text is valid until the next step, so it is copied now.
                        (!text.is_null())
                            .then(|| CStr::from_ptr(text).to_string_lossy().into_owned())
                    })
                    .collect();
                rows.push(row);
            }
            sqlite3_finalize(statement);
        }
        rows
    }
}
