//! Renaming and moving files on disk.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Not allowed in Windows file names; refused everywhere so names work on both.
const FORBIDDEN: &[char] = &['<', '>', ':', '"', '/', '\\', '|', '?', '*'];
/// Names Windows keeps for devices.
const RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Checks a new name (without its extension).
pub fn check_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("The name is empty.".into());
    }
    if let Some(c) = name.chars().find(|c| FORBIDDEN.contains(c)) {
        return Err(format!("A file name can't contain {c}"));
    }
    if name.chars().any(char::is_control) {
        return Err("A file name can't contain control characters.".into());
    }
    if name.ends_with('.') || name.ends_with(' ') {
        return Err("A file name can't end with a dot or a space.".into());
    }
    if name.starts_with(' ') {
        return Err("A file name can't start with a space.".into());
    }
    if RESERVED.contains(&name.to_ascii_uppercase().as_str()) {
        return Err(format!("Windows keeps the name {name} for itself."));
    }
    Ok(())
}

/// New names (without extensions) for files renamed together: each run of
/// `#` becomes a number counting from `start`, padded with zeros to the
/// run's length, and `*` becomes the file's current name.
pub fn pattern_names(pattern: &str, stems: &[String], start: u64) -> Result<Vec<String>, String> {
    if stems.len() > 1 && !pattern.contains('#') {
        return Err("Put # where the number goes, such as konata_##.".into());
    }
    stems
        .iter()
        .enumerate()
        .map(|(i, stem)| {
            let n = start + i as u64;
            let mut name = String::new();
            let mut chars = pattern.chars().peekable();
            while let Some(c) = chars.next() {
                match c {
                    '#' => {
                        let mut width = 1;
                        while chars.next_if_eq(&'#').is_some() {
                            width += 1;
                        }
                        name.push_str(&format!("{n:0width$}"));
                    }
                    '*' => name.push_str(stem),
                    c => name.push(c),
                }
            }
            check_name(&name)?;
            Ok(name)
        })
        .collect()
}

/// A starting pattern for renaming `count` files: the first one's name with
/// its number (if it ends in one) turned into #s, such as `konata_##`.
pub fn suggest_pattern(stem: &str, count: usize) -> String {
    let width = count.to_string().len().max(2);
    let base = stem.trim_end_matches(|c: char| c.is_ascii_digit());
    if base.len() < stem.len() && !base.is_empty() {
        format!("{base}{}", "#".repeat(width))
    } else {
        format!("{stem}_{}", "#".repeat(width))
    }
}

/// The file's current name without its extension.
pub fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// `path` renamed to `stem`, keeping its folder and extension.
pub fn with_stem(path: &Path, stem: &str) -> PathBuf {
    let name = match path.extension() {
        Some(ext) => format!("{stem}.{}", ext.to_string_lossy()),
        None => stem.to_string(),
    };
    path.with_file_name(name)
}

/// What decides whether two paths are the same file: on Windows, case
/// doesn't count.
fn key(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text.into_owned()
    }
}

fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// Reasons a set of (from, to) moves can't go ahead: two files going to the
/// same place, or a name already taken by a file that isn't moving.
pub fn conflicts(moves: &[(PathBuf, PathBuf)]) -> Vec<String> {
    let leaving: HashSet<String> = moves.iter().map(|(from, _)| key(from)).collect();
    let mut targets = HashSet::new();
    let mut problems = Vec::new();
    for (from, to) in moves {
        if !targets.insert(key(to)) {
            problems.push(format!("Two files would be named {}", name_of(to)));
        } else if key(from) != key(to) && !leaving.contains(&key(to)) && to.exists() {
            problems.push(format!("{} already exists", name_of(to)));
        }
    }
    problems
}

/// Renames or moves files. Returns the moves that worked, and a message for
/// each that didn't.
pub fn execute(moves: &[(PathBuf, PathBuf)]) -> (Vec<(PathBuf, PathBuf)>, Vec<String>) {
    let moves: Vec<&(PathBuf, PathBuf)> = moves.iter().filter(|(a, b)| a != b).collect();
    let leaving: HashSet<String> = moves.iter().map(|(from, _)| key(from)).collect();
    let mut done = Vec::new();
    let mut errors = Vec::new();
    let fail = |from: &Path, err: io::Error| format!("Couldn't move {}: {err}", name_of(from));

    // A file taking a name another one is leaving (such as swapping two
    // names) goes through a temporary name first.
    let chained = moves
        .iter()
        .any(|(from, to)| key(from) != key(to) && leaving.contains(&key(to)));
    if !chained {
        for (from, to) in moves {
            match move_file(from, to) {
                Ok(()) => done.push((from.clone(), to.clone())),
                Err(err) => errors.push(fail(from, err)),
            }
        }
        return (done, errors);
    }

    let mut staged = Vec::new();
    for (i, (from, to)) in moves.into_iter().enumerate() {
        let temporary = with_stem(from, &format!("{}~renaming{i}", stem(from)));
        match move_file(from, &temporary) {
            Ok(()) => staged.push((from, to, temporary)),
            Err(err) => errors.push(fail(from, err)),
        }
    }
    for (from, to, temporary) in staged {
        match move_file(&temporary, to) {
            Ok(()) => done.push((from.clone(), to.clone())),
            Err(err) => {
                errors.push(fail(from, err));
                if move_file(&temporary, from).is_err() {
                    errors.push(format!(
                        "{} was left named {}",
                        name_of(from),
                        name_of(&temporary)
                    ));
                }
            }
        }
    }
    (done, errors)
}

/// Moves one file, never replacing another. Across drives, where a plain
/// rename can't work, it copies the file (keeping its date) and then
/// deletes the original.
fn move_file(from: &Path, to: &Path) -> io::Result<()> {
    if key(from) != key(to) && to.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{} already exists", name_of(to)),
        ));
    }
    match fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(err) if crosses_drives(&err) => {
            let modified = fs::metadata(from)?.modified()?;
            fs::copy(from, to)?;
            let finish = fs::File::options()
                .write(true)
                .open(to)
                .and_then(|f| f.set_modified(modified))
                .and_then(|()| fs::remove_file(from));
            if let Err(err) = finish {
                let _ = fs::remove_file(to);
                return Err(err);
            }
            Ok(())
        }
        Err(err) => Err(err),
    }
}

fn crosses_drives(err: &io::Error) -> bool {
    // ERROR_NOT_SAME_DEVICE on Windows, EXDEV elsewhere.
    let code = if cfg!(windows) { 17 } else { 18 };
    err.raw_os_error() == Some(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stems(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn patterns_number_and_keep_names() {
        assert_eq!(
            pattern_names("konata_##", &stems(&["a", "b", "c"]), 9).unwrap(),
            ["konata_09", "konata_10", "konata_11"]
        );
        assert_eq!(
            pattern_names("*_#", &stems(&["x", "y"]), 1).unwrap(),
            ["x_1", "y_2"]
        );
        assert!(pattern_names("same", &stems(&["x", "y"]), 1).is_err());
        assert_eq!(pattern_names("one", &stems(&["x"]), 1).unwrap(), ["one"]);
        assert!(pattern_names("a:b_#", &stems(&["x"]), 1).is_err());
        assert_eq!(suggest_pattern("konata_03", 12), "konata_##");
        assert_eq!(suggest_pattern("photo", 150), "photo_###");
    }

    #[test]
    fn bad_names_are_refused() {
        assert!(check_name("konata 01").is_ok());
        assert!(check_name("").is_err());
        assert!(check_name("a?b").is_err());
        assert!(check_name("dot.").is_err());
        assert!(check_name("con").is_err());
        assert_eq!(
            with_stem(Path::new("dir/old.JPG"), "new"),
            Path::new("dir/new.JPG")
        );
    }

    /// A folder for one test, deleted afterwards.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir = std::env::temp_dir()
                .join(format!("headercrab-file-ops-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }

        fn file(&self, name: &str, contents: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::write(&path, contents).unwrap();
            path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn swapping_names_goes_through_temporary_names() {
        let dir = Scratch::new("swap");
        let a = dir.file("a.jpg", "A");
        let b = dir.file("b.jpg", "B");
        let moves = vec![(a.clone(), b.clone()), (b.clone(), a.clone())];
        assert!(conflicts(&moves).is_empty());
        let (done, errors) = execute(&moves);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(done.len(), 2);
        assert_eq!(fs::read_to_string(&a).unwrap(), "B");
        assert_eq!(fs::read_to_string(&b).unwrap(), "A");
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
    }

    #[test]
    fn existing_files_are_never_replaced() {
        let dir = Scratch::new("exists");
        let a = dir.file("a.jpg", "A");
        let b = dir.file("b.jpg", "B");
        let moves = vec![(a.clone(), b.clone())];
        assert_eq!(conflicts(&moves), ["b.jpg already exists"]);
        let (done, errors) = execute(&moves);
        assert!(done.is_empty());
        assert_eq!(errors.len(), 1);
        assert_eq!(fs::read_to_string(&b).unwrap(), "B");

        let sub = dir.0.join("sub");
        fs::create_dir(&sub).unwrap();
        let (done, errors) = execute(&[(a.clone(), sub.join("a.jpg"))]);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(done.len(), 1);
        assert!(!a.exists());
        assert_eq!(fs::read_to_string(sub.join("a.jpg")).unwrap(), "A");
    }
}
