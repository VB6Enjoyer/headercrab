//! Cross-checks against Windows itself: files written by this backend must
//! read the same through the Windows property handlers (what Explorer
//! shows), and files Windows wrote must read the same here. Each test works
//! in its own temporary folder, deleted afterwards.

#![cfg(windows)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

use headercrab_backend_portable::PortableBackend;
use headercrab_backend_windows::WindowsBackend;
use headercrab_core::{Error, Field, Metadata, MetadataBackend, WriteOptions};

const JPG_FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../backend-windows/tests/fixtures/sample.jpg"
);

/// A temporary folder, removed on drop.
struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new() -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "headercrab-portable-test-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        Scratch { dir }
    }

    fn jpg(&self) -> PathBuf {
        let path = self.dir.join("konata_01.jpg");
        fs::copy(JPG_FIXTURE, &path).unwrap();
        path
    }

    fn mp4(&self) -> PathBuf {
        let path = self.dir.join("clip.mp4");
        fs::write(&path, tiny_mp4()).unwrap();
        path
    }

    fn files(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        for entry in fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            if let Ok(meta) = entry.metadata() {
                let mut permissions = meta.permissions();
                #[allow(clippy::permissions_set_readonly_false)]
                permissions.set_readonly(false);
                let _ = fs::set_permissions(entry.path(), permissions);
            }
        }
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn mp4_box(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let body = parts.concat();
    let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
    out.extend_from_slice(kind);
    out.extend(body);
    out
}

fn full_box(kind: &[u8; 4], flags: u32, parts: &[&[u8]]) -> Vec<u8> {
    mp4_box(kind, &[&flags.to_be_bytes(), &parts.concat()])
}

fn be32s(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

/// The smallest MP4 Windows accepts: one 16×16 H.264 track with a single
/// sample whose chunk offset points into mdat. `moov` comes first, so
/// growing it moves the media data.
fn tiny_mp4() -> Vec<u8> {
    let matrix = be32s(&[0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000]);
    let mvhd = full_box(
        b"mvhd",
        0,
        &[
            &be32s(&[0, 0, 1000, 1000, 0x10000]),
            &[1, 0],
            &[0; 10],
            &matrix,
            &[0; 24],
            &be32s(&[2]),
        ],
    );
    let tkhd = full_box(
        b"tkhd",
        3,
        &[
            &be32s(&[0, 0, 1, 0, 1000]),
            &[0; 16],
            &matrix,
            &be32s(&[16 << 16, 16 << 16]),
        ],
    );
    let mdhd = full_box(
        b"mdhd",
        0,
        &[&be32s(&[0, 0, 1000, 1000]), &[0x55, 0xc4, 0, 0]],
    );
    let hdlr = full_box(b"hdlr", 0, &[&[0; 4], b"vide", &[0; 12], b"VideoHandler\0"]);
    let avcc = mp4_box(
        b"avcC",
        &[&[
            1, 0x42, 0xc0, 0x0a, 0xff, 0xe1, 0, 4, 0x67, 0x42, 0xc0, 0x0a, 1, 0, 4, 0x68, 0xce,
            0x3c, 0x80,
        ]],
    );
    let avc1 = mp4_box(
        b"avc1",
        &[
            &[0; 6],
            &[0, 1],
            &[0; 16],
            &[0, 16, 0, 16],
            &be32s(&[0x48_0000, 0x48_0000, 0]),
            &[0, 1],
            &[0; 32],
            &[0, 0x18, 0xff, 0xff],
            &avcc,
        ],
    );
    let stbl_with = |offset: u32| {
        mp4_box(
            b"stbl",
            &[
                &full_box(b"stsd", 0, &[&be32s(&[1]), &avc1]),
                &full_box(b"stts", 0, &[&be32s(&[1, 1, 1000])]),
                &full_box(b"stsc", 0, &[&be32s(&[1, 1, 1, 1])]),
                &full_box(b"stsz", 0, &[&be32s(&[0, 1, 16])]),
                &full_box(b"stco", 0, &[&be32s(&[1, offset])]),
            ],
        )
    };
    let moov_with = |offset: u32| {
        let minf = mp4_box(
            b"minf",
            &[
                &full_box(b"vmhd", 1, &[&[0; 8]]),
                &mp4_box(
                    b"dinf",
                    &[&full_box(
                        b"dref",
                        0,
                        &[&be32s(&[1]), &full_box(b"url ", 1, &[])],
                    )],
                ),
                &stbl_with(offset),
            ],
        );
        let trak = mp4_box(b"trak", &[&tkhd, &mp4_box(b"mdia", &[&mdhd, &hdlr, &minf])]);
        mp4_box(b"moov", &[&mvhd, &trak])
    };
    let ftyp = mp4_box(b"ftyp", &[b"isom", &be32s(&[0x200]), b"isomiso2avc1mp41"]);
    let offset = (ftyp.len() + moov_with(0).len() + 8) as u32;
    let mdat = mp4_box(b"mdat", &[&[0, 0, 0, 0x0c], MEDIA]);
    [ftyp, moov_with(offset), mdat].concat()
}

const MEDIA: &[u8] = b"MEDIA-BYTES!";

/// The 16 sample bytes the file's chunk offset points at.
fn sample_bytes(path: &Path) -> Vec<u8> {
    let data = fs::read(path).unwrap();
    let at = data.windows(4).position(|w| w == b"stco").unwrap() + 12;
    let offset = u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) as usize;
    data[offset..offset + 16].to_vec()
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn sample() -> Metadata {
    Metadata {
        title: Some("Izumi Konata by drawing193".into()),
        subject: Some("Lucky Star".into()),
        rating: 4,
        tags: strings(&["Izumi Konata", "Blue hair", "Smug", "POV"]),
        comment: Some("Sign: \"閉店\" = \"Closed\"\nBubble: \"¡Espera!\"".into()),
        authors: strings(&["drawing193", "名無し"]),
    }
}

fn write(backend: &dyn MetadataBackend, path: &Path, m: &Metadata, fields: &[Field]) {
    backend
        .write(path, m, fields, &WriteOptions::default())
        .unwrap();
}

fn check_both_ways(path: &Path) {
    let windows = WindowsBackend::new().unwrap();
    let portable = PortableBackend::new();

    write(&portable, path, &sample(), &Field::ALL);
    assert_eq!(
        windows.read(path).unwrap(),
        sample(),
        "Windows reading ours"
    );

    let other = Metadata {
        title: Some("Written by Windows".into()),
        subject: Some("Asunto ñ".into()),
        rating: 2,
        tags: strings(&["Uno", "Dos"]),
        comment: Some("Comentario".into()),
        authors: strings(&["Autor"]),
    };
    write(&windows, path, &other, &Field::ALL);
    assert_eq!(portable.read(path).unwrap(), other, "us reading Windows'");
}

#[test]
fn jpg_round_trips_both_ways() {
    let scratch = Scratch::new();
    check_both_ways(&scratch.jpg());
    assert_eq!(scratch.files(), ["konata_01.jpg"]);
}

#[test]
fn mp4_round_trips_both_ways() {
    let scratch = Scratch::new();
    let path = scratch.mp4();
    let media = sample_bytes(&path);
    check_both_ways(&path);
    assert_eq!(
        sample_bytes(&path),
        media,
        "media data still where stco says"
    );
    assert_eq!(scratch.files(), ["clip.mp4"]);
}

/// Editing some fields of a file Windows wrote keeps the rest, as Windows
/// sees it.
fn check_partial_edit(path: &Path) {
    let windows = WindowsBackend::new().unwrap();
    let portable = PortableBackend::new();
    write(&windows, path, &sample(), &Field::ALL);

    let edit = Metadata {
        title: Some("New title".into()),
        tags: strings(&["Only tag"]),
        rating: 0,
        ..sample()
    };
    write(
        &portable,
        path,
        &edit,
        &[Field::Title, Field::Tags, Field::Rating],
    );
    assert_eq!(windows.read(path).unwrap(), edit);

    // Clearing everything leaves nothing for Windows to show.
    write(&portable, path, &Metadata::default(), &Field::ALL);
    assert_eq!(windows.read(path).unwrap(), Metadata::default());
}

#[test]
fn jpg_partial_edit_of_a_windows_file() {
    let scratch = Scratch::new();
    check_partial_edit(&scratch.jpg());
}

#[test]
fn mp4_partial_edit_of_a_windows_file() {
    let scratch = Scratch::new();
    let path = scratch.mp4();
    let media = sample_bytes(&path);
    check_partial_edit(&path);
    assert_eq!(sample_bytes(&path), media);
}

#[test]
fn keeps_the_modified_date_when_asked() {
    let scratch = Scratch::new();
    let path = scratch.jpg();
    let old = SystemTime::now() - Duration::from_secs(86_400 * 30);
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(old)
        .unwrap();
    let options = WriteOptions {
        keep_modified_date: true,
    };
    PortableBackend::new()
        .write(&path, &sample(), &[Field::Title], &options)
        .unwrap();
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    assert!(modified.duration_since(old).unwrap_or_default() < Duration::from_secs(2));
}

#[test]
fn refuses_read_only_files_and_leaves_no_temp_files() {
    let scratch = Scratch::new();
    let path = scratch.mp4();
    let mut permissions = fs::metadata(&path).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&path, permissions).unwrap();
    let err = PortableBackend::new()
        .write(&path, &sample(), &Field::ALL, &WriteOptions::default())
        .unwrap_err();
    assert!(matches!(err, Error::ReadOnly(_)));
    assert_eq!(fs::read(&path).unwrap(), tiny_mp4());
    assert_eq!(scratch.files(), ["clip.mp4"]);
}

#[test]
fn a_broken_file_is_left_untouched() {
    let scratch = Scratch::new();
    let path = scratch.dir.join("broken.mp4");
    let mut data = tiny_mp4();
    data.truncate(100);
    fs::write(&path, &data).unwrap();
    assert!(PortableBackend::new()
        .write(&path, &sample(), &Field::ALL, &WriteOptions::default())
        .is_err());
    assert_eq!(fs::read(&path).unwrap(), data);
    assert_eq!(scratch.files(), ["broken.mp4"]);
}
