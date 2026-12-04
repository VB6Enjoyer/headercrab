//! End-to-end tests against real files, through the real Windows property
//! handlers. Each test works on its own copy of the fixture in its own
//! temporary folder, which is deleted afterwards.

#![cfg(windows)]

use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

use headercrab_backend_windows::WindowsBackend;
use headercrab_core::{Error, Field, Metadata, MetadataBackend, WriteOptions};

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/sample.jpg");

/// A temporary folder holding one copy of the fixture, removed on drop.
struct Scratch {
    dir: PathBuf,
    file: PathBuf,
}

impl Scratch {
    fn new() -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "headercrab-test-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("konata_01.jpg");
        fs::copy(FIXTURE, &file).unwrap();
        Scratch { dir, file }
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
        if let Ok(meta) = fs::metadata(&self.file) {
            let mut permissions = meta.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
            let _ = fs::set_permissions(&self.file, permissions);
        }
        let _ = fs::remove_dir_all(&self.dir);
    }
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

fn write_all(backend: &WindowsBackend, path: &Path, m: &Metadata) {
    backend
        .write(path, m, &Field::ALL, &WriteOptions::default())
        .unwrap();
}

/// The compressed image data: everything from the Start Of Scan marker on.
/// Metadata lives in segments before it, so this must never change.
fn scan_data(path: &Path) -> Vec<u8> {
    let bytes = fs::read(path).unwrap();
    let sos = bytes
        .windows(2)
        .position(|w| w == [0xFF, 0xDA])
        .expect("JPEG has no SOS marker");
    bytes[sos..].to_vec()
}

#[test]
fn writes_and_reads_every_field() {
    let s = Scratch::new();
    let backend = WindowsBackend::new().unwrap();
    assert_eq!(backend.read(&s.file).unwrap(), Metadata::default());

    write_all(&backend, &s.file, &sample());
    assert_eq!(backend.read(&s.file).unwrap(), sample());
}

#[test]
fn writing_some_fields_leaves_the_others_alone() {
    let s = Scratch::new();
    let backend = WindowsBackend::new().unwrap();
    write_all(&backend, &s.file, &sample());

    let mut changed = sample();
    changed.rating = 5;
    changed.title = Some("Something else".into());
    // Only Rating is written, so the new title must not be saved.
    backend
        .write(
            &s.file,
            &changed,
            &[Field::Rating],
            &WriteOptions::default(),
        )
        .unwrap();

    let expected = Metadata {
        rating: 5,
        ..sample()
    };
    assert_eq!(backend.read(&s.file).unwrap(), expected);
}

#[test]
fn empty_values_clear_fields() {
    let s = Scratch::new();
    let backend = WindowsBackend::new().unwrap();
    write_all(&backend, &s.file, &sample());

    write_all(&backend, &s.file, &Metadata::default());
    assert_eq!(backend.read(&s.file).unwrap(), Metadata::default());
}

#[test]
fn image_data_is_untouched() {
    let s = Scratch::new();
    let backend = WindowsBackend::new().unwrap();
    let before = scan_data(&s.file);

    write_all(&backend, &s.file, &sample());
    assert_eq!(scan_data(&s.file), before);
    write_all(&backend, &s.file, &Metadata::default());
    assert_eq!(scan_data(&s.file), before);
}

#[test]
fn leaves_no_extra_files() {
    let s = Scratch::new();
    let backend = WindowsBackend::new().unwrap();
    write_all(&backend, &s.file, &sample());
    assert_eq!(s.files(), ["konata_01.jpg"]);
}

#[test]
fn can_keep_the_modified_date() {
    let s = Scratch::new();
    let backend = WindowsBackend::new().unwrap();
    let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000);
    let set_mtime = |t| {
        fs::OpenOptions::new()
            .write(true)
            .open(&s.file)
            .unwrap()
            .set_modified(t)
            .unwrap()
    };
    let mtime = || fs::metadata(&s.file).unwrap().modified().unwrap();

    set_mtime(old);
    let keep = WriteOptions {
        keep_modified_date: true,
    };
    backend
        .write(&s.file, &sample(), &Field::ALL, &keep)
        .unwrap();
    assert_eq!(mtime(), old);

    write_all(&backend, &s.file, &Metadata::default());
    assert_ne!(mtime(), old);
}

#[test]
fn refuses_read_only_files() {
    let s = Scratch::new();
    let backend = WindowsBackend::new().unwrap();
    let mut permissions = fs::metadata(&s.file).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&s.file, permissions).unwrap();
    let before = fs::read(&s.file).unwrap();

    let result = backend.write(&s.file, &sample(), &Field::ALL, &WriteOptions::default());
    assert!(matches!(result, Err(Error::ReadOnly(_))), "{result:?}");
    assert_eq!(fs::read(&s.file).unwrap(), before);
    assert_eq!(s.files(), ["konata_01.jpg"]);
}

#[test]
fn file_in_use_is_left_unchanged_without_leftovers() {
    let s = Scratch::new();
    let backend = WindowsBackend::new().unwrap();
    let before = fs::read(&s.file).unwrap();

    {
        // Another program holding the file open for reading only: the copy
        // can be made, but the original can't be replaced.
        const FILE_SHARE_READ: u32 = 1;
        let _lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&s.file)
            .unwrap();
        let result = backend.write(&s.file, &sample(), &Field::ALL, &WriteOptions::default());
        assert!(result.is_err());
    }

    assert_eq!(fs::read(&s.file).unwrap(), before);
    assert_eq!(s.files(), ["konata_01.jpg"]);
}

#[test]
fn rejects_unsupported_files() {
    let s = Scratch::new();
    let backend = WindowsBackend::new().unwrap();
    let png = s.dir.join("picture.png");
    fs::write(&png, b"not really a png").unwrap();
    assert!(matches!(backend.read(&png), Err(Error::Unsupported(_))));
}
