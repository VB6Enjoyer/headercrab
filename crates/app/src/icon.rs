//! The crab icon, from the same `.ico` file the installer and the Explorer
//! menu use.

/// The icon file, with sizes from 16 to 256 pixels.
pub const ICO: &[u8] = include_bytes!("../../../packaging/windows/headercrab.ico");

/// The icon at `size` pixels as RGBA, read from the `.ico`'s plain bitmap
/// images (every size but 256, which is stored as PNG).
pub fn rgba(size: u32) -> Option<Vec<u8>> {
    let u16_at = |data: &[u8], at: usize| -> Option<u16> {
        Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?))
    };
    let u32_at = |data: &[u8], at: usize| -> Option<u32> {
        Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
    };
    let count = u16_at(ICO, 4)? as usize;
    for i in 0..count {
        let entry = 6 + 16 * i;
        let width = match *ICO.get(entry)? {
            0 => 256,
            w => u32::from(w),
        };
        if width != size {
            continue;
        }
        let length = u32_at(ICO, entry + 8)? as usize;
        let offset = u32_at(ICO, entry + 12)? as usize;
        let image = ICO.get(offset..offset + length)?;
        let header = u32_at(image, 0)? as usize;
        // A bitmap with a 32-bit color depth (not PNG).
        if header < 40 || u16_at(image, 14)? != 32 {
            return None;
        }
        let side = size as usize;
        let pixels = image.get(header..header + side * side * 4)?;
        let mut out = Vec::with_capacity(side * side * 4);
        // Rows are stored bottom to top, as blue, green, red, alpha.
        for row in pixels.chunks_exact(side * 4).rev() {
            for px in row.chunks_exact(4) {
                out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
            }
        }
        return Some(out);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_icon_bitmaps() {
        let pixels = rgba(64).expect("a 64-pixel image");
        assert_eq!(pixels.len(), 64 * 64 * 4);
        // The rounded corner is see-through; the middle isn't.
        assert_eq!(pixels[3], 0);
        let middle = (32 * 64 + 32) * 4;
        assert_eq!(pixels[middle + 3], 255);
        assert!(rgba(16).is_some());
        assert!(rgba(256).is_none());
        assert!(rgba(17).is_none());
    }
}
