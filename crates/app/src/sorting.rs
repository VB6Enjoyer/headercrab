//! The order of the file list.

use std::cmp::Ordering;
use std::path::Path;
use std::time::SystemTime;

use headercrab_core::{MediaKind, Metadata};

use crate::scan::FileEntry;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortBy {
    Name,
    Modified,
    Size,
    Type,
    Rating,
    Title,
    Subject,
    Authors,
    Tags,
}

impl SortBy {
    pub const ALL: [SortBy; 9] = [
        SortBy::Name,
        SortBy::Modified,
        SortBy::Size,
        SortBy::Type,
        SortBy::Rating,
        SortBy::Title,
        SortBy::Subject,
        SortBy::Authors,
        SortBy::Tags,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SortBy::Name => "Name",
            SortBy::Modified => "Date modified",
            SortBy::Size => "Size",
            SortBy::Type => "Type",
            SortBy::Rating => "Rating",
            SortBy::Title => "Title",
            SortBy::Subject => "Subject",
            SortBy::Authors => "Authors",
            SortBy::Tags => "Number of tags",
        }
    }

    /// The name kept in the app's settings.
    pub fn key(self) -> &'static str {
        match self {
            SortBy::Name => "name",
            SortBy::Modified => "modified",
            SortBy::Size => "size",
            SortBy::Type => "type",
            SortBy::Rating => "rating",
            SortBy::Title => "title",
            SortBy::Subject => "subject",
            SortBy::Authors => "authors",
            SortBy::Tags => "tags",
        }
    }

    pub fn from_key(key: &str) -> Option<SortBy> {
        SortBy::ALL.into_iter().find(|s| s.key() == key)
    }

    /// Dates, sizes and counts are usually wanted biggest first.
    pub fn descending_by_default(self) -> bool {
        matches!(
            self,
            SortBy::Modified | SortBy::Size | SortBy::Rating | SortBy::Tags
        )
    }

    /// Whether the order depends on metadata, which arrives as files are read.
    pub fn needs_metadata(self) -> bool {
        matches!(
            self,
            SortBy::Rating | SortBy::Title | SortBy::Subject | SortBy::Authors | SortBy::Tags
        )
    }

    /// What the direction button says.
    pub fn direction_label(self, descending: bool) -> &'static str {
        match (self, descending) {
            (SortBy::Modified, false) => "Oldest first",
            (SortBy::Modified, true) => "Newest first",
            (SortBy::Size, false) => "Smallest first",
            (SortBy::Size, true) => "Largest first",
            (SortBy::Rating, false) => "Lowest first",
            (SortBy::Rating, true) => "Highest first",
            (SortBy::Tags, false) => "Fewest first",
            (SortBy::Tags, true) => "Most first",
            (_, false) => "A to Z",
            (_, true) => "Z to A",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sort {
    pub by: SortBy,
    pub descending: bool,
}

impl Default for Sort {
    fn default() -> Self {
        Sort {
            by: SortBy::Name,
            descending: false,
        }
    }
}

enum Value {
    Text(String),
    Number(u64),
    /// Not read yet, or an empty field: last whichever the direction.
    Missing,
}

/// Indices into `files`, in display order. Ties keep name order.
pub fn order<'a>(
    files: &[FileEntry],
    sort: Sort,
    metadata: impl Fn(&Path) -> Option<&'a Metadata>,
) -> Vec<usize> {
    let text = |s: Option<&String>| match s.map(|s| s.trim()) {
        Some(s) if !s.is_empty() => Value::Text(s.to_lowercase()),
        _ => Value::Missing,
    };
    let keys: Vec<(Value, String)> = files
        .iter()
        .map(|file| {
            let m = metadata(&file.path);
            let value = match sort.by {
                SortBy::Name => Value::Missing,
                SortBy::Modified => file.modified.map_or(Value::Missing, |t| {
                    Value::Number(
                        t.duration_since(SystemTime::UNIX_EPOCH)
                            .map_or(0, |d| d.as_secs()),
                    )
                }),
                SortBy::Size => Value::Number(file.size),
                SortBy::Type => Value::Text(
                    match file.kind {
                        MediaKind::Jpeg => "jpg",
                        MediaKind::Mp4 => "mp4",
                    }
                    .to_string(),
                ),
                SortBy::Rating => m.map_or(Value::Missing, |m| Value::Number(m.rating.into())),
                SortBy::Title => text(m.and_then(|m| m.title.as_ref())),
                SortBy::Subject => text(m.and_then(|m| m.subject.as_ref())),
                SortBy::Authors => text(m.and_then(|m| m.authors.first())),
                SortBy::Tags => m.map_or(Value::Missing, |m| Value::Number(m.tags.len() as u64)),
            };
            (value, file.label.to_lowercase())
        })
        .collect();

    let mut order: Vec<usize> = (0..files.len()).collect();
    order.sort_by(|&a, &b| {
        let (va, na) = &keys[a];
        let (vb, nb) = &keys[b];
        let by_value = match (va, vb) {
            (Value::Missing, Value::Missing) => Ordering::Equal,
            (Value::Missing, _) => Ordering::Greater,
            (_, Value::Missing) => Ordering::Less,
            (Value::Number(x), Value::Number(y)) => directed(x.cmp(y), sort.descending),
            (Value::Text(x), Value::Text(y)) => directed(natural_cmp(x, y), sort.descending),
            (Value::Number(_), Value::Text(_)) => Ordering::Less,
            (Value::Text(_), Value::Number(_)) => Ordering::Greater,
        };
        let by_name = natural_cmp(na, nb);
        let by_name = if sort.by == SortBy::Name {
            directed(by_name, sort.descending)
        } else {
            by_name
        };
        by_value.then(by_name)
    });
    order
}

fn directed(ordering: Ordering, descending: bool) -> Ordering {
    if descending {
        ordering.reverse()
    } else {
        ordering
    }
}

/// Compares the way Explorer does: numbers inside names by value, so
/// "konata_2" comes before "konata_10". Expects lowercase text.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let (si, sj) = (i, j);
            while i < a.len() && a[i].is_ascii_digit() {
                i += 1;
            }
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            let (da, db) = (&a[si..i], &b[sj..j]);
            let trim = |d: &[u8]| {
                let zeros = d.iter().take_while(|&&c| c == b'0').count();
                d[zeros..].to_vec()
            };
            let (ta, tb) = (trim(da), trim(db));
            let ordering = ta
                .len()
                .cmp(&tb.len())
                .then_with(|| ta.cmp(&tb))
                .then_with(|| da.len().cmp(&db.len()));
            if ordering != Ordering::Equal {
                return ordering;
            }
        } else {
            if a[i] != b[j] {
                // Byte order is code point order for UTF-8 text.
                return a[i].cmp(&b[j]);
            }
            i += 1;
            j += 1;
        }
    }
    (a.len() - i).cmp(&(b.len() - j))
}

/// The value the list is sorted by, shown beside each name (none for the
/// name itself, the type and the rating, which the row shows already).
pub fn shown_value(
    by: SortBy,
    file: &FileEntry,
    metadata: Option<&Metadata>,
    now: SystemTime,
) -> Option<String> {
    let nonempty = |s: &Option<String>| {
        s.as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(String::from)
    };
    match by {
        SortBy::Name | SortBy::Type | SortBy::Rating => None,
        SortBy::Modified => file.modified.map(|t| age(t, now)),
        SortBy::Size => Some(human_size(file.size)),
        SortBy::Title => metadata.and_then(|m| nonempty(&m.title)),
        SortBy::Subject => metadata.and_then(|m| nonempty(&m.subject)),
        SortBy::Authors => metadata
            .filter(|m| !m.authors.is_empty())
            .map(|m| m.authors.join("; ")),
        SortBy::Tags => metadata.map(|m| match m.tags.len() {
            1 => "1 tag".to_string(),
            n => format!("{n} tags"),
        }),
    }
}

/// How long ago, such as "3 days ago".
pub fn age(time: SystemTime, now: SystemTime) -> String {
    let secs = now.duration_since(time).map_or(0, |d| d.as_secs());
    let (n, unit) = match secs {
        0..60 => return "just now".into(),
        60..3_600 => (secs / 60, "min"),
        3_600..86_400 => (secs / 3_600, "hour"),
        86_400..2_592_000 => (secs / 86_400, "day"),
        2_592_000..31_536_000 => (secs / 2_592_000, "month"),
        _ => (secs / 31_536_000, "year"),
    };
    let s = if n == 1 || unit == "min" { "" } else { "s" };
    format!("{n} {unit}{s} ago")
}

pub fn human_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let b = bytes as f64;
    if b >= KB * KB * KB {
        format!("{:.1} GB", b / (KB * KB * KB))
    } else if b >= KB * KB {
        format!("{:.1} MB", b / (KB * KB))
    } else {
        format!("{:.0} KB", (b / KB).max(1.0))
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Duration;

    use super::*;

    fn entry(name: &str, size: u64) -> FileEntry {
        FileEntry {
            path: PathBuf::from(name),
            label: name.to_string(),
            kind: MediaKind::Jpeg,
            modified: None,
            size,
        }
    }

    #[test]
    fn numbers_in_names_sort_by_value() {
        let mut names = vec!["konata_10", "konata_2", "konata_02", "konata_1", "konata"];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            names,
            ["konata", "konata_1", "konata_2", "konata_02", "konata_10"]
        );
        assert_eq!(natural_cmp("a", "b"), Ordering::Less);
        assert_eq!(
            natural_cmp("x99999999999999999999", "x1"),
            Ordering::Greater
        );
    }

    #[test]
    fn files_without_the_value_go_last_either_way() {
        let files = vec![entry("a.jpg", 1), entry("b.jpg", 2), entry("c.jpg", 3)];
        let rated = |stars: u8| Metadata {
            rating: stars,
            subject: Some(format!("S{stars}")),
            ..Default::default()
        };
        let metas: Vec<Option<Metadata>> = vec![Some(rated(2)), None, Some(rated(5))];
        let lookup = |p: &Path| {
            let i = files.iter().position(|f| f.path == p).unwrap();
            metas[i].as_ref()
        };
        let sort = |by, descending| order(&files, Sort { by, descending }, lookup);
        assert_eq!(sort(SortBy::Rating, true), [2, 0, 1]);
        assert_eq!(sort(SortBy::Rating, false), [0, 2, 1]);
        assert_eq!(sort(SortBy::Subject, true), [2, 0, 1]);
        assert_eq!(sort(SortBy::Size, true), [2, 1, 0]);
        assert_eq!(sort(SortBy::Name, true), [2, 1, 0]);
        assert_eq!(sort(SortBy::Name, false), [0, 1, 2]);
    }

    #[test]
    fn ages_read_naturally() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(100_000_000);
        let ago = |secs| age(now - Duration::from_secs(secs), now);
        assert_eq!(ago(5), "just now");
        assert_eq!(ago(120), "2 min ago");
        assert_eq!(ago(3_600), "1 hour ago");
        assert_eq!(ago(3 * 86_400), "3 days ago");
        assert_eq!(ago(400 * 86_400), "1 year ago");
        assert_eq!(human_size(500), "1 KB");
        assert_eq!(human_size(2_500_000), "2.4 MB");
    }
}
