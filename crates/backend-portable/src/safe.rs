//! Safe saving: the new file is written to a temporary file next to the
//! original, flushed to disk, checked, and only then renamed over the
//! original, so a crash or error at any point leaves the original intact.
//! The temporary file never outlives the save.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use headercrab_core::Result;

/// Prefix for temporary files. They sit next to the original, so the final
/// rename stays on the same file system.
pub const TEMP_PREFIX: &str = "~headercrab-";

/// A temporary file, deleted when dropped unless it was renamed into place.
struct TempFile {
    path: PathBuf,
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Replaces the file at `path` (already resolved to a real file) with what
/// `write` produces, after `verify` accepts the temporary file.
pub fn replace(
    path: &Path,
    keep_modified: bool,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<()>,
    verify: impl FnOnce(&Path) -> Result<()>,
) -> Result<()> {
    let original = fs::metadata(path)?;
    let mut name = OsString::from(TEMP_PREFIX);
    name.push(path.file_name().unwrap_or_default());
    let temp = TempFile {
        path: path.with_file_name(name),
    };

    // A file left over from a crash is overwritten.
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&temp.path)?;
    let mut out = BufWriter::new(file);
    write(&mut out)?;
    let file = out.into_inner().map_err(|e| e.into_error())?;
    let modified: Option<SystemTime> = if keep_modified {
        Some(original.modified()?)
    } else {
        None
    };
    if let Some(time) = modified {
        file.set_modified(time)?;
    }
    file.sync_all()?;
    drop(file);
    // Same permissions as the original (on Linux, its mode bits).
    fs::set_permissions(&temp.path, original.permissions())?;

    verify(&temp.path)?;

    fs::rename(&temp.path, path)?;
    // Renamed away, so Drop's removal finds nothing.
    Ok(())
}
