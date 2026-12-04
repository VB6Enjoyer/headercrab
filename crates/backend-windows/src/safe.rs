//! Safe saving: changes are written to a temporary copy, checked, and only
//! then swapped in for the original. The temporary copy never outlives the
//! save, whether it succeeds or fails.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use headercrab_core::{Error, Result};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Storage::FileSystem::{
    ReplaceFileW, REPLACEFILE_IGNORE_ACL_ERRORS, REPLACEFILE_IGNORE_MERGE_ERRORS,
};

/// Prefix for temporary copies. They sit next to the original (so the swap
/// is a cheap same-drive rename) and keep its extension (so Windows picks
/// the same property handler).
pub(crate) const TEMP_PREFIX: &str = "~headercrab-";

/// A temporary copy of a file, deleted when dropped unless it has been
/// swapped in for the original.
pub(crate) struct TempCopy {
    path: PathBuf,
}

impl TempCopy {
    /// Copies `original` to `~headercrab-<name>` in the same folder. A copy
    /// left over from a crash is overwritten.
    pub(crate) fn of(original: &Path) -> Result<Self> {
        let name = original
            .file_name()
            .ok_or_else(|| Error::Unsupported(original.to_path_buf()))?;
        let mut temp_name = OsString::from(TEMP_PREFIX);
        temp_name.push(name);
        let path = original.with_file_name(temp_name);

        let temp = TempCopy { path };
        fs::copy(original, &temp.path)?;
        // The copy inherits the read-only attribute; the original was
        // already checked, so this only matters for odd ACL setups.
        let mut permissions = fs::metadata(&temp.path)?.permissions();
        if permissions.readonly() {
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
            fs::set_permissions(&temp.path, permissions)?;
        }
        Ok(temp)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Replaces `original` with this copy. `ReplaceFileW` keeps the
    /// original's creation date, permissions and other file-system
    /// details, unlike a plain rename.
    pub(crate) fn replace(self, original: &Path) -> Result<()> {
        let replaced = HSTRING::from(original.as_os_str());
        let replacement = HSTRING::from(self.path.as_os_str());
        unsafe {
            ReplaceFileW(
                &replaced,
                &replacement,
                PCWSTR::null(),
                REPLACEFILE_IGNORE_MERGE_ERRORS | REPLACEFILE_IGNORE_ACL_ERRORS,
                None,
                None,
            )
        }
        .map_err(|e| {
            Error::Backend(format!(
                "{}: couldn't save (is the file open in another program?): {}",
                original.display(),
                e.message()
            ))
        })
        // On success the temporary file no longer exists; Drop's removal
        // attempt then fails harmlessly.
    }
}

impl Drop for TempCopy {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub(crate) fn modified_time(path: &Path) -> Result<SystemTime> {
    Ok(fs::metadata(path)?.modified()?)
}

pub(crate) fn set_modified_time(path: &Path, time: SystemTime) -> Result<()> {
    fs::OpenOptions::new()
        .write(true)
        .open(path)?
        .set_modified(time)?;
    Ok(())
}
