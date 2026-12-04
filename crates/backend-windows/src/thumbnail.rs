//! Preview frames for videos, taken from the same thumbnail system (and
//! cache) Explorer uses.

use std::path::Path;

use headercrab_core::{Error, Result};
use windows::core::HSTRING;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ,
};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK,
};

/// An RGBA image, row by row from the top.
pub struct Rgba {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Returns Explorer's thumbnail for `path`, at most about `size` pixels on
/// its longest side. COM must be initialized on this thread (create a
/// [`crate::WindowsBackend`] first).
pub fn thumbnail(path: &Path, size: u32) -> Result<Rgba> {
    let fail = |what: &str, e: windows::core::Error| {
        Error::Backend(format!("{}: {what}: {}", path.display(), e.message()))
    };
    let absolute = std::path::absolute(path)?;
    let hpath = HSTRING::from(absolute.as_os_str());
    let factory: IShellItemImageFactory = unsafe { SHCreateItemFromParsingName(&hpath, None) }
        .map_err(|e| fail("couldn't open the file", e))?;
    let side = size as i32;
    let bitmap = unsafe { factory.GetImage(SIZE { cx: side, cy: side }, SIIGBF_BIGGERSIZEOK) }
        .map_err(|e| fail("couldn't get a preview", e))?;

    let result = (|| {
        let mut info = BITMAP::default();
        let got = unsafe {
            GetObjectW(
                HGDIOBJ(bitmap.0),
                std::mem::size_of::<BITMAP>() as i32,
                Some(&mut info as *mut _ as *mut _),
            )
        };
        if got == 0 || info.bmWidth <= 0 || info.bmHeight <= 0 {
            return Err(Error::Backend(format!("{}: empty preview", path.display())));
        }
        let (width, height) = (info.bmWidth as u32, info.bmHeight as u32);

        let mut header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32), // negative = top-down rows
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0u8; (width * height * 4) as usize];
        let dc = unsafe { CreateCompatibleDC(None) };
        let lines = unsafe {
            GetDIBits(
                dc,
                bitmap,
                0,
                height,
                Some(pixels.as_mut_ptr() as *mut _),
                &mut header,
                DIB_RGB_COLORS,
            )
        };
        unsafe {
            let _ = DeleteDC(dc);
        }
        if lines == 0 {
            return Err(Error::Backend(format!(
                "{}: couldn't read the preview",
                path.display()
            )));
        }

        // BGRA -> RGBA. Video thumbnails usually have no alpha (all zero),
        // which would make them invisible, so treat that as opaque.
        let has_alpha = pixels.chunks_exact(4).any(|p| p[3] != 0);
        for p in pixels.chunks_exact_mut(4) {
            p.swap(0, 2);
            if !has_alpha {
                p[3] = 255;
            }
        }
        Ok(Rgba {
            width,
            height,
            pixels,
        })
    })();

    unsafe {
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
    }
    result
}
