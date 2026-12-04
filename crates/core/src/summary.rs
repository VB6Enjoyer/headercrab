//! What the editor shows when several files are selected: a field's value if
//! every file agrees, or "multiple values" if they don't.

use crate::Metadata;

/// A field across the selected files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shared<T> {
    /// Every selected file has this value.
    Same(T),
    /// The files disagree.
    Mixed,
}

impl<T: PartialEq + Clone> Shared<T> {
    fn of<'a, I>(mut values: I) -> Option<Self>
    where
        I: Iterator<Item = &'a T>,
        T: 'a,
    {
        let first = values.next()?;
        Some(if values.all(|v| v == first) {
            Shared::Same(first.clone())
        } else {
            Shared::Mixed
        })
    }

    pub fn same(&self) -> Option<&T> {
        match self {
            Shared::Same(v) => Some(v),
            Shared::Mixed => None,
        }
    }
}

/// A list field (tags, authors) across the selected files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListSummary {
    /// On every selected file, in the first file's order.
    pub common: Vec<String>,
    /// On some files but not all, in the order first seen.
    pub partial: Vec<String>,
}

impl ListSummary {
    fn of(lists: &[&[String]]) -> Self {
        let Some(first) = lists.first() else {
            return ListSummary::default();
        };
        let has = |list: &[String], item: &str| {
            let item = item.to_lowercase();
            list.iter().any(|t| t.to_lowercase() == item)
        };

        let common: Vec<String> = first
            .iter()
            .filter(|item| lists.iter().all(|list| has(list, item)))
            .cloned()
            .collect();
        let mut partial: Vec<String> = Vec::new();
        for item in lists.iter().flat_map(|list| list.iter()) {
            if !has(&common, item) && !has(&partial, item) {
                partial.push(item.clone());
            }
        }
        ListSummary { common, partial }
    }

    /// True when every file has exactly the same list (ignoring order).
    pub fn is_uniform(&self) -> bool {
        self.partial.is_empty()
    }
}

/// The selected files' metadata, field by field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    pub count: usize,
    pub title: Shared<Option<String>>,
    pub subject: Shared<Option<String>>,
    pub rating: Shared<u8>,
    pub tags: ListSummary,
    pub comment: Shared<Option<String>>,
    pub authors: ListSummary,
}

impl Summary {
    /// Summarizes the given files; `None` if there are none.
    pub fn of(items: &[&Metadata]) -> Option<Self> {
        let tags: Vec<&[String]> = items.iter().map(|m| m.tags.as_slice()).collect();
        let authors: Vec<&[String]> = items.iter().map(|m| m.authors.as_slice()).collect();
        Some(Summary {
            count: items.len(),
            title: Shared::of(items.iter().map(|m| &m.title))?,
            subject: Shared::of(items.iter().map(|m| &m.subject))?,
            rating: Shared::of(items.iter().map(|m| &m.rating))?,
            tags: ListSummary::of(&tags),
            comment: Shared::of(items.iter().map(|m| &m.comment))?,
            authors: ListSummary::of(&authors),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(title: &str, rating: u8, tags: &[&str]) -> Metadata {
        Metadata {
            title: (!title.is_empty()).then(|| title.to_string()),
            rating,
            tags: tags.iter().map(|t| t.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn nothing_selected() {
        assert_eq!(Summary::of(&[]), None);
    }

    #[test]
    fn one_file_is_all_same() {
        let a = meta("Konata", 4, &["Izumi Konata", "Smug"]);
        let s = Summary::of(&[&a]).unwrap();
        assert_eq!(s.title, Shared::Same(Some("Konata".into())));
        assert_eq!(s.rating, Shared::Same(4));
        assert_eq!(s.tags.common, ["Izumi Konata", "Smug"]);
        assert!(s.tags.is_uniform());
    }

    #[test]
    fn disagreeing_fields_are_mixed() {
        let a = meta("Konata", 4, &[]);
        let b = meta("Kagami", 4, &[]);
        let s = Summary::of(&[&a, &b]).unwrap();
        assert_eq!(s.title, Shared::Mixed);
        assert_eq!(s.rating, Shared::Same(4));
        assert_eq!(s.subject, Shared::Same(None));
    }

    #[test]
    fn tags_split_into_common_and_partial() {
        let a = meta("", 0, &["Izumi Konata", "Blue hair", "Smug"]);
        let b = meta("", 0, &["blue hair", "POV", "Izumi Konata"]);
        let s = Summary::of(&[&a, &b]).unwrap();
        assert_eq!(s.tags.common, ["Izumi Konata", "Blue hair"]);
        assert_eq!(s.tags.partial, ["Smug", "POV"]);
        assert!(!s.tags.is_uniform());
    }
}
