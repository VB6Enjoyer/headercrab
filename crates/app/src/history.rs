//! Undo and redo for metadata edits. Each step remembers every touched
//! file's metadata before and after, so undoing works the same whether or
//! not the file has been saved since. Renaming and moving files are steps
//! too, remembering where each file was and where it went.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use headercrab_core::{Field, Metadata};

/// Steps kept; older ones are dropped.
const LIMIT: usize = 200;
/// Typing in the same field within this long of the last keystroke joins
/// the same undo step.
const MERGE_WINDOW: Duration = Duration::from_millis(1500);

pub struct Change {
    pub path: PathBuf,
    pub before: Metadata,
    pub after: Metadata,
}

pub struct Step {
    /// What the step did, e.g. `Add tag "Smug"`.
    pub label: String,
    pub changes: Vec<Change>,
    /// Files renamed or moved: (from, to).
    pub moves: Vec<(PathBuf, PathBuf)>,
    /// Typing in a text field: which field, on which files.
    merge: Option<(Field, Vec<PathBuf>)>,
    at: Instant,
}

#[derive(Default)]
pub struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
}

impl History {
    /// Records an edit. `merge` marks typing in a text field, which joins
    /// the previous step if that was typing in the same field on the same
    /// files a moment ago.
    pub fn record(
        &mut self,
        label: String,
        changes: Vec<Change>,
        merge: Option<(Field, Vec<PathBuf>)>,
    ) {
        if changes.is_empty() {
            return;
        }
        self.redo.clear();
        if let Some(last) = self.undo.last_mut() {
            if merge.is_some() && last.merge == merge && last.at.elapsed() < MERGE_WINDOW {
                for change in changes {
                    match last.changes.iter_mut().find(|c| c.path == change.path) {
                        Some(existing) => existing.after = change.after,
                        None => last.changes.push(change),
                    }
                }
                last.at = Instant::now();
                return;
            }
        }
        self.push(Step {
            label,
            changes,
            moves: Vec::new(),
            merge,
            at: Instant::now(),
        });
    }

    /// Records files renamed or moved, as (from, to).
    pub fn record_moves(&mut self, label: String, moves: Vec<(PathBuf, PathBuf)>) {
        if moves.is_empty() {
            return;
        }
        self.redo.clear();
        self.push(Step {
            label,
            changes: Vec::new(),
            moves,
            merge: None,
            at: Instant::now(),
        });
    }

    fn push(&mut self, step: Step) {
        self.undo.push(step);
        if self.undo.len() > LIMIT {
            self.undo.remove(0);
        }
    }

    /// Follows files that were renamed or moved, so edits made before still
    /// undo on the right file. The steps' own moves are left as they were:
    /// each is undone from where its files are at that point.
    pub fn rename_paths(&mut self, renamed: &HashMap<PathBuf, PathBuf>) {
        for step in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            for change in &mut step.changes {
                if let Some(to) = renamed.get(&change.path) {
                    change.path.clone_from(to);
                }
            }
            if let Some((_, paths)) = &mut step.merge {
                for path in paths {
                    if let Some(to) = renamed.get(path) {
                        path.clone_from(to);
                    }
                }
            }
        }
    }

    /// Takes the last step off the undo list. Apply each change's `before`.
    pub fn undo(&mut self) -> Option<&Step> {
        let mut step = self.undo.pop()?;
        step.merge = None;
        self.redo.push(step);
        self.redo.last()
    }

    /// Takes the last undone step back. Apply each change's `after`.
    pub fn redo(&mut self) -> Option<&Step> {
        let step = self.redo.pop()?;
        self.undo.push(step);
        self.undo.last()
    }

    /// The step that undo (or redo) would take next, without taking it.
    pub fn peek(&self, redo: bool) -> Option<&Step> {
        if redo {
            self.redo.last()
        } else {
            self.undo.last()
        }
    }

    pub fn next_undo(&self) -> Option<&str> {
        self.undo.last().map(|s| s.label.as_str())
    }

    pub fn next_redo(&self) -> Option<&str> {
        self.redo.last().map(|s| s.label.as_str())
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titled(title: &str) -> Metadata {
        Metadata {
            title: Some(title.into()),
            ..Default::default()
        }
    }

    fn change(path: &str, before: &str, after: &str) -> Vec<Change> {
        vec![Change {
            path: path.into(),
            before: titled(before),
            after: titled(after),
        }]
    }

    #[test]
    fn undo_and_redo_walk_the_steps() {
        let mut h = History::default();
        h.record("one".into(), change("a.jpg", "", "1"), None);
        h.record("two".into(), change("a.jpg", "1", "2"), None);
        assert_eq!(h.next_undo(), Some("two"));

        let step = h.undo().unwrap();
        assert_eq!(step.changes[0].before, titled("1"));
        assert_eq!(h.next_undo(), Some("one"));
        assert_eq!(h.next_redo(), Some("two"));

        let step = h.redo().unwrap();
        assert_eq!(step.changes[0].after, titled("2"));
        assert_eq!(h.next_redo(), None);
    }

    #[test]
    fn edits_follow_renamed_files() {
        let mut h = History::default();
        h.record("one".into(), change("a.jpg", "", "1"), None);
        h.record_moves("Rename".into(), vec![("a.jpg".into(), "b.jpg".into())]);
        h.rename_paths(&HashMap::from([("a.jpg".into(), "b.jpg".into())]));

        let step = h.undo().unwrap();
        assert_eq!(step.moves, [("a.jpg".into(), "b.jpg".into())]);
        let step = h.undo().unwrap();
        assert_eq!(step.changes[0].path, PathBuf::from("b.jpg"));
    }

    #[test]
    fn a_new_edit_clears_redo() {
        let mut h = History::default();
        h.record("one".into(), change("a.jpg", "", "1"), None);
        h.undo();
        h.record("other".into(), change("a.jpg", "", "x"), None);
        assert_eq!(h.next_redo(), None);
    }

    #[test]
    fn typing_in_one_field_merges_into_one_step() {
        let mut h = History::default();
        let key = || Some((Field::Title, vec![PathBuf::from("a.jpg")]));
        h.record("Edit title".into(), change("a.jpg", "", "K"), key());
        h.record("Edit title".into(), change("a.jpg", "K", "Ko"), key());
        h.record("Edit title".into(), change("a.jpg", "Ko", "Kon"), key());

        let step = h.undo().unwrap();
        assert_eq!(step.changes[0].before, titled(""));
        assert_eq!(step.changes[0].after, titled("Kon"));
        assert_eq!(h.next_undo(), None);
    }

    #[test]
    fn typing_in_another_field_starts_a_new_step() {
        let mut h = History::default();
        let file = || vec![PathBuf::from("a.jpg")];
        h.record(
            "t".into(),
            change("a.jpg", "", "K"),
            Some((Field::Title, file())),
        );
        h.record(
            "s".into(),
            change("a.jpg", "K", "K"),
            Some((Field::Subject, file())),
        );
        assert_eq!(h.next_undo(), Some("s"));
        h.undo();
        assert_eq!(h.next_undo(), Some("t"));
    }
}
