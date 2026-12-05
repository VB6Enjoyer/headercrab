//! Finding the JPG and MP4 files to show.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use headercrab_core::MediaKind;

#[derive(Debug, Clone)]
pub struct FileEntry {
    pub path: PathBuf,
    /// Shown in the list: the file name, or a relative path when
    /// subfolders are included.
    pub label: String,
    pub kind: MediaKind,
    pub modified: Option<SystemTime>,
    pub size: u64,
}

impl FileEntry {
    fn new(path: PathBuf, root: Option<&Path>, info: Option<std::fs::Metadata>) -> Option<Self> {
        let kind = MediaKind::from_path(&path)?;
        let name = path.file_name()?.to_string_lossy().into_owned();
        // Skip HeaderCrab's own temporary copies if a crash left one.
        if name.starts_with("~headercrab-") {
            return None;
        }
        let label = root
            .and_then(|root| path.strip_prefix(root).ok())
            .map(|rel| rel.to_string_lossy().into_owned())
            .unwrap_or(name);
        Some(FileEntry {
            path,
            label,
            kind,
            modified: info.as_ref().and_then(|i| i.modified().ok()),
            size: info.map_or(0, |i| i.len()),
        })
    }
}

/// Lists supported files in `folder`, optionally including subfolders,
/// sorted by name ignoring case.
pub fn scan_folder(folder: &Path, recursive: bool) -> std::io::Result<Vec<FileEntry>> {
    let mut files = Vec::new();
    let mut pending = vec![folder.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            // The top folder must be readable; unreadable subfolders are skipped.
            Err(err) if dir == folder => return Err(err),
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                if recursive {
                    pending.push(entry.path());
                }
            } else if let Some(file) = FileEntry::new(
                entry.path(),
                recursive.then_some(folder),
                entry.metadata().ok(),
            ) {
                files.push(file);
            }
        }
    }
    sort(&mut files);
    Ok(files)
}

/// Turns dropped or picked paths into entries, skipping unsupported ones.
/// Files from more than one folder are labelled with their folder's name
/// too, such as `Konata/01.jpg`.
pub fn from_paths(paths: impl IntoIterator<Item = PathBuf>) -> Vec<FileEntry> {
    let mut files: Vec<FileEntry> = paths
        .into_iter()
        .filter(|p| p.is_file())
        .filter_map(|p| {
            let info = std::fs::metadata(&p).ok();
            FileEntry::new(p, None, info)
        })
        .collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    files.dedup_by(|a, b| a.path == b.path);
    let folders: HashSet<Option<&Path>> = files.iter().map(|f| f.path.parent()).collect();
    if folders.len() > 1 {
        for file in &mut files {
            if let Some(folder) = file.path.parent().and_then(Path::file_name) {
                file.label = Path::new(folder)
                    .join(&file.label)
                    .to_string_lossy()
                    .into_owned();
            }
        }
    }
    sort(&mut files);
    files
}

/// The files to open for dropped paths: folders give the files in them
/// (and in their subfolders, if `recursive`), files are taken as they are.
pub fn expand_folders(paths: Vec<PathBuf>, recursive: bool) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for path in paths {
        if path.is_dir() {
            if let Ok(files) = scan_folder(&path, recursive) {
                out.extend(files.into_iter().map(|f| f.path));
            }
        } else {
            out.push(path);
        }
    }
    out
}

fn sort(files: &mut [FileEntry]) {
    files.sort_by_cached_key(|f| f.label.to_lowercase());
}
