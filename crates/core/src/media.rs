use std::path::Path;

/// The file types HeaderCrab edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Jpeg,
    Mp4,
}

impl MediaKind {
    /// Detects the kind from the file extension, case-insensitively.
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "jpg" | "jpeg" | "jfif" => Some(MediaKind::Jpeg),
            "mp4" | "m4v" => Some(MediaKind::Mp4),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_supported_extensions() {
        assert_eq!(
            MediaKind::from_path(Path::new("a.JPG")),
            Some(MediaKind::Jpeg)
        );
        assert_eq!(
            MediaKind::from_path(Path::new("a.jpeg")),
            Some(MediaKind::Jpeg)
        );
        assert_eq!(
            MediaKind::from_path(Path::new("dir/clip.Mp4")),
            Some(MediaKind::Mp4)
        );
    }

    #[test]
    fn rejects_everything_else() {
        assert_eq!(MediaKind::from_path(Path::new("a.png")), None);
        assert_eq!(MediaKind::from_path(Path::new("a.webp")), None);
        assert_eq!(MediaKind::from_path(Path::new("noext")), None);
    }
}
