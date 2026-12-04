use std::fmt;
use std::path::PathBuf;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug)]
pub enum Error {
    /// The file isn't a JPG or MP4.
    Unsupported(PathBuf),
    /// A rating outside 0–5 stars.
    InvalidRating(u8),
    /// The file type can't store this field.
    FieldNotWritable {
        path: PathBuf,
        field: crate::Field,
    },
    /// The file has the read-only attribute set.
    ReadOnly(PathBuf),
    /// After writing, a field didn't read back as written. The original
    /// file was left untouched.
    VerifyFailed {
        path: PathBuf,
        field: crate::Field,
    },
    Io(std::io::Error),
    /// An error reported by the platform metadata system.
    Backend(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Unsupported(path) => {
                write!(
                    f,
                    "{}: only .jpg/.jpeg and .mp4 files are supported",
                    path.display()
                )
            }
            Error::InvalidRating(stars) => write!(f, "rating must be 0–5 stars, got {stars}"),
            Error::FieldNotWritable { path, field } => {
                write!(f, "{}: this file type can't store {field}", path.display())
            }
            Error::ReadOnly(path) => write!(f, "{}: the file is read-only", path.display()),
            Error::VerifyFailed { path, field } => write!(
                f,
                "{}: {field} didn't save correctly, so the file was left unchanged",
                path.display()
            ),
            Error::Io(err) => write!(f, "{err}"),
            Error::Backend(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(err: std::io::Error) -> Self {
        Error::Io(err)
    }
}
