//! The EXIF block of a JPG: a small TIFF structure. We read and change only
//! tags in its first directory (IFD0), where Windows keeps Title, Subject,
//! Rating, Keywords, Comments and Authors.
//!
//! Editing never moves existing data. The new IFD0 is written at the end of
//! the block and the header is pointed at it, so camera maker notes and
//! other structures that rely on absolute offsets stay valid. If the old
//! IFD0 was already at the end (because we wrote it last time) and nothing
//! else follows it, that space is reused, so repeated saves don't grow.

use std::collections::BTreeMap;

use headercrab_core::{Error, Result};

pub const IMAGE_DESCRIPTION: u16 = 0x010E;
pub const ARTIST: u16 = 0x013B;
pub const RATING: u16 = 0x4746;
pub const RATING_PERCENT: u16 = 0x4749;
pub const XP_TITLE: u16 = 0x9C9B;
pub const XP_COMMENT: u16 = 0x9C9C;
pub const XP_AUTHOR: u16 = 0x9C9D;
pub const XP_KEYWORDS: u16 = 0x9C9E;
pub const XP_SUBJECT: u16 = 0x9C9F;

const EXIF_IFD: u16 = 0x8769;
const GPS_IFD: u16 = 0x8825;
const INTEROP_IFD: u16 = 0xA005;
const SUB_IFDS: u16 = 0x014A;
const THUMBNAIL_OFFSET: u16 = 0x0201;
const THUMBNAIL_LENGTH: u16 = 0x0202;

pub const BYTE: u16 = 1;
pub const ASCII: u16 = 2;
pub const SHORT: u16 = 3;

/// Bytes per value of each TIFF type.
fn type_size(kind: u16) -> Option<usize> {
    match kind {
        1 | 2 | 6 | 7 => Some(1),
        3 | 8 => Some(2),
        4 | 9 | 11 | 13 => Some(4),
        5 | 10 | 12 => Some(8),
        _ => None,
    }
}

fn damaged() -> Error {
    Error::Backend("the file's EXIF block is damaged, so it can't be edited safely".into())
}

#[derive(Clone, Copy)]
struct Entry {
    tag: u16,
    kind: u16,
    count: u32,
    /// The value itself if it fits in 4 bytes, otherwise its offset.
    field: [u8; 4],
}

pub struct Tiff {
    data: Vec<u8>,
    little_endian: bool,
    ifd0_offset: usize,
    ifd0: Vec<Entry>,
    next_ifd: u32,
    /// Tags to set (type and raw value bytes) or remove (`None`).
    changes: BTreeMap<u16, Option<(u16, Vec<u8>)>>,
}

impl Tiff {
    /// A new, empty block (big-endian, as Windows writes).
    pub fn new() -> Tiff {
        Tiff {
            data: b"MM\0\x2a\0\0\0\x08".to_vec(),
            little_endian: false,
            ifd0_offset: 8,
            ifd0: Vec::new(),
            next_ifd: 0,
            changes: BTreeMap::new(),
        }
    }

    pub fn parse(data: &[u8]) -> Result<Tiff> {
        let little_endian = match data.get(0..2) {
            Some(b"II") => true,
            Some(b"MM") => false,
            _ => return Err(damaged()),
        };
        let mut tiff = Tiff {
            data: data.to_vec(),
            little_endian,
            ifd0_offset: 0,
            ifd0: Vec::new(),
            next_ifd: 0,
            changes: BTreeMap::new(),
        };
        if tiff.u16_at(2) != Some(42) {
            return Err(damaged());
        }
        let offset = tiff.u32_at(4).ok_or_else(damaged)? as usize;
        let (entries, next) = tiff.read_ifd(offset).ok_or_else(damaged)?;
        tiff.ifd0_offset = offset;
        tiff.ifd0 = entries;
        tiff.next_ifd = next;
        Ok(tiff)
    }

    fn u16_at(&self, at: usize) -> Option<u16> {
        let b: [u8; 2] = self.data.get(at..at + 2)?.try_into().ok()?;
        Some(if self.little_endian {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    }

    fn u32_at(&self, at: usize) -> Option<u32> {
        let b: [u8; 4] = self.data.get(at..at + 4)?.try_into().ok()?;
        Some(self.u32_from(b))
    }

    fn u32_from(&self, b: [u8; 4]) -> u32 {
        if self.little_endian {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        }
    }

    fn u16_bytes(&self, v: u16) -> [u8; 2] {
        if self.little_endian {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        }
    }

    fn u32_bytes(&self, v: u32) -> [u8; 4] {
        if self.little_endian {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        }
    }

    fn read_ifd(&self, offset: usize) -> Option<(Vec<Entry>, u32)> {
        let count = self.u16_at(offset)? as usize;
        let end = offset + 2 + 12 * count + 4;
        if end > self.data.len() {
            return None;
        }
        let entries = (0..count)
            .map(|i| {
                let at = offset + 2 + 12 * i;
                Entry {
                    tag: self.u16_at(at).unwrap_or(0),
                    kind: self.u16_at(at + 2).unwrap_or(0),
                    count: self.u32_at(at + 4).unwrap_or(0),
                    field: self.data[at + 8..at + 12].try_into().unwrap_or([0; 4]),
                }
            })
            .collect();
        Some((entries, self.u32_at(offset + 2 + 12 * count)?))
    }

    /// Where an entry's value lives: (offset, length), or `None` if it's
    /// stored inside the entry (or its type is unknown).
    fn external(&self, e: &Entry) -> Option<(usize, usize)> {
        let len = type_size(e.kind)?.checked_mul(e.count as usize)?;
        (len > 4).then(|| (self.u32_from(e.field) as usize, len))
    }

    fn value(&self, e: &Entry) -> Option<Vec<u8>> {
        let len = type_size(e.kind)?.checked_mul(e.count as usize)?;
        if len <= 4 {
            Some(e.field[..len].to_vec())
        } else {
            let at = self.u32_from(e.field) as usize;
            self.data.get(at..at.checked_add(len)?).map(<[u8]>::to_vec)
        }
    }

    /// A tag's type and raw value bytes, including pending changes.
    pub fn get(&self, tag: u16) -> Option<(u16, Vec<u8>)> {
        if let Some(change) = self.changes.get(&tag) {
            return change.clone();
        }
        let entry = self.ifd0.iter().find(|e| e.tag == tag)?;
        Some((entry.kind, self.value(entry)?))
    }

    /// A SHORT or LONG tag as a number.
    pub fn get_number(&self, tag: u16) -> Option<u32> {
        let (kind, bytes) = self.get(tag)?;
        match kind {
            SHORT => Some(u32::from(self.read_u16(bytes.get(0..2)?))),
            4 => Some(self.u32_from(bytes.get(0..4)?.try_into().ok()?)),
            _ => None,
        }
    }

    fn read_u16(&self, b: &[u8]) -> u16 {
        let b = [b[0], b[1]];
        if self.little_endian {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        }
    }

    pub fn set(&mut self, tag: u16, kind: u16, bytes: Vec<u8>) {
        self.changes.insert(tag, Some((kind, bytes)));
    }

    pub fn set_u16(&mut self, tag: u16, value: u16) {
        let bytes = self.u16_bytes(value).to_vec();
        self.set(tag, SHORT, bytes);
    }

    pub fn remove(&mut self, tag: u16) {
        self.changes.insert(tag, None);
    }

    /// The block with the changes applied.
    pub fn to_bytes(&self) -> Vec<u8> {
        let cut = self.reusable_from();
        let mut out = self.data.clone();
        if let Some(cut) = cut {
            out.truncate(cut);
        }
        if out.len() % 2 == 1 {
            out.push(0);
        }

        enum Value {
            /// Copy the 4-byte field as it is (inline value or a still-valid offset).
            Field([u8; 4]),
            Bytes(Vec<u8>),
        }
        let mut entries: Vec<(u16, u16, u32, Value)> = Vec::new();
        for e in &self.ifd0 {
            if self.changes.contains_key(&e.tag) {
                continue;
            }
            let value = match (self.external(e), cut) {
                // Its value was in the space being reused: copy it along.
                (Some((at, len)), Some(cut)) if at + len > cut => {
                    Value::Bytes(self.data.get(at..at + len).unwrap_or_default().to_vec())
                }
                _ => Value::Field(e.field),
            };
            entries.push((e.tag, e.kind, e.count, value));
        }
        for (&tag, change) in &self.changes {
            if let Some((kind, bytes)) = change {
                let size = type_size(*kind).unwrap_or(1);
                entries.push((
                    tag,
                    *kind,
                    (bytes.len() / size) as u32,
                    Value::Bytes(bytes.clone()),
                ));
            }
        }
        entries.sort_by_key(|e| e.0);

        let ifd_start = out.len();
        let mut values = Vec::new();
        let mut values_at = ifd_start + 2 + 12 * entries.len() + 4;
        out.extend_from_slice(&self.u16_bytes(entries.len() as u16));
        for (tag, kind, count, value) in entries {
            out.extend_from_slice(&self.u16_bytes(tag));
            out.extend_from_slice(&self.u16_bytes(kind));
            out.extend_from_slice(&self.u32_bytes(count));
            match value {
                Value::Field(field) => out.extend_from_slice(&field),
                Value::Bytes(bytes) if bytes.len() <= 4 => {
                    let mut field = [0u8; 4];
                    field[..bytes.len()].copy_from_slice(&bytes);
                    out.extend_from_slice(&field);
                }
                Value::Bytes(bytes) => {
                    out.extend_from_slice(&self.u32_bytes(values_at as u32));
                    values_at += bytes.len() + bytes.len() % 2;
                    values.extend_from_slice(&bytes);
                    if bytes.len() % 2 == 1 {
                        values.push(0);
                    }
                }
            }
        }
        out.extend_from_slice(&self.u32_bytes(self.next_ifd));
        out.extend_from_slice(&values);
        let header = self.u32_bytes(ifd_start as u32);
        out[4..8].copy_from_slice(&header);
        out
    }

    /// The offset from which the block can be rewritten: the old IFD0, if
    /// nothing but IFD0's own values comes after it.
    fn reusable_from(&self) -> Option<usize> {
        let cut = self.ifd0_offset;
        if cut >= self.data.len() {
            return Some(self.data.len());
        }
        let mut pending: Vec<(usize, u8)> = Vec::new();
        for e in &self.ifd0 {
            type_size(e.kind)?;
            if e.tag == SUB_IFDS {
                return None;
            }
            if e.tag == EXIF_IFD || e.tag == GPS_IFD {
                pending.push((self.u32_from(e.field) as usize, 0));
            }
        }
        if self.next_ifd != 0 {
            pending.push((self.next_ifd as usize, 0));
        }
        while let Some((offset, depth)) = pending.pop() {
            if depth > 4 || offset >= cut {
                return None;
            }
            let (entries, next) = self.read_ifd(offset)?;
            if offset + 2 + 12 * entries.len() + 4 > cut {
                return None;
            }
            let mut thumbnail = (None, None);
            for e in &entries {
                type_size(e.kind)?;
                if let Some((at, len)) = self.external(e) {
                    if at + len > cut {
                        return None;
                    }
                }
                match e.tag {
                    INTEROP_IFD | EXIF_IFD | GPS_IFD => {
                        pending.push((self.u32_from(e.field) as usize, depth + 1));
                    }
                    THUMBNAIL_OFFSET => thumbnail.0 = Some(self.u32_from(e.field) as usize),
                    THUMBNAIL_LENGTH => thumbnail.1 = Some(self.u32_from(e.field) as usize),
                    _ => {}
                }
            }
            if let (Some(at), Some(len)) = thumbnail {
                if at + len > cut {
                    return None;
                }
            }
            if next != 0 {
                pending.push((next as usize, depth + 1));
            }
        }
        Some(cut)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_block_round_trips_tags() {
        let mut tiff = Tiff::new();
        tiff.set(XP_TITLE, BYTE, crate::text::to_utf16le_nul("Konata"));
        tiff.set_u16(RATING, 4);
        let parsed = Tiff::parse(&tiff.to_bytes()).unwrap();
        assert_eq!(
            crate::text::from_utf16le(&parsed.get(XP_TITLE).unwrap().1),
            "Konata"
        );
        assert_eq!(parsed.get_number(RATING), Some(4));
    }

    #[test]
    fn untouched_tags_and_sub_directories_are_kept() {
        // A little-endian block whose IFD0 has an Exif sub-directory
        // (written first, before IFD0) with one long value.
        let mut data = b"II\x2a\0".to_vec();
        data.extend_from_slice(&0u32.to_le_bytes()); // IFD0 offset, set below
        let exif_at = data.len();
        data.extend_from_slice(&1u16.to_le_bytes());
        data.extend_from_slice(&0x9003u16.to_le_bytes()); // DateTimeOriginal
        data.extend_from_slice(&ASCII.to_le_bytes());
        data.extend_from_slice(&20u32.to_le_bytes());
        data.extend_from_slice(&((exif_at + 18) as u32).to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(b"2024:01:02 03:04:05\0");
        let ifd0_at = data.len();
        data[4..8].copy_from_slice(&(ifd0_at as u32).to_le_bytes());
        data.extend_from_slice(&1u16.to_le_bytes());
        data.extend_from_slice(&EXIF_IFD.to_le_bytes());
        data.extend_from_slice(&4u16.to_le_bytes());
        data.extend_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(&(exif_at as u32).to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());

        let mut tiff = Tiff::parse(&data).unwrap();
        tiff.set(ARTIST, ASCII, b"drawing193\0".to_vec());
        let once = tiff.to_bytes();
        // The Exif directory is untouched, and the old IFD0 space was reused.
        assert_eq!(&once[..ifd0_at], &data[..ifd0_at]);

        let parsed = Tiff::parse(&once).unwrap();
        assert!(parsed.little_endian);
        assert_eq!(parsed.get(ARTIST).unwrap().1, b"drawing193\0");
        assert_eq!(
            parsed.get(EXIF_IFD).unwrap().1,
            (exif_at as u32).to_le_bytes()
        );

        // Saving again doesn't grow the block.
        let mut again = Tiff::parse(&once).unwrap();
        again.set(ARTIST, ASCII, b"drawing193\0".to_vec());
        assert_eq!(again.to_bytes().len(), once.len());
    }

    #[test]
    fn removing_a_tag_drops_it() {
        let mut tiff = Tiff::new();
        tiff.set_u16(RATING, 3);
        let mut parsed = Tiff::parse(&tiff.to_bytes()).unwrap();
        parsed.remove(RATING);
        assert_eq!(Tiff::parse(&parsed.to_bytes()).unwrap().get(RATING), None);
    }

    #[test]
    fn garbage_is_rejected() {
        assert!(Tiff::parse(b"XX\0\0\0\0\0\0").is_err());
        assert!(Tiff::parse(b"MM\0\x2a\0\0\x10\0").is_err());
    }
}
