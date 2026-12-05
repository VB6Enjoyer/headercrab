//! Search queries for finding files by their metadata, such as
//! `tag:"blue hair" -tag:smug rating>=4`. Used by the desktop app's filter
//! box and by the library search across folders.
//!
//! Every term must match. Terms:
//! - `word` or `"some words"`: in the name, title, subject, comments, tags
//!   or authors.
//! - `tag:name`, `author:name`: has that exact tag or author (ignoring case).
//!   End with `*` to match the start: `tag:blue*`.
//! - `title:`, `subject:`, `comment:`, `name:` followed by text: that field
//!   contains it.
//! - `rating:4`, `rating>=4`, `rating<3` (0 means unrated).
//! - `has:tags`, `no:tags` (also title, subject, comment, authors, rating);
//!   `is:untagged` and `is:unrated` for short.
//! - `type:jpg`, `type:mp4`.
//!
//! Put `-` in front of any term to exclude files that match it.

use crate::{MediaKind, Metadata};

/// A parsed query. An empty query matches everything.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Query {
    terms: Vec<Term>,
}

#[derive(Debug, Clone, PartialEq)]
struct Term {
    negate: bool,
    test: Test,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextField {
    Name,
    Title,
    Subject,
    Comment,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Present {
    Title,
    Subject,
    Comment,
    Tags,
    Authors,
    Rating,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Compare {
    Less,
    LessOrEqual,
    Equal,
    GreaterOrEqual,
    Greater,
}

#[derive(Debug, Clone, PartialEq)]
enum Test {
    /// Anywhere (lowercase).
    Text(String),
    /// An exact tag or author (lowercase); `prefix` if it ended with `*`.
    Tag {
        name: String,
        prefix: bool,
    },
    Author {
        name: String,
        prefix: bool,
    },
    Field(TextField, String),
    Rating(Compare, u8),
    Has(Present),
    Kind(MediaKind),
}

/// Splits on whitespace, keeping quoted parts together (quotes removed).
fn tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut started = false;
    for c in text.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            c if c.is_whitespace() && !quoted => {
                if started {
                    out.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            c => {
                current.push(c);
                started = true;
            }
        }
    }
    if started {
        out.push(current);
    }
    out
}

fn name_test(value: &str) -> (String, bool) {
    let value = value.trim().to_lowercase();
    match value.strip_suffix('*') {
        Some(start) => (start.to_string(), true),
        None => (value, false),
    }
}

fn present(name: &str) -> Option<Present> {
    Some(match name {
        "title" => Present::Title,
        "subject" => Present::Subject,
        "comment" | "comments" => Present::Comment,
        "tag" | "tags" => Present::Tags,
        "author" | "authors" => Present::Authors,
        "rating" | "stars" => Present::Rating,
        _ => return None,
    })
}

fn rating_test(rest: &str) -> Option<Test> {
    let (compare, number) = if let Some(n) = rest.strip_prefix(">=") {
        (Compare::GreaterOrEqual, n)
    } else if let Some(n) = rest.strip_prefix("<=") {
        (Compare::LessOrEqual, n)
    } else if let Some(n) = rest.strip_prefix('>') {
        (Compare::Greater, n)
    } else if let Some(n) = rest.strip_prefix('<') {
        (Compare::Less, n)
    } else {
        let n = rest.strip_prefix(':').or_else(|| rest.strip_prefix('='))?;
        (Compare::Equal, n)
    };
    let stars: u8 = number.trim().parse().ok().filter(|&s| s <= 5)?;
    Some(Test::Rating(compare, stars))
}

/// One token as a test, and whether the test is negated by itself
/// (`is:untagged` means "no tags"). Anything not understood is plain text.
fn test(token: &str) -> (bool, Test) {
    let lower = token.to_lowercase();
    for key in ["rating", "stars"] {
        if let Some(rest) = lower.strip_prefix(key) {
            if let Some(test) = rating_test(rest) {
                return (false, test);
            }
        }
    }
    if let Some((key, value)) = token.split_once(':') {
        let key = key.to_lowercase();
        let value_lower = value.trim().to_lowercase();
        let parsed = match key.as_str() {
            "tag" | "tags" if !value_lower.is_empty() => {
                let (name, prefix) = name_test(value);
                Some(Test::Tag { name, prefix })
            }
            "author" | "authors" | "by" if !value_lower.is_empty() => {
                let (name, prefix) = name_test(value);
                Some(Test::Author { name, prefix })
            }
            "title" => Some(Test::Field(TextField::Title, value_lower)),
            "subject" => Some(Test::Field(TextField::Subject, value_lower)),
            "comment" | "comments" => Some(Test::Field(TextField::Comment, value_lower)),
            "name" | "file" => Some(Test::Field(TextField::Name, value_lower)),
            "has" => present(&value_lower).map(Test::Has),
            "is" => match value_lower.as_str() {
                "untagged" => return (true, Test::Has(Present::Tags)),
                "unrated" => return (true, Test::Has(Present::Rating)),
                "rated" => Some(Test::Has(Present::Rating)),
                "tagged" => Some(Test::Has(Present::Tags)),
                _ => None,
            },
            "type" | "kind" => match value_lower.as_str() {
                "jpg" | "jpeg" | "image" | "photo" => Some(Test::Kind(MediaKind::Jpeg)),
                "mp4" | "video" => Some(Test::Kind(MediaKind::Mp4)),
                _ => None,
            },
            _ => None,
        };
        if let Some(parsed) = parsed {
            return (false, parsed);
        }
    }
    (false, Test::Text(lower))
}

impl Query {
    pub fn parse(text: &str) -> Query {
        let terms = tokens(text)
            .into_iter()
            .filter_map(|token| {
                let (mut negate, body) = match token.strip_prefix('-') {
                    Some(rest) if !rest.is_empty() => (true, rest.to_string()),
                    _ => (false, token),
                };
                let body = match body.to_lowercase().strip_prefix("no:") {
                    Some(name) => match present(name) {
                        Some(p) => {
                            negate = !negate;
                            return Some(Term {
                                negate,
                                test: Test::Has(p),
                            });
                        }
                        None => body,
                    },
                    None => body,
                };
                let (flip, test) = test(&body);
                negate ^= flip;
                if matches!(&test, Test::Text(t) if t.is_empty()) {
                    return None;
                }
                Some(Term { negate, test })
            })
            .collect();
        Query { terms }
    }

    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    /// Whether a file matches every term. `name` is what the user sees
    /// (file name or relative path).
    pub fn matches(&self, name: &str, kind: MediaKind, m: &Metadata) -> bool {
        self.terms
            .iter()
            .all(|term| term.test.matches(name, kind, m) != term.negate)
    }
}

fn name_matches(items: &[String], name: &str, prefix: bool) -> bool {
    items.iter().any(|item| {
        let item = item.to_lowercase();
        if prefix {
            item.starts_with(name)
        } else {
            item == name
        }
    })
}

fn contains(text: Option<&str>, needle: &str) -> bool {
    text.is_some_and(|t| t.to_lowercase().contains(needle))
}

impl Test {
    fn matches(&self, name: &str, kind: MediaKind, m: &Metadata) -> bool {
        match self {
            Test::Text(needle) => {
                contains(Some(name), needle)
                    || contains(m.title.as_deref(), needle)
                    || contains(m.subject.as_deref(), needle)
                    || contains(m.comment.as_deref(), needle)
                    || m.tags
                        .iter()
                        .chain(&m.authors)
                        .any(|t| t.to_lowercase().contains(needle))
            }
            Test::Tag { name: tag, prefix } => name_matches(&m.tags, tag, *prefix),
            Test::Author {
                name: author,
                prefix,
            } => name_matches(&m.authors, author, *prefix),
            Test::Field(field, needle) => {
                let text = match field {
                    TextField::Name => Some(name),
                    TextField::Title => m.title.as_deref(),
                    TextField::Subject => m.subject.as_deref(),
                    TextField::Comment => m.comment.as_deref(),
                };
                if needle.is_empty() {
                    text.is_some()
                } else {
                    contains(text, needle)
                }
            }
            Test::Rating(compare, stars) => match compare {
                Compare::Less => m.rating < *stars,
                Compare::LessOrEqual => m.rating <= *stars,
                Compare::Equal => m.rating == *stars,
                Compare::GreaterOrEqual => m.rating >= *stars,
                Compare::Greater => m.rating > *stars,
            },
            Test::Has(present) => match present {
                Present::Title => m.title.is_some(),
                Present::Subject => m.subject.is_some(),
                Present::Comment => m.comment.is_some(),
                Present::Tags => !m.tags.is_empty(),
                Present::Authors => !m.authors.is_empty(),
                Present::Rating => m.rating > 0,
            },
            Test::Kind(k) => *k == kind,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file() -> Metadata {
        Metadata {
            title: Some("Izumi Konata by drawing193".into()),
            subject: Some("Lucky Star".into()),
            rating: 4,
            tags: vec!["Izumi Konata".into(), "Blue hair".into(), "Smug".into()],
            comment: Some("Sign: \"Closed\"".into()),
            authors: vec!["drawing193".into()],
        }
    }

    fn hit(query: &str) -> bool {
        Query::parse(query).matches("konata_01.jpg", MediaKind::Jpeg, &file())
    }

    #[test]
    fn plain_words_match_anywhere() {
        assert!(hit(""));
        assert!(hit("konata"));
        assert!(hit("LUCKY"));
        assert!(hit("closed drawing"));
        assert!(!hit("kagami"));
        assert!(hit("\"blue hair\""));
        assert!(!hit("\"hair blue\""));
    }

    #[test]
    fn tags_and_authors_match_exactly_or_by_prefix() {
        assert!(hit("tag:smug"));
        assert!(hit("tag:\"blue hair\""));
        assert!(!hit("tag:blue"));
        assert!(hit("tag:blue*"));
        assert!(hit("author:DRAWING193"));
        assert!(hit("tag:smug -tag:pov"));
        assert!(!hit("tag:smug -tag:\"blue hair\""));
    }

    #[test]
    fn ratings_compare() {
        assert!(hit("rating>=4"));
        assert!(hit("rating:4"));
        assert!(hit("stars<5"));
        assert!(!hit("rating>4"));
        assert!(!hit("rating<=3"));
        assert!(!hit("is:unrated"));
        assert!(hit("is:rated"));
    }

    #[test]
    fn missing_fields_and_types() {
        assert!(!hit("is:untagged"));
        assert!(hit("has:tags has:comment"));
        assert!(!hit("no:title"));
        assert!(hit("-no:title"));
        assert!(hit("type:jpg"));
        assert!(!hit("type:video"));
        let empty = Metadata::default();
        let q = Query::parse("is:untagged no:authors is:unrated");
        assert!(q.matches("a.mp4", MediaKind::Mp4, &empty));
        assert!(!q.matches("a.mp4", MediaKind::Mp4, &file()));
    }

    #[test]
    fn field_text_and_unknown_keys() {
        assert!(hit("subject:lucky"));
        assert!(!hit("title:lucky"));
        assert!(hit("name:_01"));
        // Not a known key: plain text, so it doesn't match.
        assert!(!hit("color:blue"));
        // A rating that isn't a number is plain text too.
        assert!(!hit("rating>=lots"));
    }
}
