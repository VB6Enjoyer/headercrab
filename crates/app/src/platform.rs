//! The few things that differ between operating systems.

use std::path::{Path, PathBuf};

#[cfg(not(windows))]
use headercrab_core::Error;
use headercrab_core::{MetadataBackend, Result};

/// The metadata backend for this platform. On Windows this also keeps COM
/// initialized on the calling thread, so create it on the thread that uses it.
pub fn backend() -> Result<Box<dyn MetadataBackend>> {
    #[cfg(windows)]
    {
        Ok(Box::new(headercrab_backend_windows::WindowsBackend::new()?))
    }
    #[cfg(not(windows))]
    {
        Err(Error::Backend(
            "this platform isn't supported yet (Linux support is planned)".into(),
        ))
    }
}

/// A still frame for a video, as RGBA: (width, height, pixels).
pub fn video_frame(path: &Path, size: u32) -> Result<(u32, u32, Vec<u8>)> {
    #[cfg(windows)]
    {
        let frame = headercrab_backend_windows::thumbnail(path, size)?;
        Ok((frame.width, frame.height, frame.pixels))
    }
    #[cfg(not(windows))]
    {
        let _ = (path, size);
        Err(Error::Backend(
            "video previews aren't supported here yet".into(),
        ))
    }
}

/// Opens a file in the program the system uses for it (e.g. a video player).
pub fn open_in_default_app(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    let mut command = std::process::Command::new("explorer");
    #[cfg(not(windows))]
    let mut command = std::process::Command::new("xdg-open");
    command.arg(path).spawn().map(|_| ())
}

/// Fonts that cover Japanese (and other CJK) text, tried in order. egui's
/// built-in fonts don't, so without one of these such text shows as boxes.
pub fn cjk_font_candidates() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        let fonts = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
            .join("Fonts");
        ["YuGothM.ttc", "meiryo.ttc", "msgothic.ttc"]
            .iter()
            .map(|name| fonts.join(name))
            .collect()
    }
    #[cfg(not(windows))]
    {
        [
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
        ]
        .iter()
        .map(PathBuf::from)
        .collect()
    }
}
