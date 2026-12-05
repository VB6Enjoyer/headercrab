//! JPG files: the Exif and XMP segments near the start of the file.
//!
//! Windows writes every field to EXIF (the `XP*` tags, plus the standard
//! Title, Artist and Rating tags) and Title, Tags, Authors and Rating to XMP
//! as well. We do the same, so Explorer and other programs both see them.
//! The image data after the metadata segments is copied unchanged.

use std::ops::Range;

use headercrab_core::{rating, Error, Field, Metadata, Result};

use crate::exif::{self, Tiff};
use crate::text;
use crate::xmp;

const EXIF_HEADER: &[u8] = b"Exif\0\0";
const XMP_HEADER: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
/// The most a segment's payload can hold (its length field counts itself).
const MAX_PAYLOAD: usize = 0xFFFF - 2;

const APP0: u8 = 0xE0;
const APP1: u8 = 0xE1;

struct Segment {
    marker: u8,
    /// The whole segment, from its 0xFF marker to the end of its payload.
    bytes: Range<usize>,
    payload: Range<usize>,
}

fn not_a_jpeg() -> Error {
    Error::Backend("the file isn't a valid JPG".into())
}

/// The segments before the image data, and where the image data starts.
fn segments(data: &[u8]) -> Result<(Vec<Segment>, usize)> {
    if data.get(0..2) != Some(&[0xFF, 0xD8]) {
        return Err(not_a_jpeg());
    }
    let mut out = Vec::new();
    let mut pos = 2;
    loop {
        if data.get(pos) != Some(&0xFF) {
            return Err(not_a_jpeg());
        }
        let start = pos;
        // Any number of 0xFF fill bytes may come before the marker.
        while data.get(pos + 1) == Some(&0xFF) {
            pos += 1;
        }
        let marker = *data.get(pos + 1).ok_or_else(not_a_jpeg)?;
        match marker {
            // Start of scan or end of image: the rest is image data.
            0xDA | 0xD9 => return Ok((out, start)),
            // Markers without a payload.
            0x01 | 0xD0..=0xD7 => pos += 2,
            _ => {
                let len = data
                    .get(pos + 2..pos + 4)
                    .map(|b| usize::from(u16::from_be_bytes([b[0], b[1]])))
                    .filter(|&len| len >= 2)
                    .ok_or_else(not_a_jpeg)?;
                let end = pos + 2 + len;
                if end > data.len() {
                    return Err(not_a_jpeg());
                }
                out.push(Segment {
                    marker,
                    bytes: start..end,
                    payload: pos + 4..end,
                });
                pos = end;
            }
        }
    }
}

/// The metadata segments of a file.
struct Parts<'a> {
    segments: Vec<Segment>,
    image_start: usize,
    /// Index into `segments` and the TIFF block after the "Exif" header.
    exif: Option<(usize, &'a [u8])>,
    /// Index into `segments` and the packet after the XMP header.
    xmp: Option<(usize, &'a [u8])>,
}

fn parts(data: &[u8]) -> Result<Parts<'_>> {
    let (segments, image_start) = segments(data)?;
    let find = |header: &[u8]| {
        segments.iter().enumerate().find_map(|(i, s)| {
            let payload = &data[s.payload.clone()];
            (s.marker == APP1 && payload.starts_with(header)).then(|| (i, &payload[header.len()..]))
        })
    };
    let exif = find(EXIF_HEADER);
    let xmp = find(XMP_HEADER);
    Ok(Parts {
        segments,
        image_start,
        exif,
        xmp,
    })
}

/// The packet as text; XMP is UTF-8, sometimes followed by NULs.
fn xmp_text(packet: &[u8]) -> Option<&str> {
    let end = packet.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
    std::str::from_utf8(&packet[..end]).ok()
}

fn xp_text(tiff: &Tiff, tag: u16) -> Option<String> {
    let (_, bytes) = tiff.get(tag)?;
    text::clean(&text::from_utf16le(&bytes))
}

fn ascii_text(tiff: &Tiff, tag: u16) -> Option<String> {
    let (_, bytes) = tiff.get(tag)?;
    text::clean(&text::from_bytes(&bytes))
}

pub fn read(data: &[u8]) -> Result<Metadata> {
    let parts = parts(data)?;
    // Damaged metadata reads as missing, as it does in Explorer; writing
    // to such a file is refused instead.
    let tiff = parts.exif.and_then(|(_, block)| Tiff::parse(block).ok());
    let xmp = parts
        .xmp
        .and_then(|(_, packet)| xmp::read(xmp_text(packet)?).ok())
        .unwrap_or_default();
    let tiff = tiff.as_ref();

    let title = xmp
        .title
        .and_then(|t| text::clean(&t))
        .or_else(|| tiff.and_then(|t| xp_text(t, exif::XP_TITLE)))
        .or_else(|| tiff.and_then(|t| ascii_text(t, exif::IMAGE_DESCRIPTION)));

    let stars = xmp
        .rating
        .filter(|r| (0..=5).contains(r))
        .map(|r| r as u8)
        .or_else(|| xmp.rating_percent.map(rating::windows_to_stars))
        .or_else(|| {
            tiff.and_then(|t| t.get_number(exif::RATING))
                .map(|r| r.min(5) as u8)
        })
        .or_else(|| {
            tiff.and_then(|t| t.get_number(exif::RATING_PERCENT))
                .map(rating::windows_to_stars)
        })
        .unwrap_or(0);

    let tags = xmp.tags.filter(|t| !t.is_empty()).unwrap_or_else(|| {
        tiff.and_then(|t| xp_text(t, exif::XP_KEYWORDS))
            .map(|k| text::split_list(&k, &[';']))
            .unwrap_or_default()
    });

    let authors = xmp
        .authors
        .filter(|a| !a.is_empty())
        .or_else(|| {
            tiff.and_then(|t| xp_text(t, exif::XP_AUTHOR).or_else(|| ascii_text(t, exif::ARTIST)))
                .map(|a| text::split_list(&a, &[';']))
        })
        .unwrap_or_default();

    Ok(Metadata {
        title,
        subject: tiff.and_then(|t| xp_text(t, exif::XP_SUBJECT)),
        rating: stars,
        tags,
        comment: tiff.and_then(|t| xp_text(t, exif::XP_COMMENT)),
        authors,
    })
}

/// Does `metadata` have a value for `field`?
fn has_value(metadata: &Metadata, field: Field) -> bool {
    match field {
        Field::Title => metadata.title.is_some(),
        Field::Subject => metadata.subject.is_some(),
        Field::Rating => metadata.rating > 0,
        Field::Tags => !metadata.tags.is_empty(),
        Field::Comment => metadata.comment.is_some(),
        Field::Authors => !metadata.authors.is_empty(),
    }
}

/// Sets `fields` in the EXIF block the way Windows does.
fn set_exif(tiff: &mut Tiff, m: &Metadata, fields: &[Field]) -> Result<()> {
    let xp = |tiff: &mut Tiff, tag: u16, value: Option<&str>| match value {
        Some(v) => tiff.set(tag, exif::BYTE, text::to_utf16le_nul(v)),
        None => tiff.remove(tag),
    };
    let ascii = |tiff: &mut Tiff, tag: u16, value: Option<&str>| match value {
        Some(v) => {
            let mut bytes = v.as_bytes().to_vec();
            bytes.push(0);
            tiff.set(tag, exif::ASCII, bytes);
        }
        None => tiff.remove(tag),
    };
    let joined = |items: &[String]| (!items.is_empty()).then(|| items.join(";"));

    for &field in fields {
        match field {
            Field::Title => {
                ascii(tiff, exif::IMAGE_DESCRIPTION, m.title.as_deref());
                xp(tiff, exif::XP_TITLE, m.title.as_deref());
            }
            Field::Subject => xp(tiff, exif::XP_SUBJECT, m.subject.as_deref()),
            Field::Comment => xp(tiff, exif::XP_COMMENT, m.comment.as_deref()),
            Field::Tags => xp(tiff, exif::XP_KEYWORDS, joined(&m.tags).as_deref()),
            Field::Authors => {
                let authors = joined(&m.authors);
                ascii(tiff, exif::ARTIST, authors.as_deref());
                xp(tiff, exif::XP_AUTHOR, authors.as_deref());
            }
            Field::Rating => match rating::stars_to_windows(m.rating)? {
                Some(percent) => {
                    tiff.set_u16(exif::RATING, u16::from(m.rating));
                    tiff.set_u16(exif::RATING_PERCENT, percent as u16);
                }
                None => {
                    tiff.remove(exif::RATING);
                    tiff.remove(exif::RATING_PERCENT);
                }
            },
        }
    }
    Ok(())
}

/// An APP1 segment holding `header` and `body`.
fn app1(header: &[u8], body: &[u8], what: &str) -> Result<Vec<u8>> {
    let len = header.len() + body.len();
    if len > MAX_PAYLOAD {
        return Err(Error::Backend(format!(
            "the file's {what} metadata would be too large to fit in a JPG"
        )));
    }
    let mut out = Vec::with_capacity(len + 4);
    out.extend_from_slice(&[0xFF, APP1]);
    out.extend_from_slice(&((len + 2) as u16).to_be_bytes());
    out.extend_from_slice(header);
    out.extend_from_slice(body);
    Ok(out)
}

/// Returns the file with `fields` set to their values in `metadata`.
pub fn write(data: &[u8], metadata: &Metadata, fields: &[Field]) -> Result<Vec<u8>> {
    let parts = parts(data)?;
    let any_value =
        |pred: &dyn Fn(Field) -> bool| fields.iter().any(|&f| pred(f) && has_value(metadata, f));

    // Every field lives in EXIF. Make a new block only if there is
    // something to put in it.
    let new_exif = match parts.exif {
        Some((_, block)) => {
            let mut tiff = Tiff::parse(block)?;
            set_exif(&mut tiff, metadata, fields)?;
            Some(app1(EXIF_HEADER, &tiff.to_bytes(), "EXIF")?)
        }
        None if any_value(&|_| true) => {
            let mut tiff = Tiff::new();
            set_exif(&mut tiff, metadata, fields)?;
            Some(app1(EXIF_HEADER, &tiff.to_bytes(), "EXIF")?)
        }
        None => None,
    };

    let xmp_fields: Vec<Field> = fields.iter().copied().filter(|&f| xmp::stores(f)).collect();
    let new_xmp = match parts.xmp {
        Some((_, packet)) if !xmp_fields.is_empty() => {
            let text = xmp_text(packet)
                .ok_or_else(|| Error::Backend("the file's XMP metadata isn't valid text".into()))?;
            let packet = xmp::write(Some(text), metadata, &xmp_fields)?;
            Some(app1(XMP_HEADER, packet.as_bytes(), "XMP")?)
        }
        None if any_value(&xmp::stores) => {
            let packet = xmp::write(None, metadata, &xmp_fields)?;
            Some(app1(XMP_HEADER, packet.as_bytes(), "XMP")?)
        }
        _ => None,
    };

    // New segments go where Windows puts them: Exif right after the JFIF
    // header (APP0), XMP right after Exif.
    let after_app0 = parts
        .segments
        .iter()
        .take_while(|s| s.marker == APP0)
        .count();
    let exif_at = parts.exif.map(|(i, _)| i);
    let xmp_after = exif_at.map_or(after_app0, |i| i + 1);

    let mut out = Vec::with_capacity(data.len() + 4096);
    out.extend_from_slice(&data[0..2]);
    let insert_new = |out: &mut Vec<u8>, index: usize| {
        if index == after_app0 && exif_at.is_none() {
            if let Some(exif) = &new_exif {
                out.extend_from_slice(exif);
            }
        }
        if index == xmp_after && parts.xmp.is_none() {
            if let Some(xmp) = &new_xmp {
                out.extend_from_slice(xmp);
            }
        }
    };
    for (i, segment) in parts.segments.iter().enumerate() {
        insert_new(&mut out, i);
        let replacement = if Some(i) == exif_at {
            new_exif.as_deref()
        } else if Some(i) == parts.xmp.map(|(i, _)| i) {
            new_xmp.as_deref()
        } else {
            None
        };
        out.extend_from_slice(replacement.unwrap_or(&data[segment.bytes.clone()]));
    }
    insert_new(&mut out, parts.segments.len());
    out.extend_from_slice(&data[parts.image_start..]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny JPG: SOI, JFIF header, a fake quantization table, then the
    /// "image data" (a start-of-scan segment and EOI).
    fn jpeg() -> Vec<u8> {
        let mut data = vec![0xFF, 0xD8];
        data.extend_from_slice(&[0xFF, 0xE0, 0, 16]);
        data.extend_from_slice(b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
        data.extend_from_slice(&[0xFF, 0xDB, 0, 4, 0, 1]);
        data.extend_from_slice(&[0xFF, 0xDA, 0, 2, 0x12, 0x34, 0xFF, 0xD9]);
        data
    }

    fn sample() -> Metadata {
        Metadata {
            title: Some("Izumi Konata".into()),
            subject: Some("Lucky Star".into()),
            rating: 4,
            tags: vec!["Blue hair".into(), "Smug".into()],
            comment: Some("¡Espera! 閉店".into()),
            authors: vec!["drawing193".into(), "名無し".into()],
        }
    }

    #[test]
    fn writes_and_reads_every_field() {
        let out = write(&jpeg(), &sample(), &Field::ALL).unwrap();
        assert_eq!(read(&out).unwrap(), sample());
        // Image data untouched, at the end.
        assert!(out.ends_with(&[0xFF, 0xDA, 0, 2, 0x12, 0x34, 0xFF, 0xD9]));
        // Exif and XMP after the JFIF header, in that order.
        let (segs, _) = segments(&out).unwrap();
        let markers: Vec<u8> = segs.iter().map(|s| s.marker).collect();
        assert_eq!(markers, [APP0, APP1, APP1, 0xDB]);
        assert!(out[segs[1].payload.clone()].starts_with(EXIF_HEADER));
        assert!(out[segs[2].payload.clone()].starts_with(XMP_HEADER));
    }

    #[test]
    fn edits_only_the_fields_given_and_clears_empty_ones() {
        let first = write(&jpeg(), &sample(), &Field::ALL).unwrap();
        let edit = Metadata {
            title: Some("New".into()),
            tags: Vec::new(),
            ..sample()
        };
        let second = write(&first, &edit, &[Field::Title, Field::Tags]).unwrap();
        let read_back = read(&second).unwrap();
        assert_eq!(read_back.title.as_deref(), Some("New"));
        assert!(read_back.tags.is_empty());
        assert_eq!(read_back.authors, sample().authors);
        assert_eq!(read_back.rating, 4);
        // Saving again doesn't keep growing the file.
        let third = write(&second, &edit, &[Field::Title, Field::Tags]).unwrap();
        assert_eq!(third.len(), second.len());
    }

    #[test]
    fn clearing_a_file_without_metadata_adds_nothing() {
        let out = write(&jpeg(), &Metadata::default(), &Field::ALL).unwrap();
        assert_eq!(out, jpeg());
    }

    #[test]
    fn exif_only_fields_dont_create_xmp() {
        let m = Metadata {
            subject: Some("S".into()),
            ..Default::default()
        };
        let out = write(&jpeg(), &m, &[Field::Subject]).unwrap();
        assert_eq!(segments(&out).unwrap().0.len(), 3);
        assert_eq!(read(&out).unwrap().subject.as_deref(), Some("S"));
    }

    #[test]
    fn rejects_files_that_arent_jpgs() {
        assert!(read(b"\x89PNG\r\n").is_err());
        assert!(read(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 200]).is_err());
    }
}
