//! Tag and author suggestions: what's used in the open folder, plus what
//! you've added before (remembered between sessions).

use std::collections::HashMap;

use crate::names;

/// How many remembered names are kept between sessions.
const HISTORY_LIMIT: usize = 1000;

#[derive(Default)]
pub struct Vocabulary {
    /// Keyed by lowercase name, so "blue hair" and "Blue hair" are one entry.
    entries: HashMap<String, Entry>,
}

struct Entry {
    /// The spelling shown and inserted.
    name: String,
    /// Files in the open folder that have it.
    in_folder: u32,
    /// Times you've added it, across sessions.
    uses: u32,
}

impl Entry {
    fn score(&self) -> u32 {
        self.in_folder + self.uses
    }
}

impl Vocabulary {
    /// Recounts which names the open folder uses. Remembered names stay.
    pub fn set_folder<'a>(&mut self, names: impl IntoIterator<Item = &'a str>) {
        self.entries.retain(|_, e| e.uses > 0);
        for entry in self.entries.values_mut() {
            entry.in_folder = 0;
        }
        for name in names {
            self.entry(name).in_folder += 1;
        }
    }

    /// Remembers that `name` was added, so it ranks higher from now on.
    pub fn record_use(&mut self, name: &str) {
        let name = name.trim();
        if !name.is_empty() {
            self.entry(name).uses += 1;
        }
    }

    /// Forgets the names in `from` (any spelling), carrying how often
    /// they were used over to `to`, which also becomes the spelling shown.
    pub fn rename(&mut self, from: &[String], to: Option<&str>) {
        let mut uses = 0;
        for name in from {
            if let Some(entry) = self.entries.remove(&name.trim().to_lowercase()) {
                uses += entry.uses;
            }
        }
        if let Some(to) = to.map(str::trim).filter(|t| !t.is_empty()) {
            let entry = self.entry(to);
            entry.name = to.to_string();
            entry.uses += uses;
        }
    }

    fn entry(&mut self, name: &str) -> &mut Entry {
        self.entries
            .entry(name.to_lowercase())
            .or_insert_with(|| Entry {
                name: name.to_string(),
                in_folder: 0,
                uses: 0,
            })
    }

    /// The known spelling of `name`, if it's known: ignoring case, or else
    /// spaces, punctuation and accents too, so "Nier Automata" finds
    /// "NieR:Automata" (the most used, if several match).
    pub fn known(&self, name: &str) -> Option<&str> {
        if let Some(entry) = self.entries.get(&name.trim().to_lowercase()) {
            return Some(entry.name.as_str());
        }
        let key = names::loose_key(name);
        self.entries
            .values()
            .filter(|e| names::loose_key(&e.name) == key)
            .max_by(|a, b| a.score().cmp(&b.score()).then_with(|| b.name.cmp(&a.name)))
            .map(|e| e.name.as_str())
    }

    /// Names matching what was typed: those starting with it first, then
    /// those with a word starting with it, then any containing it. Within
    /// each group the most used come first. `skip` filters out names.
    pub fn matches(&self, query: &str, skip: impl Fn(&str) -> bool, limit: usize) -> Vec<String> {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return Vec::new();
        }
        let loose_query = names::loose_key(&query);
        let mut found: Vec<(u8, &Entry)> = self
            .entries
            .iter()
            .filter_map(|(key, entry)| {
                let rank = if key.starts_with(&query) {
                    0
                } else if key
                    .split(|c: char| c.is_whitespace() || c == '-' || c == '_' || c == '(')
                    .any(|word| word.starts_with(&query))
                {
                    1
                } else if key.contains(&query) || names::loose_key(key).contains(&loose_query) {
                    2
                } else if names::similar(&names::loose_key(key), &loose_query) {
                    // A typo away, such as "Konata Izmui" for "Konata Izumi".
                    3
                } else {
                    return None;
                };
                Some((rank, entry))
            })
            .filter(|(_, entry)| !skip(&entry.name))
            .collect();
        found.sort_by(|(ra, a), (rb, b)| {
            ra.cmp(rb)
                .then(b.score().cmp(&a.score()))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        found
            .into_iter()
            .take(limit)
            .map(|(_, e)| e.name.clone())
            .collect()
    }

    /// The most used names. `skip` filters out names.
    pub fn top(&self, skip: impl Fn(&str) -> bool, limit: usize) -> Vec<String> {
        let mut all: Vec<&Entry> = self.entries.values().filter(|e| !skip(&e.name)).collect();
        all.sort_by(|a, b| {
            b.score()
                .cmp(&a.score())
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        all.into_iter()
            .take(limit)
            .map(|e| e.name.clone())
            .collect()
    }

    /// The remembered names, one "uses<TAB>name" per line.
    pub fn to_storage(&self) -> String {
        let mut used: Vec<&Entry> = self.entries.values().filter(|e| e.uses > 0).collect();
        used.sort_by(|a, b| b.uses.cmp(&a.uses).then_with(|| a.name.cmp(&b.name)));
        used.iter()
            .take(HISTORY_LIMIT)
            .map(|e| format!("{}\t{}", e.uses, e.name))
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn from_storage(text: &str) -> Self {
        let mut vocab = Vocabulary::default();
        for line in text.lines() {
            let Some((uses, name)) = line.split_once('\t') else {
                continue;
            };
            let (Ok(uses), name) = (uses.parse::<u32>(), name.trim()) else {
                continue;
            };
            if !name.is_empty() && uses > 0 {
                vocab.entry(name).uses += uses;
            }
        }
        vocab
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vocab() -> Vocabulary {
        let mut v = Vocabulary::default();
        v.set_folder([
            "Blue hair",
            "Blue hair",
            "Smug",
            "School uniform",
            "Light blue eyes",
            "Izumi Konata",
        ]);
        v
    }

    #[test]
    fn prefix_matches_come_before_word_and_substring_matches() {
        let v = vocab();
        assert_eq!(
            v.matches("blu", |_| false, 10),
            ["Blue hair", "Light blue eyes"]
        );
        assert_eq!(v.matches("ni", |_| false, 10), ["School uniform"]);
        assert_eq!(v.matches("kon", |_| false, 10), ["Izumi Konata"]);
    }

    #[test]
    fn more_used_names_rank_higher_and_skip_filters() {
        let mut v = vocab();
        assert_eq!(v.top(|_| false, 1), ["Blue hair"]);
        for _ in 0..3 {
            v.record_use("smug");
        }
        assert_eq!(v.top(|_| false, 1), ["Smug"]);
        assert_eq!(v.top(|n| n == "Smug", 1), ["Blue hair"]);
    }

    #[test]
    fn known_ignores_case_and_keeps_first_spelling() {
        let v = vocab();
        assert_eq!(v.known("blue HAIR"), Some("Blue hair"));
        assert_eq!(v.known("Red hair"), None);
        assert_eq!(v.known("blue-hair"), Some("Blue hair"));
    }

    #[test]
    fn history_survives_a_round_trip_and_folder_recounts() {
        let mut v = vocab();
        v.record_use("POV");
        v.record_use("POV");
        let restored = Vocabulary::from_storage(&v.to_storage());
        assert_eq!(restored.top(|_| false, 10), ["POV"]);

        // Names only the old folder had are forgotten; used ones stay.
        v.set_folder(["Mercy"]);
        let mut names = v.top(|_| false, 10);
        names.sort();
        assert_eq!(names, ["Mercy", "POV"]);
    }
}
