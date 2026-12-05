//! Wildcards in file arguments, such as `*.jpg` or `konata_??.mp4`. Shells
//! on Linux and macOS expand them before the program starts, but PowerShell
//! and cmd pass them through as typed, so on Windows the program expands
//! them itself.

use std::path::{Path, PathBuf};

use headercrab_core::MediaKind;

/// Replaces every argument with `*` or `?` in its file name by the JPG and
/// MP4 files it matches, sorted by name. Other arguments are kept as given.
/// A pattern that matches nothing is reported and dropped, and clears
/// `all_matched`.
pub fn expand(args: Vec<PathBuf>, all_matched: &mut bool) -> Vec<PathBuf> {
    if cfg!(windows) {
        expand_patterns(args, all_matched)
    } else {
        args
    }
}

fn expand_patterns(args: Vec<PathBuf>, all_matched: &mut bool) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for arg in args {
        match files_matching(&arg) {
            None => out.push(arg),
            Some(found) if found.is_empty() => {
                eprintln!("error: no JPG or MP4 files match {}", arg.display());
                *all_matched = false;
            }
            Some(found) => out.extend(found),
        }
    }
    out
}

/// The media files matching `arg`, or `None` if it isn't a pattern.
/// Only the file name can hold wildcards, not the folders before it.
fn files_matching(arg: &Path) -> Option<Vec<PathBuf>> {
    let name = arg.file_name()?.to_str()?;
    if !name.contains(['*', '?']) || arg.exists() {
        return None;
    }
    let pattern: Vec<char> = name.to_lowercase().chars().collect();
    let folder = arg.parent().filter(|p| !p.as_os_str().is_empty());
    let mut found: Vec<PathBuf> = std::fs::read_dir(folder.unwrap_or(Path::new(".")))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let lower: Vec<char> = name.to_lowercase().chars().collect();
            let path = match folder {
                Some(folder) => folder.join(&name),
                None => PathBuf::from(&name),
            };
            (wildcard_match(&pattern, &lower)
                && MediaKind::from_path(&path).is_some()
                && path.is_file())
            .then_some(path)
        })
        .collect();
    found.sort();
    Some(found)
}

/// Whether `name` matches `pattern`, where `*` stands for any run of
/// characters and `?` for exactly one.
fn wildcard_match(pattern: &[char], name: &[char]) -> bool {
    let (mut p, mut n) = (0, 0);
    // Where the last `*` was, and how much of the name it has taken so far.
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == name[n]) {
            p += 1;
            n += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, n));
            p += 1;
        } else if let Some((star_p, star_n)) = star {
            // Let the `*` take one more character and try again.
            p = star_p + 1;
            n = star_n + 1;
            star = Some((star_p, star_n + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wild(pattern: &str, name: &str) -> bool {
        let p: Vec<char> = pattern.chars().collect();
        let n: Vec<char> = name.chars().collect();
        wildcard_match(&p, &n)
    }

    #[test]
    fn stars_and_question_marks() {
        assert!(wild("*.jpg", "konata_01.jpg"));
        assert!(wild("*", "anything"));
        assert!(wild("konata_??.jpg", "konata_01.jpg"));
        assert!(!wild("konata_??.jpg", "konata_1.jpg"));
        assert!(wild("*_*.mp4", "a_b_c.mp4"));
        assert!(wild("a*b*c", "abc"));
        assert!(!wild("*.jpg", "konata.jpg.bak"));
        assert!(!wild("*.mp4", "clip.jpg"));
    }

    /// A folder of files for one test, deleted when the test ends.
    struct Folder(PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn expands_patterns_to_media_files() {
        let dir =
            std::env::temp_dir().join(format!("headercrab-wildcards-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("folder.jpg")).unwrap();
        let folder = Folder(dir);
        for name in ["b.jpg", "a.JPG", "c.mp4", "notes.txt"] {
            std::fs::write(folder.0.join(name), b"").unwrap();
        }

        let mut all_matched = true;
        let got = expand_patterns(
            vec![
                folder.0.join("*.jpg"),
                folder.0.join("?.mp4"),
                PathBuf::from("plain.jpg"),
            ],
            &mut all_matched,
        );
        let names: Vec<_> = got
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        // Ignores case, skips the folder named like a JPG, keeps plain names.
        assert_eq!(names, ["a.JPG", "b.jpg", "c.mp4", "plain.jpg"]);
        assert!(all_matched);

        let got = expand_patterns(vec![folder.0.join("*.txt")], &mut all_matched);
        assert!(got.is_empty());
        assert!(!all_matched);
    }
}
