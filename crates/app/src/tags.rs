//! The tag manager: every tag (or author) in the open folder with how many
//! files use it, to rename, merge or remove names across all of them, and
//! a list of names that look like the same one spelled differently.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use eframe::egui::{self, RichText};
use headercrab_core::{ListField, Metadata};

use crate::names;

/// A change to make in every file of the folder.
pub struct Rename {
    pub field: ListField,
    /// Names to replace, any spelling (matched ignoring case).
    pub from: Vec<String>,
    /// The new name, or `None` to remove them.
    pub to: Option<String>,
}

/// One name, counting every spelling that differs only in case.
struct Name {
    /// The most used spelling.
    shown: String,
    /// Other spellings and how many files use each.
    variants: Vec<(String, usize)>,
    files: usize,
}

pub struct TagManager {
    pub open: bool,
    field: ListField,
    filter: String,
    /// Lowercase names ticked in the list.
    ticked: BTreeSet<String>,
    new_name: String,
    /// Duplicate groups worked out for these names, kept until they change.
    duplicates: Option<(Vec<String>, Vec<Vec<usize>>)>,
}

impl Default for TagManager {
    fn default() -> Self {
        TagManager {
            open: false,
            field: ListField::Tags,
            filter: String::new(),
            ticked: BTreeSet::new(),
            new_name: String::new(),
            duplicates: None,
        }
    }
}

/// The names in use, most used first.
fn count(metas: &[&Metadata], field: ListField) -> Vec<Name> {
    let mut by_key: HashMap<String, HashMap<&str, usize>> = HashMap::new();
    for m in metas {
        for item in m.list(field) {
            *by_key
                .entry(item.to_lowercase())
                .or_default()
                .entry(item.as_str())
                .or_default() += 1;
        }
    }
    let mut names: Vec<Name> = by_key
        .into_values()
        .map(|spellings| {
            let mut spellings: Vec<(String, usize)> = spellings
                .into_iter()
                .map(|(s, n)| (s.to_string(), n))
                .collect();
            spellings.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            let files = spellings.iter().map(|(_, n)| n).sum();
            let shown = spellings.remove(0).0;
            Name {
                shown,
                variants: spellings,
                files,
            }
        })
        .collect();
    names.sort_by(|a, b| {
        b.files
            .cmp(&a.files)
            .then_with(|| a.shown.to_lowercase().cmp(&b.shown.to_lowercase()))
    });
    names
}

/// Groups of names that are probably the same one (indices into `names`,
/// most used first): spelled the same apart from case, spaces and
/// punctuation ("NieR:Automata", "Nier Automata"), or a typo apart. Names
/// that only differ in case are one `Name` with variants, so they show up
/// here too.
fn duplicates(list: &[Name]) -> Vec<Vec<usize>> {
    let mut by_key: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, name) in list.iter().enumerate() {
        by_key
            .entry(names::loose_key(&name.shown))
            .or_default()
            .push(i);
    }
    let mut keys: Vec<(String, Vec<usize>)> = by_key.into_iter().collect();
    keys.sort_by_key(|(_, group)| group[0]);
    let lengths: Vec<usize> = keys.iter().map(|(k, _)| k.chars().count()).collect();

    // Keys a typo apart join one group.
    let mut parent: Vec<usize> = (0..keys.len()).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    for i in 0..keys.len() {
        for j in i + 1..keys.len() {
            let close = lengths[i].min(lengths[j]) >= 5 && lengths[i].abs_diff(lengths[j]) <= 2;
            if close && names::similar(&keys[i].0, &keys[j].0) {
                let (a, b) = (root(&mut parent, i), root(&mut parent, j));
                parent[a.max(b)] = a.min(b);
            }
        }
    }
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, (_, members)) in keys.iter().enumerate() {
        let r = root(&mut parent, i);
        groups.entry(r).or_default().extend(members);
    }
    let mut out: Vec<Vec<usize>> = groups
        .into_values()
        .map(|mut g| {
            g.sort_unstable();
            g
        })
        .filter(|g| g.len() > 1 || !list[g[0]].variants.is_empty())
        .collect();
    out.sort_by_key(|g| g[0]);
    out
}

/// Every spelling of the names in a group, to rename them all.
fn spellings(names: &[Name], group: &[usize]) -> Vec<String> {
    group
        .iter()
        .flat_map(|&i| {
            std::iter::once(names[i].shown.clone())
                .chain(names[i].variants.iter().map(|(s, _)| s.clone()))
        })
        .collect()
}

impl TagManager {
    pub fn show_for(&mut self, field: ListField) {
        if self.field != field {
            self.ticked.clear();
            self.new_name.clear();
        }
        self.field = field;
        self.open = true;
    }

    /// Shows the window. `metas` is every file's current metadata;
    /// `loading` how many files are still being read.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        metas: &[&Metadata],
        loading: usize,
    ) -> Option<Rename> {
        let mut open = self.open;
        let mut action = None;
        egui::Window::new("Manage tags and authors")
            .open(&mut open)
            .default_size([460.0, 560.0])
            .collapsible(false)
            .show(ctx, |ui| action = self.contents(ui, metas, loading));
        self.open = open;
        action
    }

    fn contents(
        &mut self,
        ui: &mut egui::Ui,
        metas: &[&Metadata],
        loading: usize,
    ) -> Option<Rename> {
        let mut action = None;
        ui.horizontal(|ui| {
            for (field, label) in [(ListField::Tags, "Tags"), (ListField::Authors, "Authors")] {
                if ui.selectable_label(self.field == field, label).clicked() && self.field != field
                {
                    self.show_for(field);
                }
            }
        });
        let noun = match self.field {
            ListField::Tags => "tag",
            ListField::Authors => "author",
        };
        ui.label(
            RichText::new(format!(
                "Changes apply to every file in the list ({}). They're saved with Save, like other edits, and can be undone.",
                metas.len() + loading
            ))
            .weak(),
        );
        if loading > 0 {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!(
                    "Still reading {loading} file{}; wait until every file is read.",
                    if loading == 1 { "" } else { "s" }
                ),
            );
        }
        let ready = loading == 0;
        let names = count(metas, self.field);
        ui.separator();

        let shown: Vec<String> = names.iter().map(|n| n.shown.clone()).collect();
        let groups = match &self.duplicates {
            Some((cached, groups)) if *cached == shown => groups.clone(),
            _ => {
                let groups = duplicates(&names);
                self.duplicates = Some((shown, groups.clone()));
                groups
            }
        };
        if !groups.is_empty() {
            ui.label(RichText::new("Possible duplicates").strong());
            egui::ScrollArea::vertical()
                .id_salt("duplicates")
                .max_height(150.0)
                .show(ui, |ui| {
                    for group in &groups {
                        ui.horizontal_wrapped(|ui| {
                            let all = spellings(&names, group);
                            let parts: Vec<String> = group
                                .iter()
                                .flat_map(|&i| {
                                    std::iter::once((
                                        names[i].shown.clone(),
                                        names[i].files
                                            - names[i]
                                                .variants
                                                .iter()
                                                .map(|(_, n)| n)
                                                .sum::<usize>(),
                                    ))
                                    .chain(names[i].variants.iter().cloned())
                                })
                                .map(|(s, n)| format!("\"{s}\" ({n})"))
                                .collect();
                            ui.label(parts.join(" · "));
                            let target = names[group[0]].shown.clone();
                            let button = ui
                                .add_enabled(
                                    ready,
                                    egui::Button::new(format!("Merge into \"{target}\"")),
                                )
                                .on_hover_text(
                                    "Or tick them in the list below to choose another name",
                                );
                            if button.clicked() {
                                action = Some(Rename {
                                    field: self.field,
                                    from: all,
                                    to: Some(target),
                                });
                            }
                        });
                    }
                });
            ui.separator();
        }

        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .hint_text(format!("Find a {noun}…"))
                    .desired_width(200.0),
            );
            ui.label(RichText::new(format!("{} {noun}s", names.len())).weak());
        });
        let needle = self.filter.trim().to_lowercase();
        let keys: BTreeSet<String> = names.iter().map(|n| n.shown.to_lowercase()).collect();
        self.ticked.retain(|k| keys.contains(k));

        let list_height = (ui.available_height() - 70.0).max(120.0);
        egui::ScrollArea::vertical()
            .id_salt("names")
            .max_height(list_height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for name in names.iter().filter(|n| {
                    needle.is_empty()
                        || n.shown.to_lowercase().contains(&needle)
                        || n.variants
                            .iter()
                            .any(|(s, _)| s.to_lowercase().contains(&needle))
                }) {
                    let key = name.shown.to_lowercase();
                    ui.horizontal(|ui| {
                        let mut ticked = self.ticked.contains(&key);
                        if ui.checkbox(&mut ticked, &name.shown).changed() {
                            if ticked {
                                if self.ticked.is_empty() {
                                    self.new_name = name.shown.clone();
                                }
                                self.ticked.insert(key.clone());
                            } else {
                                self.ticked.remove(&key);
                            }
                        }
                        ui.label(RichText::new(name.files.to_string()).weak());
                        if !name.variants.is_empty() {
                            let also: Vec<String> = name
                                .variants
                                .iter()
                                .map(|(s, n)| format!("\"{s}\" ({n})"))
                                .collect();
                            ui.label(
                                RichText::new(format!("also {}", also.join(", ")))
                                    .weak()
                                    .italics(),
                            );
                        }
                    });
                }
            });

        ui.separator();
        let chosen: Vec<usize> = names
            .iter()
            .enumerate()
            .filter(|(_, n)| self.ticked.contains(&n.shown.to_lowercase()))
            .map(|(i, _)| i)
            .collect();
        ui.horizontal(|ui| {
            if chosen.is_empty() {
                ui.label(RichText::new(format!("Tick a {noun} to rename or remove it.")).weak());
                return;
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.new_name)
                    .hint_text("New name")
                    .desired_width(180.0),
            );
            let new_name = self.new_name.trim().replace(';', "");
            let verb = if chosen.len() > 1 { "Merge" } else { "Rename" };
            if ui
                .add_enabled(ready && !new_name.is_empty(), egui::Button::new(verb))
                .on_hover_text(if chosen.len() > 1 {
                    format!(
                        "Replace the {} ticked {noun}s with this one in every file",
                        chosen.len()
                    )
                } else {
                    format!("Rename this {noun} in every file")
                })
                .clicked()
            {
                action = Some(Rename {
                    field: self.field,
                    from: spellings(&names, &chosen),
                    to: Some(new_name),
                });
            }
            if ui
                .add_enabled(ready, egui::Button::new("Remove"))
                .on_hover_text(format!("Remove the ticked {noun}s from every file"))
                .clicked()
            {
                action = Some(Rename {
                    field: self.field,
                    from: spellings(&names, &chosen),
                    to: None,
                });
            }
        });
        if action.is_some() {
            self.ticked.clear();
            self.new_name.clear();
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tagged(tags: &[&str]) -> Metadata {
        Metadata {
            tags: tags.iter().map(|t| t.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn counts_spellings_together_and_finds_duplicates() {
        let files = [
            tagged(&["White hair", "Smug"]),
            tagged(&["White hair"]),
            tagged(&["white hair", "POV"]),
            tagged(&["white_hair"]),
        ];
        let metas: Vec<&Metadata> = files.iter().collect();
        let names = count(&metas, ListField::Tags);
        assert_eq!(names[0].shown, "White hair");
        assert_eq!(names[0].files, 3);
        assert_eq!(names[0].variants, [("white hair".to_string(), 1)]);

        let groups = duplicates(&names);
        assert_eq!(groups.len(), 1);
        let mut all = spellings(&names, &groups[0]);
        all.sort();
        assert_eq!(all, ["White hair", "white hair", "white_hair"]);
    }

    #[test]
    fn punctuation_and_typos_make_duplicates() {
        let files = [
            tagged(&["NieR:Automata", "Konata Izumi"]),
            tagged(&["NieR:Automata", "Nier Automata"]),
            tagged(&["Konata Izmui", "Season 1", "Season 2"]),
        ];
        let metas: Vec<&Metadata> = files.iter().collect();
        let names = count(&metas, ListField::Tags);
        let groups: Vec<Vec<String>> = duplicates(&names)
            .iter()
            .map(|g| {
                let mut all = spellings(&names, g);
                all.sort();
                all
            })
            .collect();
        assert_eq!(
            groups,
            [
                vec!["NieR:Automata", "Nier Automata"],
                vec!["Konata Izmui", "Konata Izumi"],
            ]
        );
    }

    #[test]
    fn distinct_names_are_not_duplicates() {
        let files = [tagged(&["Smug", "POV", "Blue hair"])];
        let metas: Vec<&Metadata> = files.iter().collect();
        assert!(duplicates(&count(&metas, ListField::Tags)).is_empty());
    }
}
