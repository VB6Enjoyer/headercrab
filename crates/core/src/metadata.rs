use std::fmt;

use crate::{rating, Result};

/// The fields HeaderCrab edits, named as in Explorer's Details tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Field {
    Title,
    Subject,
    Rating,
    Tags,
    Comment,
    Authors,
}

impl Field {
    pub const ALL: [Field; 6] = [
        Field::Title,
        Field::Subject,
        Field::Rating,
        Field::Tags,
        Field::Comment,
        Field::Authors,
    ];
}

impl fmt::Display for Field {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Field::Title => "Title",
            Field::Subject => "Subject",
            Field::Rating => "Rating",
            Field::Tags => "Tags",
            Field::Comment => "Comments",
            Field::Authors => "Authors",
        })
    }
}

/// One file's metadata.
///
/// Lists keep their order: tags are written in exactly the order given.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Metadata {
    pub title: Option<String>,
    /// "Asunto" in Spanish Windows.
    pub subject: Option<String>,
    /// 0 = unrated, 1–5 stars.
    pub rating: u8,
    pub tags: Vec<String>,
    pub comment: Option<String>,
    pub authors: Vec<String>,
}

impl Metadata {
    /// Applies `patch` and returns the fields whose value actually changed.
    pub fn apply(&mut self, patch: &MetadataPatch) -> Result<Vec<Field>> {
        let before = self.clone();

        if let Some(title) = &patch.title {
            self.title = normalize_text(title);
        }
        if let Some(subject) = &patch.subject {
            self.subject = normalize_text(subject);
        }
        if let Some(comment) = &patch.comment {
            self.comment = normalize_text(comment);
        }
        if let Some(stars) = patch.rating {
            rating::stars_to_windows(stars)?;
            self.rating = stars;
        }
        edit_list(
            &mut self.authors,
            patch.authors.as_deref(),
            &patch.add_authors,
            &patch.remove_authors,
        );
        edit_list(
            &mut self.tags,
            patch.tags.as_deref(),
            &patch.add_tags,
            &patch.remove_tags,
        );

        Ok(self.changed_fields(&before))
    }

    /// Lists the fields that differ between `self` and `other`.
    pub fn changed_fields(&self, other: &Metadata) -> Vec<Field> {
        Field::ALL
            .into_iter()
            .filter(|field| match field {
                Field::Title => self.title != other.title,
                Field::Subject => self.subject != other.subject,
                Field::Rating => self.rating != other.rating,
                Field::Tags => self.tags != other.tags,
                Field::Comment => self.comment != other.comment,
                Field::Authors => self.authors != other.authors,
            })
            .collect()
    }

    /// Sets `field` to its value in `from`.
    pub fn copy_field(&mut self, from: &Metadata, field: Field) {
        match field {
            Field::Title => self.title.clone_from(&from.title),
            Field::Subject => self.subject.clone_from(&from.subject),
            Field::Rating => self.rating = from.rating,
            Field::Tags => self.tags.clone_from(&from.tags),
            Field::Comment => self.comment.clone_from(&from.comment),
            Field::Authors => self.authors.clone_from(&from.authors),
        }
    }
}

/// The two list fields, for edits that work on either.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ListField {
    Tags,
    Authors,
}

impl Metadata {
    pub fn list(&self, field: ListField) -> &[String] {
        match field {
            ListField::Tags => &self.tags,
            ListField::Authors => &self.authors,
        }
    }

    /// Renames items across a list: every item matching one of `from`
    /// (ignoring case) is replaced by `to`, which takes the place of the
    /// first match. Several names become one (a merge), and `to: None`
    /// removes them. Returns whether the list changed.
    pub fn rename_items(&mut self, field: ListField, from: &[String], to: Option<&str>) -> bool {
        let from: Vec<String> = from.iter().map(|f| f.trim().to_lowercase()).collect();
        let to = to.map(str::trim).filter(|t| !t.is_empty());
        let list = match field {
            ListField::Tags => &mut self.tags,
            ListField::Authors => &mut self.authors,
        };
        if !list.iter().any(|item| from.contains(&item.to_lowercase())) {
            return false;
        }
        let mut renamed = Vec::with_capacity(list.len());
        let mut placed = false;
        for item in list.iter() {
            if from.contains(&item.to_lowercase()) {
                if let (Some(to), false) = (to, placed) {
                    renamed.push(to.to_string());
                    placed = true;
                }
            } else {
                renamed.push(item.clone());
            }
        }
        let renamed = normalize_list(&renamed);
        let changed = renamed != *list;
        *list = renamed;
        changed
    }

    /// Puts a list in a chosen order: items found in `order` (ignoring case)
    /// follow its order, and items that aren't in it keep their own order
    /// and go where `others_at` says: before `order[others_at]`, so 0 puts
    /// them first and `order.len()` last. Returns whether anything moved.
    pub fn sort_items(&mut self, field: ListField, order: &[String], others_at: usize) -> bool {
        let rank: std::collections::HashMap<String, usize> = order
            .iter()
            .enumerate()
            .map(|(i, item)| (item.to_lowercase(), i))
            .rev() // the first of any duplicates wins
            .collect();
        // Known items before the others' place, the others, then the rest.
        let key = |item: &String| match rank.get(&item.to_lowercase()) {
            Some(&i) if i < others_at => (0, i),
            Some(&i) => (2, i),
            None => (1, 0),
        };
        let list = match field {
            ListField::Tags => &mut self.tags,
            ListField::Authors => &mut self.authors,
        };
        let mut sorted = list.clone();
        sorted.sort_by_key(key); // stable: the others keep their order
        let changed = sorted != *list;
        *list = sorted;
        changed
    }
}

/// A set of edits. `None` leaves a field alone; an empty string or list
/// clears it; a rating of 0 clears the rating.
#[derive(Debug, Clone, Default)]
pub struct MetadataPatch {
    pub title: Option<String>,
    pub subject: Option<String>,
    pub comment: Option<String>,
    pub rating: Option<u8>,
    /// Replaces all authors. Applied before `add_authors` and `remove_authors`.
    pub authors: Option<Vec<String>>,
    /// Appended to the end, skipping authors the file already has.
    pub add_authors: Vec<String>,
    /// Removed wherever they are, ignoring case.
    pub remove_authors: Vec<String>,
    /// Replaces all tags. Applied before `add_tags` and `remove_tags`.
    pub tags: Option<Vec<String>>,
    /// Appended to the end, skipping tags the file already has.
    pub add_tags: Vec<String>,
    /// Removed wherever they are, ignoring case.
    pub remove_tags: Vec<String>,
}

impl MetadataPatch {
    pub fn is_empty(&self) -> bool {
        self.title.is_none()
            && self.subject.is_none()
            && self.comment.is_none()
            && self.rating.is_none()
            && self.authors.is_none()
            && self.add_authors.is_empty()
            && self.remove_authors.is_empty()
            && self.tags.is_none()
            && self.add_tags.is_empty()
            && self.remove_tags.is_empty()
    }

    /// A patch that sets every field to the values in `metadata`, used to
    /// copy metadata from one file to another.
    pub fn from_metadata(metadata: &Metadata) -> Self {
        MetadataPatch {
            title: Some(metadata.title.clone().unwrap_or_default()),
            subject: Some(metadata.subject.clone().unwrap_or_default()),
            comment: Some(metadata.comment.clone().unwrap_or_default()),
            rating: Some(metadata.rating),
            authors: Some(metadata.authors.clone()),
            tags: Some(metadata.tags.clone()),
            ..Default::default()
        }
    }
}

/// Applies a replace / add / remove edit to a list field.
fn edit_list(
    list: &mut Vec<String>,
    replace: Option<&[String]>,
    add: &[String],
    remove: &[String],
) {
    if let Some(items) = replace {
        *list = normalize_list(items);
    }
    if !add.is_empty() {
        let mut items = list.clone();
        items.extend(add.iter().cloned());
        *list = normalize_list(&items);
    }
    if !remove.is_empty() {
        let remove: Vec<String> = normalize_list(remove)
            .iter()
            .map(|t| t.to_lowercase())
            .collect();
        list.retain(|t| !remove.contains(&t.to_lowercase()));
    }
}

/// Trims text; whitespace-only becomes `None` (cleared). Comments keep
/// their inner line breaks.
fn normalize_text(text: &str) -> Option<String> {
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Splits entries on `;` (Windows' separator for multi-value fields, so
/// it can't appear inside a tag), trims them, drops empties, and removes
/// case-insensitive duplicates, keeping the first occurrence and the order.
pub(crate) fn normalize_list(items: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in items.iter().flat_map(|i| i.split(';')) {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        let lower = item.to_lowercase();
        if !out.iter().any(|existing| existing.to_lowercase() == lower) {
            out.push(item.to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    fn sample() -> Metadata {
        Metadata {
            title: Some("Izumi Konata by drawing193".into()),
            subject: Some("Lucky Star".into()),
            rating: 4,
            tags: strings(&["Izumi Konata", "Blue hair", "Smug"]),
            comment: None,
            authors: strings(&["drawing193"]),
        }
    }

    #[test]
    fn list_keeps_order_and_drops_duplicates() {
        let out = normalize_list(&strings(&[
            "White hair",
            " POV ",
            "white HAIR",
            "",
            "Asian",
        ]));
        assert_eq!(out, strings(&["White hair", "POV", "Asian"]));
    }

    #[test]
    fn list_splits_on_semicolons() {
        let out = normalize_list(&strings(&["Overwatch; Pokémon;", "Mercy"]));
        assert_eq!(out, strings(&["Overwatch", "Pokémon", "Mercy"]));
    }

    #[test]
    fn empty_patch_changes_nothing() {
        let mut m = sample();
        let changed = m.apply(&MetadataPatch::default()).unwrap();
        assert!(changed.is_empty());
        assert_eq!(m, sample());
    }

    #[test]
    fn add_tags_appends_without_duplicates() {
        let mut m = sample();
        let patch = MetadataPatch {
            add_tags: strings(&["blue hair", "Ahoge"]),
            ..Default::default()
        };
        assert_eq!(m.apply(&patch).unwrap(), vec![Field::Tags]);
        assert_eq!(
            m.tags,
            strings(&["Izumi Konata", "Blue hair", "Smug", "Ahoge"])
        );
    }

    #[test]
    fn authors_can_be_added_and_removed() {
        let mut m = sample();
        let patch = MetadataPatch {
            add_authors: strings(&["Second Artist", "DRAWING193"]),
            ..Default::default()
        };
        assert_eq!(m.apply(&patch).unwrap(), vec![Field::Authors]);
        assert_eq!(m.authors, strings(&["drawing193", "Second Artist"]));

        let patch = MetadataPatch {
            remove_authors: strings(&["drawing193"]),
            ..Default::default()
        };
        m.apply(&patch).unwrap();
        assert_eq!(m.authors, strings(&["Second Artist"]));
    }

    #[test]
    fn remove_tags_ignores_case() {
        let mut m = sample();
        let patch = MetadataPatch {
            remove_tags: strings(&["smug"]),
            ..Default::default()
        };
        m.apply(&patch).unwrap();
        assert_eq!(m.tags, strings(&["Izumi Konata", "Blue hair"]));
    }

    #[test]
    fn empty_values_clear_fields() {
        let mut m = sample();
        let patch = MetadataPatch {
            title: Some("  ".into()),
            rating: Some(0),
            authors: Some(Vec::new()),
            ..Default::default()
        };
        let changed = m.apply(&patch).unwrap();
        assert_eq!(changed, vec![Field::Title, Field::Rating, Field::Authors]);
        assert_eq!(m.title, None);
        assert_eq!(m.rating, 0);
        assert!(m.authors.is_empty());
    }

    #[test]
    fn setting_the_same_value_reports_no_change() {
        let mut m = sample();
        let patch = MetadataPatch {
            subject: Some("Lucky Star".into()),
            rating: Some(4),
            ..Default::default()
        };
        assert!(m.apply(&patch).unwrap().is_empty());
    }

    #[test]
    fn invalid_rating_is_rejected() {
        let mut m = sample();
        let patch = MetadataPatch {
            rating: Some(7),
            ..Default::default()
        };
        assert!(m.apply(&patch).is_err());
    }

    #[test]
    fn copying_metadata_reproduces_it() {
        let source = sample();
        let mut target = Metadata {
            tags: strings(&["Something else"]),
            comment: Some("old note".into()),
            ..Default::default()
        };
        target
            .apply(&MetadataPatch::from_metadata(&source))
            .unwrap();
        assert_eq!(target, source);
    }

    #[test]
    fn renaming_keeps_the_position() {
        let mut m = sample();
        assert!(m.rename_items(ListField::Tags, &strings(&["blue HAIR"]), Some("Blue Hair")));
        assert_eq!(m.tags, strings(&["Izumi Konata", "Blue Hair", "Smug"]));
        // Same spelling: nothing to do.
        assert!(!m.rename_items(ListField::Tags, &strings(&["blue hair"]), Some("Blue Hair")));
        // Not there: nothing to do.
        assert!(!m.rename_items(ListField::Authors, &strings(&["nobody"]), Some("x")));
    }

    #[test]
    fn merging_and_removing() {
        let mut m = Metadata {
            tags: strings(&["white_hair", "Smug", "White hair", "white-hair"]),
            ..Default::default()
        };
        let from = strings(&["white_hair", "white-hair"]);
        assert!(m.rename_items(ListField::Tags, &from, Some("White hair")));
        assert_eq!(m.tags, strings(&["White hair", "Smug"]));

        assert!(m.rename_items(ListField::Tags, &strings(&["smug"]), None));
        assert_eq!(m.tags, strings(&["White hair"]));
        assert_eq!(m.list(ListField::Tags), ["White hair"]);
    }

    #[test]
    fn sorting_follows_the_order_with_others_in_their_place() {
        // A set ordered top to bottom: hair, then accessories, then clothes.
        let order = strings(&["White hair", "Blue hair", "Blindfold", "Black dress"]);
        let mut m = Metadata {
            tags: strings(&[
                "black dress",
                "2B",
                "Blindfold",
                "NieR:Automata",
                "White hair",
            ]),
            ..Default::default()
        };
        // Tags not in the order (the character, the series) go first...
        assert!(m.sort_items(ListField::Tags, &order, 0));
        assert_eq!(
            m.tags,
            strings(&[
                "2B",
                "NieR:Automata",
                "White hair",
                "Blindfold",
                "black dress"
            ])
        );
        assert!(!m.sort_items(ListField::Tags, &order, 0));

        // ...or after the hair, or last.
        m.sort_items(ListField::Tags, &order, 2);
        assert_eq!(
            m.tags,
            strings(&[
                "White hair",
                "2B",
                "NieR:Automata",
                "Blindfold",
                "black dress"
            ])
        );
        m.sort_items(ListField::Tags, &order, order.len());
        assert_eq!(
            m.tags,
            strings(&[
                "White hair",
                "Blindfold",
                "black dress",
                "2B",
                "NieR:Automata"
            ])
        );
    }

    #[test]
    fn comments_keep_line_breaks() {
        let mut m = Metadata::default();
        let patch = MetadataPatch {
            comment: Some("Sign: \"Closed\"\nBubble: \"Wait!\"\n".into()),
            ..Default::default()
        };
        m.apply(&patch).unwrap();
        assert_eq!(
            m.comment.as_deref(),
            Some("Sign: \"Closed\"\nBubble: \"Wait!\"")
        );
    }
}
