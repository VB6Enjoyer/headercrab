//! Tag sets: your own lists of tags, in groups, shown as a palette to add or
//! remove a tag on the selected files with one click, and to sort their tags
//! in the set's order. A set can be tied to folders, so opening one of them
//! switches to it. Saved as text (see [`to_text`]), which is also what "Edit
//! as text" shows.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use eframe::egui::{self, Align, Color32, CornerRadius, Layout, RichText, Sense, Stroke, Vec2};
use headercrab_core::ListSummary;

use crate::suggest::Vocabulary;
use crate::widgets::{self, Coverage};

/// The group header that marks where tags that aren't in the set go.
const OTHER_TAGS: &str = "(other tags)";
const LABEL_WIDTH: f32 = 120.0;
const TEXT_HELP: &str = "\
# HeaderCrab tag sets.
# [Name] starts a set. \"folder: D:\\Pictures\\Nature\" picks the set when that folder
# (or one inside it) is opened. \"== Name\" starts a group of tags, and
# \"== (other tags)\" marks where tags that aren't in the set go when sorting.
# Every other line is a tag. A color such as #e5534b after a group or tag
# colors it. Lines starting with # are ignored.
";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Group {
    pub name: String,
    pub tags: Vec<String>,
    /// The color of the group's tags (each can have its own instead).
    pub color: Option<Color32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TagSet {
    pub name: String,
    /// Opening one of these folders, or a folder inside one, picks this set.
    pub folders: Vec<PathBuf>,
    pub groups: Vec<Group>,
    /// Where tags that aren't in the set go when sorting: before the group
    /// at this index (so 0 is first, `groups.len()` last).
    pub others_at: usize,
    /// Tags with their own color, by lowercase name.
    pub colors: HashMap<String, Color32>,
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// A tag as it can be stored: Windows separates tags with `;`.
fn clean(tag: &str) -> String {
    tag.replace(';', "").trim().to_string()
}

impl TagSet {
    fn new(name: &str) -> Self {
        TagSet {
            name: name.to_string(),
            folders: Vec::new(),
            groups: vec![Group {
                name: "Tags".into(),
                ..Default::default()
            }],
            others_at: 0,
            colors: HashMap::new(),
        }
    }

    /// A tag's own color, or its group's.
    pub fn color_of(&self, tag: &str) -> Option<Color32> {
        if let Some(color) = self.colors.get(&tag.to_lowercase()) {
            return Some(*color);
        }
        let (g, _) = self.find(tag)?;
        self.groups[g].color
    }

    fn set_tag_color(&mut self, tag: &str, color: Option<Color32>) {
        match color {
            Some(color) => self.colors.insert(tag.to_lowercase(), color),
            None => self.colors.remove(&tag.to_lowercase()),
        };
    }

    /// Every tag in the set's order, and how many of them come before the
    /// place of the tags that aren't in the set.
    pub fn order(&self) -> (Vec<String>, usize) {
        let at = self.others_at.min(self.groups.len());
        let before = self.groups[..at].iter().map(|g| g.tags.len()).sum();
        let tags = self.groups.iter().flat_map(|g| g.tags.iter().cloned());
        (tags.collect(), before)
    }

    pub fn is_empty(&self) -> bool {
        self.groups.iter().all(|g| g.tags.is_empty())
    }

    fn find(&self, tag: &str) -> Option<(usize, usize)> {
        self.groups.iter().enumerate().find_map(|(g, group)| {
            let i = group.tags.iter().position(|t| same(t, tag))?;
            Some((g, i))
        })
    }

    pub fn contains(&self, tag: &str) -> bool {
        self.find(tag).is_some()
    }

    /// Puts `tag` into a group at `index` (or at its end), taking it out of
    /// wherever it was in the set. Within one group, a tag moved to a later
    /// place lands after the tag that was there, as when dragging.
    fn place(&mut self, tag: &str, group: usize, index: usize) {
        let tag = clean(tag);
        if tag.is_empty() || group >= self.groups.len() {
            return;
        }
        if let Some((g, i)) = self.find(&tag) {
            self.groups[g].tags.remove(i);
        }
        let tags = &mut self.groups[group].tags;
        tags.insert(index.min(tags.len()), tag);
    }

    fn remove(&mut self, tag: &str) {
        if let Some((g, i)) = self.find(tag) {
            self.groups[g].tags.remove(i);
        }
        self.colors.remove(&tag.to_lowercase());
    }

    fn remove_group(&mut self, group: usize) {
        self.groups.remove(group);
        if self.others_at > group {
            self.others_at -= 1;
        }
    }

    /// Swaps a group with the next one, keeping the other tags' place
    /// between the same groups.
    fn swap_groups(&mut self, group: usize) {
        if group + 1 < self.groups.len() {
            self.groups.swap(group, group + 1);
        }
    }

    /// How closely the set is tied to `folder`: the length of the longest
    /// linked folder that holds it, if any.
    fn closeness(&self, folder: &Path) -> Option<usize> {
        self.folders
            .iter()
            .filter(|f| holds(f, folder))
            .map(|f| f.components().count())
            .max()
    }
}

/// Whether `inner` is `outer` or a folder inside it (ignoring case, as on
/// Windows).
fn holds(outer: &Path, inner: &Path) -> bool {
    let parts = |p: &Path| -> Vec<String> {
        p.components()
            .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
            .collect()
    };
    let (outer, inner) = (parts(outer), parts(inner));
    !outer.is_empty() && inner.starts_with(&outer)
}

/// The sets as text, as saved and as "Edit as text" shows them.
pub fn to_text(sets: &[TagSet]) -> String {
    let mut out = String::from(TEXT_HELP);
    for set in sets {
        out.push_str(&format!("\n[{}]\n", set.name));
        for folder in &set.folders {
            out.push_str(&format!("folder: {}\n", folder.display()));
        }
        for (i, group) in set.groups.iter().enumerate() {
            if i == set.others_at {
                out.push_str(&format!("== {OTHER_TAGS}\n"));
            }
            out.push_str(&with_color(&format!("== {}", group.name), group.color));
            for tag in &group.tags {
                out.push_str(&with_color(
                    tag,
                    set.colors.get(&tag.to_lowercase()).copied(),
                ));
            }
        }
        if set.others_at >= set.groups.len() {
            out.push_str(&format!("== {OTHER_TAGS}\n"));
        }
    }
    out
}

/// Reads sets written as [`to_text`] writes them. Anything that isn't a set,
/// folder or group line is a tag; a tag already in the set is skipped.
pub fn parse(text: &str) -> Vec<TagSet> {
    let mut sets: Vec<TagSet> = Vec::new();
    // Whether the next tag starts a new, unnamed group (after the other
    // tags' marker, or before any group).
    let mut new_group = true;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            let name = name.trim();
            let mut set = TagSet::new(if name.is_empty() { "Tags" } else { name });
            set.groups.clear();
            sets.push(set);
            new_group = true;
            continue;
        }
        if sets.is_empty() {
            let mut set = TagSet::new("Tags");
            set.groups.clear();
            sets.push(set);
        }
        let set = sets.last_mut().expect("a set was just added");
        let folder = line
            .get(..7)
            .filter(|key| key.eq_ignore_ascii_case("folder:"))
            .map(|_| line[7..].trim());
        if let Some(folder) = folder {
            if !folder.is_empty() {
                set.folders.push(PathBuf::from(folder));
            }
            continue;
        }
        if let Some(header) = line.strip_prefix("==") {
            let (name, color) = split_color(header.trim());
            if same(name, OTHER_TAGS) {
                set.others_at = set.groups.len();
                new_group = true;
            } else {
                set.groups.push(Group {
                    name: name.to_string(),
                    tags: Vec::new(),
                    color,
                });
                new_group = false;
            }
            continue;
        }
        let (text, color) = split_color(line);
        let tag = clean(text);
        if tag.is_empty() || set.contains(&tag) {
            continue;
        }
        if let Some(color) = color {
            set.colors.insert(tag.to_lowercase(), color);
        }
        if new_group || set.groups.is_empty() {
            set.groups.push(Group::default());
            new_group = false;
        }
        set.groups
            .last_mut()
            .expect("a group exists")
            .tags
            .push(tag);
    }
    sets
}

/// A line with a color after it, if it has one.
fn with_color(text: &str, color: Option<Color32>) -> String {
    match color {
        Some(c) => format!(
            "{}  #{:02x}{:02x}{:02x}\n",
            text.trim_end(),
            c.r(),
            c.g(),
            c.b()
        ),
        None => format!("{}\n", text.trim_end()),
    }
}

/// Splits a color such as `#e5534b` off the end of a line.
fn split_color(line: &str) -> (&str, Option<Color32>) {
    let (rest, last) = match line.rsplit_once(char::is_whitespace) {
        Some((rest, last)) => (rest.trim_end(), last),
        None => ("", line),
    };
    let color = last
        .strip_prefix('#')
        .filter(|hex| hex.len() == 6)
        .and_then(|hex| u32::from_str_radix(hex, 16).ok())
        .map(|rgb| Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8));
    match color {
        Some(color) => (rest, Some(color)),
        None => (line, None),
    }
}

/// The colors offered in the menus. "Edit as text" takes any other.
const PALETTE: [(&str, Color32); 12] = [
    ("Red", Color32::from_rgb(0xe5, 0x53, 0x4b)),
    ("Orange", Color32::from_rgb(0xf0, 0x88, 0x3e)),
    ("Yellow", Color32::from_rgb(0xe3, 0xb3, 0x41)),
    ("Lime", Color32::from_rgb(0xa5, 0xd6, 0x3f)),
    ("Green", Color32::from_rgb(0x57, 0xab, 0x5a)),
    ("Teal", Color32::from_rgb(0x39, 0xc5, 0xbb)),
    ("Blue", Color32::from_rgb(0x53, 0x9b, 0xf5)),
    ("Indigo", Color32::from_rgb(0x6e, 0x7f, 0xf3)),
    ("Purple", Color32::from_rgb(0xb0, 0x83, 0xf0)),
    ("Pink", Color32::from_rgb(0xe2, 0x75, 0xad)),
    ("Brown", Color32::from_rgb(0xa0, 0x78, 0x5a)),
    ("Gray", Color32::from_rgb(0x8b, 0x94, 0x9e)),
];

/// Swatches to pick a color from. Returns the choice: `Some(None)` for
/// `none_label`.
fn color_menu(
    ui: &mut egui::Ui,
    current: Option<Color32>,
    none_label: &str,
) -> Option<Option<Color32>> {
    let mut chosen = None;
    egui::Grid::new("colors")
        .spacing(Vec2::splat(4.0))
        .show(ui, |ui| {
            for (i, (name, color)) in PALETTE.into_iter().enumerate() {
                let stroke = if current == Some(color) {
                    Stroke::new(2.0, ui.visuals().strong_text_color())
                } else {
                    Stroke::NONE
                };
                let swatch = egui::Button::new("")
                    .fill(color)
                    .stroke(stroke)
                    .min_size(Vec2::splat(22.0));
                if ui.add(swatch).on_hover_text(name).clicked() {
                    chosen = Some(Some(color));
                }
                if i % 6 == 5 {
                    ui.end_row();
                }
            }
        });
    if ui.button(none_label).clicked() {
        chosen = Some(None);
    }
    chosen
}

/// What the panel asks the app to do.
pub enum Action {
    /// Add the tag to every selected file, or remove it if all have it.
    Toggle(String),
    /// Sort the selected files' tags in the set's order.
    Sort,
    /// Make a new set from the tags used in the open folder.
    StartFromFolder,
}

/// A chip being dragged: a tag already in the set (its group and place),
/// or one of the other tags, to add it to the set.
#[derive(Clone)]
struct Drag {
    from: Option<(usize, usize)>,
    tag: String,
}

#[derive(Clone, Copy, PartialEq)]
enum Naming {
    Set(usize),
    Group(usize),
}

struct Rename {
    target: Naming,
    name: String,
    focus: bool,
}

struct TextEditor {
    text: String,
    error: Option<String>,
}

pub struct TagSets {
    pub sets: Vec<TagSet>,
    active: usize,
    /// The panel is showing.
    pub shown: bool,
    /// Sort a file's tags in the set's order whenever tags are added.
    pub keep_sorted: bool,
    /// The box for adding a tag, open in this group of the active set.
    adding: Option<(usize, String)>,
    focus_add: bool,
    rename: Option<Rename>,
    text: Option<TextEditor>,
    confirm_delete: Option<usize>,
}

impl TagSets {
    /// From what [`TagSets::to_storage`] saved.
    pub fn from_storage(text: Option<&str>, active: Option<&str>) -> Self {
        let sets = text.map(parse).unwrap_or_default();
        let active = active
            .and_then(|name| sets.iter().position(|s| s.name == name))
            .unwrap_or(0);
        TagSets {
            sets,
            active,
            shown: true,
            keep_sorted: false,
            adding: None,
            focus_add: false,
            rename: None,
            text: None,
            confirm_delete: None,
        }
    }

    /// The sets as text, and the name of the one showing.
    pub fn to_storage(&self) -> (String, String) {
        let name = self.active().map(|s| s.name.clone()).unwrap_or_default();
        (to_text(&self.sets), name)
    }

    pub fn active(&self) -> Option<&TagSet> {
        self.sets.get(self.active)
    }

    /// A tag's color: from the set showing, or else the first set that
    /// gives it one.
    pub fn color_of(&self, tag: &str) -> Option<Color32> {
        self.active()
            .and_then(|set| set.color_of(tag))
            .or_else(|| self.sets.iter().find_map(|set| set.color_of(tag)))
    }

    /// Shows the set tied most closely to `folder`, if any is.
    pub fn choose_for_folder(&mut self, folder: &Path) {
        let best = self
            .sets
            .iter()
            .enumerate()
            .filter_map(|(i, set)| Some((set.closeness(folder)?, i)))
            .max();
        if let Some((_, i)) = best {
            self.select(i);
        }
    }

    /// Adds a set holding `tags` in one group, and shows it.
    pub fn add_set(&mut self, name: &str, tags: Vec<String>) {
        let mut set = TagSet::new(&self.unique_name(name));
        for tag in tags {
            set.place(&tag, 0, usize::MAX);
        }
        self.sets.push(set);
        self.select(self.sets.len() - 1);
    }

    fn unique_name(&self, base: &str) -> String {
        let taken = |name: &str| self.sets.iter().any(|s| same(&s.name, name));
        if !taken(base) {
            return base.to_string();
        }
        (2..)
            .map(|n| format!("{base} {n}"))
            .find(|name| !taken(name))
            .expect("some number is free")
    }

    fn select(&mut self, index: usize) {
        if self.active != index {
            self.active = index;
            self.adding = None;
        }
    }

    fn new_set(&mut self) {
        self.add_set("New set", Vec::new());
        self.start_rename(Naming::Set(self.active));
    }

    fn start_rename(&mut self, target: Naming) {
        let name = match target {
            Naming::Set(i) => self.sets.get(i).map(|s| s.name.clone()),
            Naming::Group(g) => self
                .active()
                .and_then(|s| s.groups.get(g))
                .map(|g| g.name.clone()),
        };
        if let Some(name) = name {
            self.rename = Some(Rename {
                target,
                name,
                focus: true,
            });
        }
    }

    /// Shows the panel. `selection` is the tags of the selected files
    /// (`None` if none are selected or they're still being read), `folder`
    /// the open folder.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        selection: Option<&ListSummary>,
        folder: Option<&Path>,
        vocab: &Vocabulary,
    ) -> Option<Action> {
        let mut action = None;
        self.active = self.active.min(self.sets.len().saturating_sub(1));
        ui.add_space(4.0);
        self.header(ui, selection, folder, &mut action);
        ui.separator();
        if self.sets.is_empty() {
            ui.label(
                RichText::new(
                    "Tag sets are your own lists of tags, arranged in groups, to add to the \
                     selected files with one click and to keep their tags in your order. Make \
                     one for each kind of picture, such as drawings and nature photos, and tie \
                     each to its folders.",
                )
                .weak(),
            );
            ui.horizontal(|ui| {
                if ui.button("New tag set").clicked() {
                    self.new_set();
                }
                if ui
                    .add_enabled(
                        folder.is_some(),
                        egui::Button::new("Start from this folder's tags"),
                    )
                    .on_hover_text("A set with every tag used in the open folder, most used first")
                    .clicked()
                {
                    action = Some(Action::StartFromFolder);
                }
            });
        } else {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| self.rows(ui, selection, vocab, &mut action));
        }
        self.windows(ui.ctx());
        action
    }

    fn header(
        &mut self,
        ui: &mut egui::Ui,
        selection: Option<&ListSummary>,
        folder: Option<&Path>,
        action: &mut Option<Action>,
    ) {
        ui.horizontal(|ui| {
            for i in 0..self.sets.len() {
                let tab = ui.selectable_label(i == self.active, &self.sets[i].name);
                if tab.clicked() {
                    self.select(i);
                }
                tab.context_menu(|ui| {
                    if ui.button("Rename…").clicked() {
                        self.start_rename(Naming::Set(i));
                    }
                    if ui.button("Delete…").clicked() {
                        self.confirm_delete = Some(i);
                    }
                });
            }
            if ui.small_button("+").on_hover_text("New tag set").clicked() {
                self.new_set();
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.menu_button("Options", |ui| self.options_menu(ui, folder, action));
                let ready = self.active().is_some_and(|s| !s.is_empty());
                let sort = ui
                    .add_enabled(ready && selection.is_some(), egui::Button::new("Sort tags"))
                    .on_hover_text("Put the selected files' tags in this set's order")
                    .on_disabled_hover_text("Select files, and add tags to this set");
                if sort.clicked() {
                    *action = Some(Action::Sort);
                }
                ui.checkbox(&mut self.keep_sorted, "Keep sorted")
                    .on_hover_text("Sort a file's tags in this set's order whenever you add tags");
            });
        });
    }

    fn options_menu(
        &mut self,
        ui: &mut egui::Ui,
        folder: Option<&Path>,
        action: &mut Option<Action>,
    ) {
        if ui.button("Edit as text…").clicked() {
            self.text = Some(TextEditor {
                text: to_text(&self.sets),
                error: None,
            });
        }
        if ui
            .add_enabled(
                folder.is_some(),
                egui::Button::new("New set from this folder's tags"),
            )
            .clicked()
        {
            *action = Some(Action::StartFromFolder);
        }
        let active = self.active;
        let Some(set) = self.sets.get_mut(active) else {
            return;
        };
        ui.separator();
        if let Some(folder) = folder {
            let linked = set.folders.iter().position(|f| same_path(f, folder));
            let mut on = linked.is_some();
            let label = format!("Use for {}", folder_name(folder));
            if ui
                .checkbox(&mut on, label)
                .on_hover_text(format!(
                    "Show this set whenever {} or a folder inside it is opened",
                    folder.display()
                ))
                .changed()
            {
                match linked {
                    Some(i) => {
                        set.folders.remove(i);
                    }
                    None => set.folders.push(folder.to_path_buf()),
                }
            }
        }
        if set.folders.is_empty() {
            ui.label(RichText::new("Not tied to any folder").weak());
        } else {
            ui.label(RichText::new("Shown for:").weak());
            let mut unlink = None;
            for (i, f) in set.folders.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(f.display().to_string());
                    if ui
                        .small_button("×")
                        .on_hover_text("Stop using it here")
                        .clicked()
                    {
                        unlink = Some(i);
                    }
                });
            }
            if let Some(i) = unlink {
                set.folders.remove(i);
            }
        }
        ui.separator();
        if ui.button("Add a group").clicked() {
            set.groups.push(Group {
                name: "New group".into(),
                ..Default::default()
            });
            let g = set.groups.len() - 1;
            self.start_rename(Naming::Group(g));
        }
        if ui.button("Rename set…").clicked() {
            self.start_rename(Naming::Set(active));
        }
        if ui.button("Delete set…").clicked() {
            self.confirm_delete = Some(active);
        }
    }

    fn rows(
        &mut self,
        ui: &mut egui::Ui,
        selection: Option<&ListSummary>,
        vocab: &Vocabulary,
        action: &mut Option<Action>,
    ) {
        let count = self.sets[self.active].groups.len();
        let others_at = self.sets[self.active].others_at.min(count);
        for g in 0..=count {
            if g == others_at {
                self.others_row(ui, selection, action);
            }
            // A group deleted from its menu this frame leaves fewer to draw.
            if g < self.sets[self.active].groups.len() {
                self.group_row(ui, g, selection, vocab, action);
            }
        }
        if count == 0 {
            ui.add_space(4.0);
            if ui.button("Add a group").clicked() {
                self.sets[self.active].groups.push(Group {
                    name: "Tags".into(),
                    ..Default::default()
                });
            }
        }
    }

    fn group_row(
        &mut self,
        ui: &mut egui::Ui,
        g: usize,
        selection: Option<&ListSummary>,
        vocab: &Vocabulary,
        action: &mut Option<Action>,
    ) {
        let set = &self.sets[self.active];
        let group = &set.groups[g];
        let tags = group.tags.clone();
        let title = if group.name.is_empty() {
            "(no name)".to_string()
        } else {
            group.name.clone()
        };
        let names = group_names(set);
        let last = set.groups.len() - 1;
        let group_color = group.color;
        let colors: Vec<Option<Color32>> = tags.iter().map(|t| set.color_of(t)).collect();
        let own_colors: Vec<Option<Color32>> = tags
            .iter()
            .map(|t| set.colors.get(&t.to_lowercase()).copied())
            .collect();

        let mut dropped: Option<(Drag, usize)> = None;
        let mut remove = None;
        let mut move_to = None;
        let mut recolor = None;
        let label = row(
            ui,
            |ui| {
                let mut text = RichText::new(title).strong();
                if let Some(color) = group_color {
                    text = text.color(color);
                }
                ui.add(egui::Label::new(text).truncate().sense(Sense::click()))
                    .on_hover_text("Right-click to rename, color, move or delete this group")
            },
            |ui| {
                for (i, tag) in tags.iter().enumerate() {
                    let coverage = coverage(selection, tag);
                    let chip = widgets::toggle_chip(ui, tag, coverage, colors[i]);
                    if chip.clicked() && coverage.is_some() {
                        *action = Some(Action::Toggle(tag.clone()));
                    }
                    start_drag(
                        ui,
                        &chip,
                        Drag {
                            from: Some((g, i)),
                            tag: tag.clone(),
                        },
                    );
                    if let Some(drag) = drop_on(ui, &chip, Some((g, i))) {
                        dropped = Some((drag, i));
                    }
                    chip.context_menu(|ui| {
                        if ui.button("Remove from this set").clicked() {
                            remove = Some(tag.clone());
                        }
                        ui.menu_button("Move to group", |ui| {
                            for (j, name) in names.iter().enumerate() {
                                if j != g && ui.button(name).clicked() {
                                    move_to = Some((tag.clone(), j));
                                }
                            }
                        });
                        ui.menu_button("Color", |ui| {
                            if let Some(choice) =
                                color_menu(ui, own_colors[i], "Use the group's color")
                            {
                                recolor = Some((tag.clone(), choice));
                            }
                        });
                    });
                }
                self.add_box(ui, g, vocab, &mut dropped, tags.len());
            },
        );
        label.context_menu(|ui| {
            if ui.button("Rename…").clicked() {
                self.start_rename(Naming::Group(g));
            }
            let set = &mut self.sets[self.active];
            ui.menu_button("Color", |ui| {
                if let Some(choice) = color_menu(ui, group_color, "No color") {
                    set.groups[g].color = choice;
                }
            });
            if ui
                .add_enabled(g > 0, egui::Button::new("Move up"))
                .clicked()
            {
                set.swap_groups(g - 1);
            }
            if ui
                .add_enabled(g < last, egui::Button::new("Move down"))
                .clicked()
            {
                set.swap_groups(g);
            }
            if ui.button("Add a group below").clicked() {
                set.groups.insert(
                    g + 1,
                    Group {
                        name: "New group".into(),
                        ..Default::default()
                    },
                );
                if set.others_at > g {
                    set.others_at += 1;
                }
                self.start_rename(Naming::Group(g + 1));
            }
            let set = &mut self.sets[self.active];
            let delete = if set.groups[g].tags.is_empty() {
                "Delete group".to_string()
            } else {
                format!("Delete group and its {} tags", set.groups[g].tags.len())
            };
            if ui.button(delete).clicked() {
                set.remove_group(g);
                self.adding = None;
            }
        });

        let set = &mut self.sets[self.active];
        if let Some((drag, index)) = dropped {
            set.place(&drag.tag, g, index);
        }
        if let Some(tag) = remove {
            set.remove(&tag);
        }
        if let Some((tag, j)) = move_to {
            set.place(&tag, j, usize::MAX);
        }
        if let Some((tag, color)) = recolor {
            set.set_tag_color(&tag, color);
        }
    }

    /// The "+" at the end of a group, which opens a box to add a tag (and
    /// takes chips dropped on it), or the box itself.
    fn add_box(
        &mut self,
        ui: &mut egui::Ui,
        g: usize,
        vocab: &Vocabulary,
        dropped: &mut Option<(Drag, usize)>,
        end: usize,
    ) {
        let open = matches!(&self.adding, Some((open, _)) if *open == g);
        if !open {
            let plus = ui
                .small_button("+")
                .on_hover_text("Add a tag to this group");
            if plus.clicked() {
                self.adding = Some((g, String::new()));
                self.focus_add = true;
            }
            if let Some(drag) = drop_on(ui, &plus, None) {
                *dropped = Some((drag, end));
            }
            return;
        }
        let Some((_, text)) = self.adding.as_mut() else {
            return;
        };
        let id = egui::Id::unique(("tag set add", g));
        let (response, accepted) = widgets::completing_input(ui, id, text, "New tag", vocab, 150.0);
        if std::mem::take(&mut self.focus_add) {
            response.request_focus();
        }
        let enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if accepted || enter {
            let tag = clean(text);
            text.clear();
            if !tag.is_empty() {
                self.sets[self.active].place(&tag, g, usize::MAX);
            }
            response.request_focus();
        } else if response.lost_focus() {
            self.adding = None;
        }
    }

    /// The selected files' tags that aren't in the set. The row's place is
    /// where they go when sorting.
    fn others_row(
        &mut self,
        ui: &mut egui::Ui,
        selection: Option<&ListSummary>,
        action: &mut Option<Action>,
    ) {
        let set = &self.sets[self.active];
        let others: Vec<(String, Coverage)> = selection
            .map(|s| {
                let all = s.common.iter().map(|t| (t.clone(), Coverage::All));
                let part = s.partial.iter().map(|t| (t.clone(), Coverage::Part));
                all.chain(part).filter(|(t, _)| !set.contains(t)).collect()
            })
            .unwrap_or_default();
        let names = group_names(set);
        let (at, count) = (set.others_at.min(set.groups.len()), set.groups.len());
        let colors: Vec<Option<Color32>> = others.iter().map(|(t, _)| self.color_of(t)).collect();

        let mut add_to = None;
        let label = row(
            ui,
            |ui| {
                ui.add(
                    egui::Label::new(RichText::new("Other tags").italics().weak())
                        .sense(Sense::click()),
                )
                .on_hover_text(
                    "Tags on the selected files that aren't in this set. When sorting, they go \
                     where this row is: right-click to move it. Drag one onto a group to add it \
                     to the set.",
                )
            },
            |ui| {
                if selection.is_none() {
                    ui.label(RichText::new("Select files to see their other tags.").weak());
                } else if others.is_empty() {
                    ui.label(RichText::new("None on the selected files.").weak());
                }
                for ((tag, coverage), color) in others.iter().zip(&colors) {
                    let chip = widgets::toggle_chip(ui, tag, Some(*coverage), *color);
                    if chip.clicked() {
                        *action = Some(Action::Toggle(tag.clone()));
                    }
                    start_drag(
                        ui,
                        &chip,
                        Drag {
                            from: None,
                            tag: tag.clone(),
                        },
                    );
                    chip.context_menu(|ui| {
                        ui.label(RichText::new("Add to group").weak());
                        for (j, name) in names.iter().enumerate() {
                            if ui.button(name).clicked() {
                                add_to = Some((tag.clone(), j));
                            }
                        }
                    });
                }
            },
        );
        label.context_menu(|ui| {
            let set = &mut self.sets[self.active];
            if ui
                .add_enabled(at > 0, egui::Button::new("Move up"))
                .clicked()
            {
                set.others_at = at - 1;
            }
            if ui
                .add_enabled(at < count, egui::Button::new("Move down"))
                .clicked()
            {
                set.others_at = at + 1;
            }
        });
        if let Some((tag, j)) = add_to {
            self.sets[self.active].place(&tag, j, usize::MAX);
        }
    }

    /// The rename box, the delete confirmation and the text editor.
    fn windows(&mut self, ctx: &egui::Context) {
        self.rename_window(ctx);

        if let Some(i) = self.confirm_delete {
            let Some(set) = self.sets.get(i) else {
                self.confirm_delete = None;
                return;
            };
            let name = set.name.clone();
            let tags: usize = set.groups.iter().map(|g| g.tags.len()).sum();
            let mut choice = None;
            egui::Modal::new(egui::Id::unique("delete tag set")).show(ctx, |ui| {
                ui.label(RichText::new(format!("Delete the tag set \"{name}\"?")).strong());
                ui.label(format!(
                    "Its {tags} tag{} are taken off the list. Files keep their tags.",
                    if tags == 1 { "" } else { "s" }
                ));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Delete").clicked() {
                        choice = Some(true);
                    }
                    if ui.button("Cancel").clicked()
                        || ui.input(|i| i.key_pressed(egui::Key::Escape))
                    {
                        choice = Some(false);
                    }
                });
            });
            match choice {
                Some(true) => {
                    self.sets.remove(i);
                    self.confirm_delete = None;
                    self.adding = None;
                    if self.active > i || self.active >= self.sets.len() {
                        self.active = self.active.saturating_sub(1);
                    }
                }
                Some(false) => self.confirm_delete = None,
                None => {}
            }
        }

        let mut close = false;
        let mut apply = None;
        if let Some(editor) = &mut self.text {
            let mut open = true;
            egui::Window::new("Tag sets as text")
                .open(&mut open)
                .default_size([460.0, 520.0])
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.label(
                        RichText::new(
                            "Edit, reorder or paste whole sets here. Copy everything to keep a \
                             backup or to move your sets to another computer.",
                        )
                        .weak(),
                    );
                    if let Some(err) = &editor.error {
                        ui.colored_label(ui.visuals().error_fg_color, err);
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Apply").clicked() {
                            apply = Some(editor.text.clone());
                        }
                        if ui.button("Cancel").clicked() {
                            close = true;
                        }
                    });
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut editor.text)
                                    .code_editor()
                                    .desired_width(f32::INFINITY)
                                    .desired_rows(24),
                            );
                        });
                });
            close |= !open;
        }
        if let Some(text) = apply {
            let sets = parse(&text);
            if sets.is_empty()
                && text
                    .lines()
                    .any(|l| !l.trim().is_empty() && !l.trim().starts_with('#'))
            {
                if let Some(editor) = &mut self.text {
                    editor.error = Some("Couldn't find any set in the text.".into());
                }
            } else {
                let name = self.active().map(|s| s.name.clone());
                self.active = name
                    .and_then(|n| sets.iter().position(|s| s.name == n))
                    .unwrap_or(0);
                self.sets = sets;
                self.adding = None;
                close = true;
            }
        }
        if close {
            self.text = None;
        }
    }

    fn rename_window(&mut self, ctx: &egui::Context) {
        let Some(rename) = &mut self.rename else {
            return;
        };
        let what = match rename.target {
            Naming::Set(_) => "Tag set name",
            Naming::Group(_) => "Group name",
        };
        let mut done = None;
        egui::Modal::new(egui::Id::unique("rename in tag sets")).show(ctx, |ui| {
            ui.label(RichText::new(what).strong());
            let edit = ui.add(egui::TextEdit::singleline(&mut rename.name).desired_width(240.0));
            if std::mem::take(&mut rename.focus) {
                edit.request_focus();
            }
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.horizontal(|ui| {
                if ui.button("OK").clicked() || enter {
                    done = Some(true);
                }
                if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    done = Some(false);
                }
            });
        });
        match done {
            Some(true) => {
                let name = rename.name.trim().to_string();
                match rename.target {
                    Naming::Set(i) if !name.is_empty() => {
                        if let Some(set) = self.sets.get_mut(i) {
                            set.name = name;
                        }
                    }
                    Naming::Group(g) => {
                        if let Some(group) = self
                            .sets
                            .get_mut(self.active)
                            .and_then(|s| s.groups.get_mut(g))
                        {
                            group.name = name;
                        }
                    }
                    Naming::Set(_) => {}
                }
                self.rename = None;
            }
            Some(false) => self.rename = None,
            None => {}
        }
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    holds(a, b) && holds(b, a)
}

fn folder_name(folder: &Path) -> String {
    folder
        .file_name()
        .map(|n| format!("\"{}\"", n.to_string_lossy()))
        .unwrap_or_else(|| folder.display().to_string())
}

fn group_names(set: &TagSet) -> Vec<String> {
    set.groups
        .iter()
        .map(|g| {
            if g.name.is_empty() {
                "(no name)".to_string()
            } else {
                g.name.clone()
            }
        })
        .collect()
}

fn coverage(selection: Option<&ListSummary>, tag: &str) -> Option<Coverage> {
    let s = selection?;
    Some(if s.common.iter().any(|t| same(t, tag)) {
        Coverage::All
    } else if s.partial.iter().any(|t| same(t, tag)) {
        Coverage::Part
    } else {
        Coverage::Absent
    })
}

/// One row of the panel: a label column, then chips that wrap. Returns the
/// label's response.
fn row(
    ui: &mut egui::Ui,
    label: impl FnOnce(&mut egui::Ui) -> egui::Response,
    chips: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    let mut label_response = None;
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(LABEL_WIDTH, 22.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.set_width(LABEL_WIDTH);
                label_response = Some(label(ui));
            },
        );
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
            chips(ui);
        });
    });
    ui.add_space(2.0);
    label_response.expect("the label was drawn")
}

/// Lets a chip be dragged, showing its name under the pointer.
fn start_drag(ui: &egui::Ui, response: &egui::Response, drag: Drag) {
    if !response.dragged() {
        return;
    }
    let tag = drag.tag.clone();
    response.dnd_set_drag_payload(drag);
    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    if let Some(pos) = ui.ctx().pointer_interact_pos() {
        let layer = egui::LayerId::new(egui::Order::Tooltip, response.id);
        let painter = ui.ctx().layer_painter(layer);
        let galley = painter.layout_no_wrap(
            tag,
            egui::TextStyle::Body.resolve(ui.style()),
            ui.visuals().strong_text_color(),
        );
        let rect = egui::Rect::from_center_size(pos, galley.size()).expand2(Vec2::new(6.0, 2.0));
        painter.rect_filled(rect, CornerRadius::same(6), ui.visuals().selection.bg_fill);
        painter.galley(rect.min + Vec2::new(6.0, 2.0), galley, Color32::WHITE);
    }
}

/// Shows where a dragged chip would land on this one (`here`: its group and
/// place; `None` for the end of a group), and returns it when dropped.
fn drop_on(ui: &egui::Ui, response: &egui::Response, here: Option<(usize, usize)>) -> Option<Drag> {
    let drag = response.dnd_hover_payload::<Drag>()?;
    if drag.from.is_some() && drag.from == here {
        return None;
    }
    // Moving right within a group lands after this chip; otherwise before.
    let after = matches!((drag.from, here), (Some((fg, fi)), Some((g, i))) if fg == g && fi < i);
    let x = if after || here.is_none() {
        response.rect.right() + 2.0
    } else {
        response.rect.left() - 2.0
    };
    ui.painter().vline(
        x,
        response.rect.y_range(),
        Stroke::new(2.0, ui.visuals().selection.stroke.color),
    );
    let drag = response.dnd_release_payload::<Drag>()?;
    Some((*drag).clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    fn anime() -> TagSet {
        TagSet {
            name: "Anime".into(),
            folders: vec![PathBuf::from(r"D:\Pictures\Fanart")],
            groups: vec![
                Group {
                    name: "Hair".into(),
                    tags: strings(&["White hair", "Blue hair"]),
                    color: Some(Color32::from_rgb(0xe3, 0xb3, 0x41)),
                },
                Group {
                    name: "Clothes".into(),
                    tags: strings(&["Blindfold", "Black dress"]),
                    color: None,
                },
            ],
            others_at: 0,
            colors: HashMap::from([("blindfold".to_string(), Color32::from_rgb(1, 2, 255))]),
        }
    }

    #[test]
    fn text_round_trips() {
        let mut nature = TagSet::new("Nature");
        nature.groups[0].tags = strings(&["Mountain", "Lake"]);
        nature.others_at = 1;
        let sets = vec![anime(), nature];
        let text = to_text(&sets);
        assert!(text.contains(
            "[Anime]\nfolder: D:\\Pictures\\Fanart\n== (other tags)\n== Hair  #e3b341\n"
        ));
        assert!(text.contains("\nBlindfold  #0102ff\n"));
        assert_eq!(parse(&text), sets);
    }

    #[test]
    fn reads_loose_text() {
        let sets = parse(
            "Mountain\n  lake ; \nMOUNTAIN\n\n[Anime]\n== (other tags)\n2B\n== Hair\nWhite hair\n",
        );
        assert_eq!(sets.len(), 2);
        // Tags before any set or group go to an unnamed group; repeats are dropped.
        assert_eq!(sets[0].name, "Tags");
        assert_eq!(sets[0].groups[0].tags, strings(&["Mountain", "lake"]));
        // Without the marker, other tags go first.
        assert_eq!(sets[0].others_at, 0);
        // Tags right after the marker start an unnamed group after it.
        assert_eq!(sets[1].others_at, 0);
        assert_eq!(sets[1].groups[0].name, "");
        assert_eq!(sets[1].groups[0].tags, strings(&["2B"]));
        assert_eq!(sets[1].groups[1].name, "Hair");
    }

    #[test]
    fn order_and_moving_tags() {
        let mut set = anime();
        set.others_at = 1;
        assert_eq!(
            set.order(),
            (
                strings(&["White hair", "Blue hair", "Blindfold", "Black dress"]),
                2
            )
        );
        // Dragging right within a group lands after the target, as in the editor.
        set.place("White hair", 0, 1);
        assert_eq!(set.groups[0].tags, strings(&["Blue hair", "White hair"]));
        // Into another group, before the target; adding a new tag appends.
        set.place("white hair", 1, 0);
        set.place("Smug;", 1, usize::MAX);
        assert_eq!(
            set.groups[1].tags,
            strings(&["white hair", "Blindfold", "Black dress", "Smug"])
        );
        assert_eq!(set.groups[0].tags, strings(&["Blue hair"]));

        set.remove_group(0);
        assert_eq!(set.others_at, 0);
    }

    #[test]
    fn colors_come_from_the_tag_or_its_group() {
        let sets =
            parse("[Art]\n== Hair  #e3b341\nWhite hair\nBlue hair #539BF5\nC#\n== #ff0000\nRed\n");
        let set = &sets[0];
        let yellow = Color32::from_rgb(0xe3, 0xb3, 0x41);
        assert_eq!(set.groups[0].name, "Hair");
        assert_eq!(set.color_of("white HAIR"), Some(yellow));
        assert_eq!(
            set.color_of("Blue hair"),
            Some(Color32::from_rgb(0x53, 0x9b, 0xf5))
        );
        // Not a color: part of the name.
        assert!(set.contains("C#"));
        assert_eq!(set.color_of("C#"), Some(yellow));
        // A group with a color and no name.
        assert_eq!(set.groups[1].name, "");
        assert_eq!(set.color_of("Red"), Some(Color32::from_rgb(0xff, 0, 0)));
        assert_eq!(set.color_of("Smug"), None);
    }

    /// A folder in this system's style: `D:\a\b` on Windows, `/a/b` elsewhere.
    fn folder(parts: &[&str]) -> PathBuf {
        let root = if cfg!(windows) { r"D:\" } else { "/" };
        parts
            .iter()
            .fold(PathBuf::from(root), |path, part| path.join(part))
    }

    #[test]
    fn picks_the_closest_folder() {
        let mut sets = TagSets::from_storage(None, None);
        let mut anime = anime();
        anime.folders = vec![folder(&["Pictures", "Fanart"])];
        sets.sets.push(anime);
        let mut pixiv = TagSet::new("Pixiv");
        pixiv.folders.push(folder(&["Pictures", "Fanart", "Pixiv"]));
        sets.sets.push(pixiv);
        sets.choose_for_folder(&folder(&["pictures", "fanart", "pixiv", "2026"]));
        assert_eq!(sets.active().unwrap().name, "Pixiv");
        sets.choose_for_folder(&folder(&["Pictures", "Fanart", "Other"]));
        assert_eq!(sets.active().unwrap().name, "Anime");
        // No set for this folder: keep the one showing.
        sets.choose_for_folder(&folder(&["Pictures", "Nature"]));
        assert_eq!(sets.active().unwrap().name, "Anime");
    }
}
