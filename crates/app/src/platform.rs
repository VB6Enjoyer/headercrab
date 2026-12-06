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
        Ok(Box::new(headercrab_backend_portable::PortableBackend::new()))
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
        let jpeg = linux_video_frame(path, size).ok_or_else(|| {
            Error::Backend("video previews need ffmpegthumbnailer or ffmpeg to be installed".into())
        })?;
        let image = image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg)
            .map_err(|e| Error::Backend(format!("couldn't read the video frame: {e}")))?
            .into_rgba8();
        Ok((image.width(), image.height(), image.into_raw()))
    }
}

/// A frame of the video as JPEG, from ffmpegthumbnailer (what most Linux
/// file managers use) or else ffmpeg, whichever is installed.
#[cfg(not(windows))]
fn linux_video_frame(path: &Path, size: u32) -> Option<Vec<u8>> {
    use std::process::{Command, Stdio};

    let run = |command: &mut Command| {
        let output = command
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        (output.status.success() && !output.stdout.is_empty()).then_some(output.stdout)
    };
    run(Command::new("ffmpegthumbnailer")
        .arg("-i")
        .arg(path)
        .args(["-o", "-", "-c", "jpeg", "-s"])
        .arg(size.to_string()))
    .or_else(|| {
        let scale = format!("scale={size}:{size}:force_original_aspect_ratio=decrease");
        run(Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(path)
            .args([
                "-frames:v",
                "1",
                "-vf",
                &scale,
                "-f",
                "image2pipe",
                "-c:v",
                "mjpeg",
                "-",
            ]))
    })
}

/// Opens a file in the program the system uses for it (e.g. a video player).
pub fn open_in_default_app(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    let mut command = std::process::Command::new("explorer");
    #[cfg(not(windows))]
    let mut command = std::process::Command::new("xdg-open");
    command.arg(path).spawn().map(|_| ())
}

/// What "show the file in its folder" is called here.
#[cfg(windows)]
pub const SHOW_IN_FOLDER: &str = "Show in Explorer";
#[cfg(not(windows))]
pub const SHOW_IN_FOLDER: &str = "Show in folder";

/// Opens the file's folder in the file manager, with the file selected
/// where the system allows it.
pub fn show_in_folder(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        std::process::Command::new("explorer")
            .arg("/select,")
            .arg(path)
            .spawn()
            .map(|_| ())
    }
    #[cfg(not(windows))]
    {
        let folder = path.parent().unwrap_or(path);
        std::process::Command::new("xdg-open")
            .arg(folder)
            .spawn()
            .map(|_| ())
    }
}

/// Opens a web page in the default browser.
pub fn open_url(url: &str) -> std::io::Result<()> {
    #[cfg(windows)]
    let mut command = std::process::Command::new("explorer");
    #[cfg(not(windows))]
    let mut command = std::process::Command::new("xdg-open");
    command.arg(url).spawn().map(|_| ())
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
