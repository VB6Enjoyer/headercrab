//! Reads and writes JPG and MP4 metadata by editing the file directly, in
//! the same places Windows stores it, so what you write here shows up in
//! Windows Explorer and the other way round. Used on Linux.
//!
//! | Field    | JPG                                         | MP4                        |
//! |----------|---------------------------------------------|----------------------------|
//! | Title    | XMP `dc:title`, EXIF `XPTitle` and `ImageDescription` | `©nam`           |
//! | Subject  | EXIF `XPSubject`                            | Xtra `System.Subject` key  |
//! | Rating   | XMP `xmp:Rating`, EXIF `Rating`/`RatingPercent` | Xtra `WM/SharedUserRating` |
//! | Tags     | XMP `dc:subject`, EXIF `XPKeywords`         | Xtra `WM/Category`         |
//! | Comments | EXIF `XPComment`                            | `©cmt`                     |
//! | Authors  | XMP `dc:creator`, EXIF `XPAuthor` and `Artist` | `©ART`                  |

mod exif;
mod jpeg;
mod mp4;
mod safe;
mod text;
mod xmp;

pub use safe::TEMP_PREFIX;

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use headercrab_core::{Error, Field, MediaKind, Metadata, MetadataBackend, Result, WriteOptions};

/// Edits files directly; needs no system services.
#[derive(Debug, Default, Clone, Copy)]
pub struct PortableBackend;

impl PortableBackend {
    pub fn new() -> Self {
        PortableBackend
    }
}

/// Checks the file type and resolves links, so saving replaces the real
/// file rather than the link.
fn checked_path(path: &Path) -> Result<(PathBuf, MediaKind)> {
    let kind = MediaKind::from_path(path).ok_or_else(|| Error::Unsupported(path.to_path_buf()))?;
    if !path.is_file() {
        return Err(Error::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("{}: file not found", path.display()),
        )));
    }
    Ok((fs::canonicalize(path)?, kind))
}

/// Puts the user's file name in front of format errors.
fn named(path: &Path) -> impl Fn(Error) -> Error + '_ {
    move |err| match err {
        Error::Backend(msg) => Error::Backend(format!("{}: {msg}", path.display())),
        other => other,
    }
}

fn read_file(path: &Path, kind: MediaKind) -> Result<Metadata> {
    match kind {
        MediaKind::Jpeg => jpeg::read(&fs::read(path)?),
        MediaKind::Mp4 => mp4::read(&mut File::open(path)?),
    }
}

impl MetadataBackend for PortableBackend {
    fn read(&self, path: &Path) -> Result<Metadata> {
        let (real, kind) = checked_path(path)?;
        read_file(&real, kind).map_err(named(path))
    }

    fn write(
        &self,
        path: &Path,
        metadata: &Metadata,
        fields: &[Field],
        options: &WriteOptions,
    ) -> Result<()> {
        if fields.is_empty() {
            return Ok(());
        }
        let (real, kind) = checked_path(path)?;
        if fs::metadata(&real)?.permissions().readonly() {
            return Err(Error::ReadOnly(path.to_path_buf()));
        }

        let verify = |temp: &Path| {
            let written = read_file(temp, kind).map_err(|_| Error::VerifyFailed {
                path: path.to_path_buf(),
                field: fields[0],
            })?;
            match metadata
                .changed_fields(&written)
                .into_iter()
                .find(|f| fields.contains(f))
            {
                Some(field) => Err(Error::VerifyFailed {
                    path: path.to_path_buf(),
                    field,
                }),
                None => Ok(()),
            }
        };

        match kind {
            MediaKind::Jpeg => {
                let data = fs::read(&real)?;
                let new = jpeg::write(&data, metadata, fields).map_err(named(path))?;
                safe::replace(
                    &real,
                    options.keep_modified_date,
                    |out| Ok(out.write_all(&new)?),
                    verify,
                )
            }
            MediaKind::Mp4 => {
                let plan =
                    mp4::plan(&mut File::open(&real)?, metadata, fields).map_err(named(path))?;
                // Opened again just for the copy, so it's closed before the
                // rename (Windows won't replace an open file).
                safe::replace(
                    &real,
                    options.keep_modified_date,
                    |out| plan.write(&mut File::open(&real)?, out),
                    verify,
                )
            }
        }
    }
}
