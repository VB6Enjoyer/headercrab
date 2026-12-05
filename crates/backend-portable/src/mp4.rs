//! MP4 files: the metadata inside the `moov` box, where Windows keeps it.
//!
//! - Title, Comments and Authors are iTunes-style items in
//!   `moov/udta/meta/ilst` (`©nam`, `©cmt`, `©ART`).
//! - Rating, Subject and Tags are in Microsoft's `moov/udta/Xtra` box
//!   (`WM/SharedUserRating`, the Subject property key, `WM/Category`).
//!
//! Saving rebuilds `moov` and copies everything else unchanged. When `moov`
//! comes before the media data and changes size, the media data moves, so
//! the chunk offsets in `stco`/`co64` are shifted to match, as Windows does.

use std::io::{self, Read, Seek, SeekFrom, Write};
use std::ops::Range;

use headercrab_core::{rating, Error, Field, Metadata, Result};

use crate::text;

type Kind = [u8; 4];

const NAME: &Kind = b"\xa9nam";
const COMMENT: &Kind = b"\xa9cmt";
const ARTIST: &Kind = b"\xa9ART";

const RATING_KEY: &[u8] = b"WM/SharedUserRating";
const CATEGORY_KEY: &[u8] = b"WM/Category";
/// `System.Subject`, stored under its raw property key.
const SUBJECT_KEY: &[u8] = b"{F29F85E0-4FF9-1068-AB91-08002B27B3D9} 3";

/// Value types in the Xtra box (Windows VARTYPEs).
const XTRA_STRING: u16 = 8;
const XTRA_U64: u16 = 19;
const XTRA_PROPVARIANT: u16 = 65;
const VT_LPWSTR: u32 = 0x1F;

/// `moov` is read into memory; anything bigger is surely not an MP4.
const MAX_MOOV: u64 = 1 << 30;

fn damaged() -> Error {
    Error::Backend("the file isn't a valid MP4".into())
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn be64(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

/// A box inside a buffer.
struct Child {
    kind: Kind,
    whole: Range<usize>,
    payload: Range<usize>,
}

/// The boxes in a container's payload, and where they end. Bytes after
/// that (QuickTime's 4-byte terminator, or zero padding) are kept as-is.
fn children(data: &[u8]) -> Result<(Vec<Child>, usize)> {
    let mut out = Vec::new();
    let mut pos = 0;
    while data.len() - pos >= 8 {
        let size32 = be32(data, pos).ok_or_else(damaged)?;
        let kind: Kind = data[pos + 4..pos + 8].try_into().unwrap();
        let (header, size) = match size32 {
            // Zero-sized boxes only appear as padding at the end.
            0 => break,
            1 => (16, be64(data, pos + 8).ok_or_else(damaged)?),
            n => (8, u64::from(n)),
        };
        let end = usize::try_from(size)
            .ok()
            .and_then(|size| pos.checked_add(size))
            .filter(|&end| size >= header && end <= data.len())
            .ok_or_else(damaged)?;
        out.push(Child {
            kind,
            whole: pos..end,
            payload: pos + header as usize..end,
        });
        pos = end;
    }
    Ok((out, pos))
}

fn make_box(kind: &Kind, body: &[u8]) -> Result<Vec<u8>> {
    let size = u32::try_from(body.len() + 8).map_err(|_| damaged())?;
    let mut out = Vec::with_capacity(body.len() + 8);
    out.extend_from_slice(&size.to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    Ok(out)
}

/// A top-level box in the file.
#[derive(Clone, Copy)]
struct TopBox {
    kind: Kind,
    start: u64,
    header: u64,
    end: u64,
}

fn top_level<R: Read + Seek>(file: &mut R) -> Result<(Vec<TopBox>, u64)> {
    let len = file.seek(SeekFrom::End(0))?;
    let mut out = Vec::new();
    let mut pos = 0;
    while len - pos >= 8 {
        file.seek(SeekFrom::Start(pos))?;
        let mut head = [0u8; 16];
        let available = (len - pos).min(16) as usize;
        file.read_exact(&mut head[..available])?;
        let kind: Kind = head[4..8].try_into().unwrap();
        let (header, size) = match be32(&head, 0).unwrap() {
            0 => (8, len - pos),
            1 => (
                16,
                be64(&head, 8)
                    .filter(|_| available == 16)
                    .ok_or_else(damaged)?,
            ),
            n => (8, u64::from(n)),
        };
        if size < header || size > len - pos {
            return Err(damaged());
        }
        out.push(TopBox {
            kind,
            start: pos,
            header,
            end: pos + size,
        });
        pos += size;
    }
    Ok((out, len))
}

/// The file's `moov` box, read into memory, with its position.
fn read_moov<R: Read + Seek>(file: &mut R) -> Result<(Vec<u8>, TopBox, Vec<TopBox>, u64)> {
    let (boxes, len) = top_level(file)?;
    let index = boxes
        .iter()
        .position(|b| &b.kind == b"moov")
        .ok_or_else(damaged)?;
    let moov = &boxes[index];
    if moov.end - moov.start > MAX_MOOV {
        return Err(damaged());
    }
    let mut data = vec![0u8; (moov.end - moov.start) as usize];
    file.seek(SeekFrom::Start(moov.start))?;
    file.read_exact(&mut data)?;
    let moov = boxes[index];
    Ok((data, moov, boxes, len))
}

/// A container's payload after the version/flags of a full box. `meta` is
/// a full box in MP4 but a plain one in QuickTime files.
fn meta_children_start(payload: &[u8]) -> usize {
    if payload.get(4..8) == Some(b"hdlr") {
        0
    } else {
        4
    }
}

fn find<'a>(data: &'a [u8], kind: &Kind) -> Result<Option<&'a [u8]>> {
    let (kids, _) = children(data)?;
    Ok(kids
        .iter()
        .find(|c| &c.kind == kind)
        .map(|c| &data[c.payload.clone()]))
}

/// The value of an ilst item: the text in its `data` box.
fn item_text(item: &[u8]) -> Option<String> {
    let data = find(item, b"data").ok()??;
    let kind = be32(data, 0)? & 0x00FF_FFFF;
    let value = data.get(8..)?;
    let text = match kind {
        1 => text::from_bytes(value),
        2 => text::from_utf16be(value),
        _ => return None,
    };
    text::clean(&text)
}

/// One entry in the Xtra box: a name and its typed values.
struct XtraEntry {
    name: Vec<u8>,
    values: Vec<(u16, Vec<u8>)>,
}

fn parse_xtra(p: &[u8]) -> Option<Vec<XtraEntry>> {
    let mut out = Vec::new();
    let mut pos = 0;
    while p.len() - pos >= 4 {
        let size = be32(p, pos)? as usize;
        let e = p.get(pos..pos.checked_add(size)?)?;
        let name_len = be32(e, 4)? as usize;
        let name = e.get(8..8usize.checked_add(name_len)?)?.to_vec();
        let count = be32(e, 8 + name_len)?;
        let mut at = 12 + name_len;
        let mut values = Vec::new();
        for _ in 0..count {
            let vsize = be32(e, at)? as usize;
            if vsize < 6 {
                return None;
            }
            let kind = u16::from_be_bytes(e.get(at + 4..at + 6)?.try_into().ok()?);
            values.push((kind, e.get(at + 6..at.checked_add(vsize)?)?.to_vec()));
            at += vsize;
        }
        out.push(XtraEntry { name, values });
        pos += size;
    }
    Some(out)
}

fn build_xtra(entries: &[XtraEntry]) -> Vec<u8> {
    let mut out = Vec::new();
    for entry in entries {
        let values_len: usize = entry.values.iter().map(|(_, v)| v.len() + 6).sum();
        let size = 12 + entry.name.len() + values_len;
        out.extend_from_slice(&(size as u32).to_be_bytes());
        out.extend_from_slice(&(entry.name.len() as u32).to_be_bytes());
        out.extend_from_slice(&entry.name);
        out.extend_from_slice(&(entry.values.len() as u32).to_be_bytes());
        for (kind, value) in &entry.values {
            out.extend_from_slice(&((value.len() + 6) as u32).to_be_bytes());
            out.extend_from_slice(&kind.to_be_bytes());
            out.extend_from_slice(value);
        }
    }
    out
}

/// A little-endian integer of 1, 2, 4 or 8 bytes.
fn le_number(bytes: &[u8]) -> Option<u64> {
    match bytes.len() {
        1 | 2 | 4 | 8 => {
            let mut b = [0u8; 8];
            b[..bytes.len()].copy_from_slice(bytes);
            Some(u64::from_le_bytes(b))
        }
        _ => None,
    }
}

fn xtra_text(kind: u16, value: &[u8]) -> Option<String> {
    let text = match kind {
        XTRA_STRING => text::from_utf16le(value),
        XTRA_PROPVARIANT if value.get(0..4)? == VT_LPWSTR.to_le_bytes() => {
            text::from_utf16le(value.get(8..)?)
        }
        _ => return None,
    };
    text::clean(&text)
}

pub fn read<R: Read + Seek>(file: &mut R) -> Result<Metadata> {
    let (moov, top, _, _) = read_moov(file)?;
    let mut metadata = Metadata::default();
    let Some(udta) = find(&moov[top.header as usize..], b"udta")? else {
        return Ok(metadata);
    };

    if let Some(meta) = find(udta, b"meta")? {
        let meta = &meta[meta_children_start(meta).min(meta.len())..];
        if let Some(ilst) = find(meta, b"ilst")? {
            let (items, _) = children(ilst)?;
            let text = |kind: &Kind| {
                items
                    .iter()
                    .find(|i| &i.kind == kind)
                    .and_then(|i| item_text(&ilst[i.payload.clone()]))
            };
            metadata.title = text(NAME);
            metadata.comment = text(COMMENT);
            metadata.authors = text(ARTIST)
                .map(|a| text::split_list(&a, &['/', ';']))
                .unwrap_or_default();
        }
    }

    // A damaged Xtra box reads as empty, as it does in Explorer.
    if let Some(entries) = find(udta, b"Xtra")?.and_then(parse_xtra) {
        for entry in &entries {
            match entry.name.as_slice() {
                RATING_KEY => {
                    metadata.rating = entry
                        .values
                        .first()
                        .and_then(|(_, v)| le_number(v))
                        .map_or(0, |r| rating::windows_to_stars(r.min(100) as u32));
                }
                SUBJECT_KEY => {
                    metadata.subject = entry.values.first().and_then(|(k, v)| xtra_text(*k, v));
                }
                CATEGORY_KEY => {
                    metadata.tags =
                        text::unique(entry.values.iter().filter_map(|(k, v)| xtra_text(*k, v)));
                }
                _ => {}
            }
        }
    }
    Ok(metadata)
}

fn ilst_field(field: Field) -> Option<&'static Kind> {
    match field {
        Field::Title => Some(NAME),
        Field::Comment => Some(COMMENT),
        Field::Authors => Some(ARTIST),
        _ => None,
    }
}

fn xtra_field(field: Field) -> Option<&'static [u8]> {
    match field {
        Field::Rating => Some(RATING_KEY),
        Field::Subject => Some(SUBJECT_KEY),
        Field::Tags => Some(CATEGORY_KEY),
        _ => None,
    }
}

/// An ilst item holding UTF-8 text, as Windows writes it.
fn make_item(kind: &Kind, value: &str) -> Result<Vec<u8>> {
    let mut data = Vec::with_capacity(value.len() + 8);
    data.extend_from_slice(&1u32.to_be_bytes()); // UTF-8
    data.extend_from_slice(&0u32.to_be_bytes()); // locale
    data.extend_from_slice(value.as_bytes());
    make_box(kind, &make_box(b"data", &data)?)
}

/// The new ilst payload, and how many items it holds.
fn rebuild_ilst(old: Option<&[u8]>, m: &Metadata, fields: &[Field]) -> Result<(Vec<u8>, usize)> {
    let mut items: Vec<(Kind, Vec<u8>)> = Vec::new();
    let mut trailing: &[u8] = &[];
    if let Some(old) = old {
        let (kids, end) = children(old)?;
        items = kids
            .iter()
            .map(|c| (c.kind, old[c.whole.clone()].to_vec()))
            .collect();
        trailing = &old[end..];
    }
    // New items are added in the order Windows writes them.
    for field in [Field::Title, Field::Authors, Field::Comment] {
        if !fields.contains(&field) {
            continue;
        }
        let kind = ilst_field(field).unwrap();
        let value = match field {
            Field::Title => m.title.clone(),
            Field::Comment => m.comment.clone(),
            _ => (!m.authors.is_empty()).then(|| m.authors.join("/")),
        };
        let at = items.iter().position(|(k, _)| k == kind);
        items.retain(|(k, _)| k != kind);
        if let Some(value) = value {
            let item = make_item(kind, &value)?;
            items.insert(at.unwrap_or(items.len()), (*kind, item));
        }
    }
    let count = items.len();
    let mut out: Vec<u8> = items.into_iter().flat_map(|(_, b)| b).collect();
    out.extend_from_slice(trailing);
    Ok((out, count))
}

/// The handler box Windows puts in a new `meta`.
fn windows_hdlr() -> Result<Vec<u8>> {
    let mut body = vec![0u8; 8];
    body.extend_from_slice(b"mdir");
    body.extend_from_slice(&[0u8; 13]);
    make_box(b"hdlr", &body)
}

/// The new `meta` box, or `None` if there was none and nothing to add.
fn rebuild_meta(old: Option<&[u8]>, m: &Metadata, fields: &[Field]) -> Result<Option<Vec<u8>>> {
    let Some(old) = old else {
        let (ilst, count) = rebuild_ilst(None, m, fields)?;
        if count == 0 {
            return Ok(None);
        }
        let mut body = vec![0u8; 4];
        body.extend(windows_hdlr()?);
        body.extend(make_box(b"ilst", &ilst)?);
        return Ok(Some(make_box(b"meta", &body)?));
    };
    let start = meta_children_start(old).min(old.len());
    let (kids, end) = children(&old[start..])?;
    let inner = &old[start..];
    let mut body = old[..start].to_vec();
    let mut done = false;
    for kid in &kids {
        if &kid.kind == b"ilst" && !done {
            let (ilst, _) = rebuild_ilst(Some(&inner[kid.payload.clone()]), m, fields)?;
            body.extend(make_box(b"ilst", &ilst)?);
            done = true;
        } else {
            body.extend_from_slice(&inner[kid.whole.clone()]);
        }
    }
    if !done {
        let (ilst, _) = rebuild_ilst(None, m, fields)?;
        body.extend(make_box(b"ilst", &ilst)?);
    }
    body.extend_from_slice(&inner[end..]);
    Ok(Some(make_box(b"meta", &body)?))
}

/// The new `Xtra` box, or `None` if nothing is left in it.
fn rebuild_xtra(old: Option<&[u8]>, m: &Metadata, fields: &[Field]) -> Result<Option<Vec<u8>>> {
    let mut entries = match old {
        Some(old) => parse_xtra(old).ok_or_else(|| {
            Error::Backend("the file's Microsoft metadata (Xtra) is damaged".into())
        })?,
        None => Vec::new(),
    };
    // Windows writes them in this order.
    for field in [Field::Rating, Field::Subject, Field::Tags] {
        if !fields.contains(&field) {
            continue;
        }
        let name = xtra_field(field).unwrap();
        let values: Vec<(u16, Vec<u8>)> = match field {
            Field::Rating => rating::stars_to_windows(m.rating)?
                .map(|p| (XTRA_U64, u64::from(p).to_le_bytes().to_vec()))
                .into_iter()
                .collect(),
            Field::Subject => m
                .subject
                .iter()
                .map(|s| {
                    let text = text::to_utf16le_nul(s);
                    let mut v = VT_LPWSTR.to_le_bytes().to_vec();
                    v.extend_from_slice(&((text.len() / 2) as u32).to_le_bytes());
                    v.extend(text);
                    // Serialized PROPVARIANTs are padded to 4 bytes.
                    v.resize(v.len().next_multiple_of(4), 0);
                    (XTRA_PROPVARIANT, v)
                })
                .collect(),
            _ => m
                .tags
                .iter()
                .map(|t| (XTRA_STRING, text::to_utf16le_nul(t)))
                .collect(),
        };
        let at = entries.iter().position(|e| e.name == name);
        entries.retain(|e| e.name != name);
        if !values.is_empty() {
            let entry = XtraEntry {
                name: name.to_vec(),
                values,
            };
            entries.insert(at.unwrap_or(entries.len()), entry);
        }
    }
    if entries.is_empty() {
        return Ok(None);
    }
    Ok(Some(make_box(b"Xtra", &build_xtra(&entries))?))
}

/// The new `udta` box, or `None` if there was none and nothing to add.
fn rebuild_udta(old: Option<&[u8]>, m: &Metadata, fields: &[Field]) -> Result<Option<Vec<u8>>> {
    let touches_meta = fields.iter().any(|&f| ilst_field(f).is_some());
    let touches_xtra = fields.iter().any(|&f| xtra_field(f).is_some());
    let old = old.unwrap_or(&[]);
    let (kids, end) = children(old)?;
    let old_meta = kids.iter().find(|c| &c.kind == b"meta");
    let old_xtra = kids.iter().find(|c| &c.kind == b"Xtra");

    let new_meta = if touches_meta {
        rebuild_meta(old_meta.map(|c| &old[c.payload.clone()]), m, fields)?
    } else {
        old_meta.map(|c| old[c.whole.clone()].to_vec())
    };
    let new_xtra = if touches_xtra {
        rebuild_xtra(old_xtra.map(|c| &old[c.payload.clone()]), m, fields)?
    } else {
        old_xtra.map(|c| old[c.whole.clone()].to_vec())
    };

    let mut body = Vec::with_capacity(old.len() + 512);
    for kid in &kids {
        if old_meta.is_some_and(|c| c.whole == kid.whole) {
            body.extend(new_meta.as_deref().unwrap_or(&[]));
        } else if old_xtra.is_some_and(|c| c.whole == kid.whole) {
            body.extend(new_xtra.as_deref().unwrap_or(&[]));
        } else {
            body.extend_from_slice(&old[kid.whole.clone()]);
        }
    }
    // New boxes go at the end, meta before Xtra, as Windows writes them.
    if old_meta.is_none() {
        body.extend(new_meta.unwrap_or_default());
    }
    if old_xtra.is_none() {
        body.extend(new_xtra.unwrap_or_default());
    }
    if kids.is_empty() && body.is_empty() {
        return Ok(None);
    }
    body.extend_from_slice(&old[end..]);
    Ok(Some(make_box(b"udta", &body)?))
}

fn fragmented() -> Error {
    Error::Backend(
        "this MP4 is fragmented (common for streamed or screen-recorded video), \
         which isn't supported yet"
            .into(),
    )
}

/// Adds `delta` to every chunk offset at or after `from`, in the sample
/// tables under `data` (a container's payload).
fn shift_offsets(data: &mut [u8], from: u64, delta: i64) -> Result<()> {
    let (kids, _) = children(data)?;
    for kid in kids {
        let payload = &mut data[kid.payload.clone()];
        match &kid.kind {
            b"trak" | b"mdia" | b"minf" | b"stbl" => shift_offsets(payload, from, delta)?,
            b"stco" | b"co64" => {
                let wide = &kid.kind == b"co64";
                let count = be32(payload, 4).ok_or_else(damaged)? as usize;
                let size = if wide { 8 } else { 4 };
                if payload.len() < 8 + count * size {
                    return Err(damaged());
                }
                for i in 0..count {
                    let at = 8 + i * size;
                    let offset = if wide {
                        be64(payload, at).unwrap()
                    } else {
                        u64::from(be32(payload, at).unwrap())
                    };
                    if offset < from {
                        continue;
                    }
                    let shifted = offset.checked_add_signed(delta).ok_or_else(damaged)?;
                    if wide {
                        payload[at..at + 8].copy_from_slice(&shifted.to_be_bytes());
                    } else {
                        let shifted = u32::try_from(shifted).map_err(|_| {
                            Error::Backend(
                                "the video is too large to add this much metadata to".into(),
                            )
                        })?;
                        payload[at..at + 4].copy_from_slice(&shifted.to_be_bytes());
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// A save worked out in memory: the new `moov`, and where the old one was.
pub struct Plan {
    moov_start: u64,
    moov_end: u64,
    moov: Vec<u8>,
}

/// Works out the new `moov` with `fields` set to their values in `metadata`.
pub fn plan<R: Read + Seek>(file: &mut R, metadata: &Metadata, fields: &[Field]) -> Result<Plan> {
    let (old, top, boxes, _) = read_moov(file)?;
    if boxes.iter().any(|b| &b.kind == b"moof") {
        return Err(fragmented());
    }
    let header = top.header as usize;
    let payload = &old[header..];
    let (kids, end) = children(payload)?;
    if kids.iter().any(|c| &c.kind == b"mvex") {
        return Err(fragmented());
    }

    let old_udta = kids.iter().find(|c| &c.kind == b"udta");
    let new_udta = rebuild_udta(
        old_udta.map(|c| &payload[c.payload.clone()]),
        metadata,
        fields,
    )?;
    let mut body = Vec::with_capacity(old.len() + 1024);
    for kid in &kids {
        if old_udta.is_some_and(|c| c.whole == kid.whole) {
            body.extend(new_udta.as_deref().unwrap_or(&[]));
        } else {
            body.extend_from_slice(&payload[kid.whole.clone()]);
        }
    }
    if old_udta.is_none() {
        body.extend(new_udta.unwrap_or_default());
    }
    body.extend_from_slice(&payload[end..]);

    let delta = (body.len() + 8) as i64 - old.len() as i64;
    if delta != 0 && boxes.iter().any(|b| b.start >= top.end) {
        shift_offsets(&mut body, top.end, delta)?;
    }
    Ok(Plan {
        moov_start: top.start,
        moov_end: top.end,
        moov: make_box(b"moov", &body)?,
    })
}

impl Plan {
    /// Writes the whole new file: `file` with its `moov` replaced.
    pub fn write<R: Read + Seek, W: Write>(&self, file: &mut R, out: &mut W) -> Result<()> {
        file.seek(SeekFrom::Start(0))?;
        copy_exact(file, out, self.moov_start)?;
        out.write_all(&self.moov)?;
        file.seek(SeekFrom::Start(self.moov_end))?;
        io::copy(file, out)?;
        Ok(())
    }
}

fn copy_exact<R: Read, W: Write>(from: &mut R, to: &mut W, len: u64) -> Result<()> {
    let copied = io::copy(&mut from.take(len), to)?;
    if copied != len {
        return Err(damaged());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn bx(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
        make_box(kind, &parts.concat()).unwrap()
    }

    /// ftyp, then moov (one track whose chunk offset points into mdat),
    /// then mdat. With `moov_last`, mdat comes first.
    fn mp4(moov_last: bool) -> Vec<u8> {
        let ftyp = bx(b"ftyp", &[b"isom\0\0\x02\0isom"]);
        let mdat = bx(b"mdat", &[b"MEDIA-BYTES!"]);
        let moov_with = |offset: u32| {
            let stco = bx(b"stco", &[&[0, 0, 0, 0, 0, 0, 0, 1], &offset.to_be_bytes()]);
            let stbl = bx(b"stbl", &[&stco]);
            let trak = bx(b"trak", &[&bx(b"mdia", &[&bx(b"minf", &[&stbl])])]);
            bx(b"moov", &[&bx(b"mvhd", &[&[0u8; 100]]), &trak])
        };
        let moov_len = moov_with(0).len();
        if moov_last {
            let offset = (ftyp.len() + 8) as u32;
            [ftyp, mdat, moov_with(offset)].concat()
        } else {
            let offset = (ftyp.len() + moov_len + 8) as u32;
            [ftyp, moov_with(offset), mdat].concat()
        }
    }

    fn save(file: &[u8], m: &Metadata, fields: &[Field]) -> Result<Vec<u8>> {
        let mut src = Cursor::new(file.to_vec());
        let plan = plan(&mut src, m, fields)?;
        let mut out = Vec::new();
        plan.write(&mut src, &mut out)?;
        Ok(out)
    }

    /// The media bytes the file's chunk offset points at.
    fn media_at_offset(file: &[u8]) -> &[u8] {
        let at = file.windows(4).position(|w| w == b"stco").unwrap() + 12;
        let offset = be32(file, at).unwrap() as usize;
        &file[offset..offset + 12]
    }

    fn sample() -> Metadata {
        Metadata {
            title: Some("Title ñ 日本".into()),
            subject: Some("Subject X".into()),
            rating: 4,
            tags: vec!["Tag One".into(), "Tag Two".into()],
            comment: Some("Line 1\nコメント".into()),
            authors: vec!["Auth A".into(), "Auth B".into()],
        }
    }

    #[test]
    fn writes_and_reads_every_field() {
        for moov_last in [false, true] {
            let out = save(&mp4(moov_last), &sample(), &Field::ALL).unwrap();
            assert_eq!(read(&mut Cursor::new(&out)).unwrap(), sample());
            assert_eq!(media_at_offset(&out), b"MEDIA-BYTES!");
        }
    }

    #[test]
    fn matches_the_bytes_windows_writes() {
        // The udta box Windows wrote for the same values.
        const WINDOWS_UDTA: &str = "\
            00000182 75647461 000000ac 6d657461 00000000 00000021 68646c72 00000000 \
            00000000 6d646972 00000000 00000000 00000000 00 0000007f 696c7374 \
            00000027 a96e616d 0000001f 64617461 00000001 00000000 \
            5469746c 6520c3b1 20e697a5 e69cac \
            00000025 a9415254 0000001d 64617461 00000001 00000000 \
            41757468 20412f41 75746820 42 \
            0000002b a9636d74 00000023 64617461 00000001 00000000 \
            4c696e65 20310ae3 82b3e383 a1e383b3 e38388 \
            000000ce 58747261 \
            0000002d 00000013 574d2f53 68617265 64557365 72526174 696e67 00000001 \
            0000000e 0013 4b000000 00000000 \
            00000056 00000028 7b463239 46383545 302d3446 46392d31 3036382d \
            41423931 2d303830 30324232 37423344 397d2033 00000001 \
            00000022 0041 1f000000 0a000000 53007500 62006a00 65006300 74002000 \
            58000000 \
            00000043 0000000b 574d2f43 61746567 6f727900 000002 \
            00000016 0008 54006100 67002000 4f006e00 65000000 \
            00000016 0008 54006100 67002000 54007700 6f000000";
        let hex: String = WINDOWS_UDTA.split_whitespace().collect();
        let expected: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();

        let out = save(&mp4(false), &sample(), &Field::ALL).unwrap();
        let start = out.windows(4).position(|w| w == b"udta").unwrap() - 4;
        assert_eq!(&out[start..start + expected.len()], expected);
    }

    #[test]
    fn pads_the_subject_like_windows() {
        let m = Metadata {
            subject: Some("Lucky Star".into()),
            ..Default::default()
        };
        let out = save(&mp4(false), &m, &[Field::Subject]).unwrap();
        // Windows wrote this value: size 0x26, type 0x41, VT_LPWSTR, 11
        // characters, the text, then two bytes of padding.
        let mut expected = vec![0, 0, 0, 0x26, 0, 0x41, 0x1f, 0, 0, 0, 0x0b, 0, 0, 0];
        expected.extend("Lucky Star\0".encode_utf16().flat_map(u16::to_le_bytes));
        expected.extend([0, 0]);
        assert!(out.windows(expected.len()).any(|w| w == expected));
    }

    #[test]
    fn edits_only_the_fields_given_and_clears_empty_ones() {
        let first = save(&mp4(false), &sample(), &Field::ALL).unwrap();
        let edit = Metadata {
            title: None,
            tags: vec!["Only".into()],
            ..sample()
        };
        let second = save(&first, &edit, &[Field::Title, Field::Tags]).unwrap();
        let read_back = read(&mut Cursor::new(&second)).unwrap();
        assert_eq!(read_back.title, None);
        assert_eq!(read_back.tags, ["Only"]);
        assert_eq!(read_back.authors, sample().authors);
        assert_eq!(read_back.subject, sample().subject);
        assert_eq!(media_at_offset(&second), b"MEDIA-BYTES!");

        // Clearing everything removes the boxes it added.
        let cleared = save(&second, &Metadata::default(), &Field::ALL).unwrap();
        assert_eq!(
            read(&mut Cursor::new(&cleared)).unwrap(),
            Metadata::default()
        );
        assert!(!cleared.windows(4).any(|w| w == b"Xtra"));
    }

    #[test]
    fn clearing_a_file_without_metadata_changes_nothing() {
        let file = mp4(false);
        assert_eq!(
            save(&file, &Metadata::default(), &Field::ALL).unwrap(),
            file
        );
    }

    #[test]
    fn refuses_fragmented_files() {
        let mut file = mp4(false);
        file.extend(bx(b"moof", &[&[0u8; 8]]));
        assert!(save(&file, &sample(), &Field::ALL).is_err());
        // Reading still works.
        assert!(read(&mut Cursor::new(&file)).is_ok());
    }

    #[test]
    fn rejects_files_that_arent_mp4s() {
        assert!(read(&mut Cursor::new(b"not an mp4 at all".to_vec())).is_err());
        let mut truncated = mp4(false);
        truncated.truncate(40);
        assert!(read(&mut Cursor::new(truncated)).is_err());
    }
}
