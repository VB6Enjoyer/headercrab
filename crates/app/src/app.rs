//! The main window: file list, preview and metadata editor.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::{
    self, Align, Align2, Color32, FontId, Id, Key, Layout, Modifiers, RichText, Sense,
    TextureHandle, TextureOptions, Vec2, ViewportCommand,
};
use headercrab_core::{
    Field, ListField, ListSummary, MediaKind, Metadata, MetadataPatch, Query, Shared, Summary,
    WriteOptions,
};

use crate::crash;
use crate::explorer_menu;
use crate::file_ops;
use crate::history::{Change, History};
use crate::icon;

use crate::images::ImageLoader;
use crate::library::Library;
use crate::platform;
use crate::preview::PreviewView;
use crate::scan::{self, FileEntry};
use crate::sorting::{self, Sort, SortBy};
use crate::suggest::Vocabulary;
use crate::tag_sets::{self, TagSets};
use crate::tags::{Rename, TagManager};
use crate::updates;
use crate::widgets::{self, ListEdit};
use crate::worker::{MetadataWorker, Response};

/// Neighbours (each side) decoded ahead of time, and kept in memory.
const PRELOAD_AROUND: usize = 2;
const KEEP_AROUND: usize = 4;
const ROW_HEIGHT: f32 = 22.0;
const STATUS_TIMEOUT: Duration = Duration::from_secs(6);
const FILTER_HELP: &str = "Every term must match:\n\
    word or \"some words\": anywhere (name, title, tags…)\n\
    tag:smug, tag:\"blue hair\", tag:blue*: has that tag\n\
    author:name, title:text, subject:text, comment:text, name:text\n\
    rating:4, rating>=4, rating<3\n\
    is:untagged, is:unrated, no:authors, has:comment\n\
    type:jpg, type:mp4\n\
    -term: leave out files that match";
/// Keys 0-5 set the rating (with Alt, also while typing).
const RATING_KEYS: [Key; 6] = [
    Key::Num0,
    Key::Num1,
    Key::Num2,
    Key::Num3,
    Key::Num4,
    Key::Num5,
];

enum Source {
    Nothing,
    Folder(PathBuf),
    Files,
}

enum OpenRequest {
    Folder(PathBuf),
    Files(Vec<PathBuf>),
}

/// Something waiting on the user's answer about unsaved changes.
enum Pending {
    Close,
    Open(OpenRequest),
}

enum UnsavedChoice {
    Save,
    Discard,
    Cancel,
}

struct Preview {
    texture: TextureHandle,
    original_size: [u32; 2],
    file_size: u64,
}

#[derive(Default)]
struct EditorBuffers {
    title: String,
    subject: String,
    comment: String,
    tag_input: String,
    author_input: String,
}

struct Settings {
    preview_left: bool,
    keep_date: bool,
    recursive: bool,
    /// Folders files were last moved to, newest first.
    recent_moves: Vec<PathBuf>,
    /// Ask GitHub for a newer version at startup (at most once a day).
    check_updates: bool,
    /// When that was last done, in seconds since 1970.
    last_update_check: u64,
    last_folder: Option<PathBuf>,
}

/// The Rename dialog: one file, or several by a pattern.
struct RenameDialog {
    /// In the list's order.
    paths: Vec<PathBuf>,
    text: String,
    start: u64,
    /// Focus the text box (first frame only).
    focus: bool,
}

/// Metadata copied with Ctrl+C, to paste onto other files.
struct Copied {
    /// The file it came from, for messages.
    from: String,
    metadata: Metadata,
}

struct Status {
    text: String,
    error: bool,
    at: Instant,
}

pub struct HeaderCrabApp {
    meta: MetadataWorker,
    images: ImageLoader,
    settings: Settings,

    source: Source,
    files: Vec<FileEntry>,
    known: HashSet<PathBuf>,
    filter: String,
    sort: Sort,
    /// Indices into `files` in sorted order, filtered or not.
    order: Vec<usize>,
    /// Indices into `files` that pass the filter, in display order.
    view: Vec<usize>,
    selected: BTreeSet<usize>,
    anchor: Option<usize>,
    /// The file shown in the preview.
    focus: Option<usize>,
    scroll_to_focus: bool,
    visible_rows: Range<usize>,

    /// Metadata as it is on disk.
    saved: HashMap<PathBuf, Metadata>,
    load_errors: HashMap<PathBuf, String>,
    /// Edited, unsaved metadata. Only present while it differs from `saved`.
    drafts: HashMap<PathBuf, Metadata>,
    saving: HashSet<PathBuf>,
    /// Files whose metadata has been asked for and hasn't arrived yet.
    reading: HashSet<PathBuf>,
    /// Files saved since the current batch of saves began, for the status line.
    saved_batch: usize,

    previews: HashMap<PathBuf, Preview>,
    preview_errors: HashMap<PathBuf, String>,
    preview_view: PreviewView,
    preview_for: Option<PathBuf>,
    preview_focus: Option<usize>,

    editor: EditorBuffers,
    editor_for: Vec<PathBuf>,

    history: History,
    clipboard: Option<Copied>,
    tag_vocab: Vocabulary,
    author_vocab: Vocabulary,
    subject_vocab: Vocabulary,
    /// The folder's tags or authors changed; recount them for suggestions.
    vocab_dirty: bool,
    tag_manager: TagManager,
    tag_sets: TagSets,
    library: Library,
    rename: Option<RenameDialog>,
    /// Whether Explorer's menu has "Open with HeaderCrab", checked the
    /// first time Settings opens.
    explorer_menu: Option<explorer_menu::Status>,
    about_open: bool,
    /// An update check under way, and whether the user asked for it.
    update_check: Option<(std::sync::mpsc::Receiver<updates::Outcome>, bool)>,
    /// A newer version on GitHub: (version, its page).
    newer: Option<(String, String)>,
    /// Showing the notice about a crash.
    crash_notice: bool,
    /// The crash happened in this run (not an earlier one).
    crash_this_run: bool,
    /// The crab shown in the About box, loaded when first shown.
    about_icon: Option<TextureHandle>,

    status: Option<Status>,
    pending: Option<Pending>,
    /// Run once every save has finished.
    after_save: Option<Pending>,
    allow_close: bool,
    title_dirty: bool,
}

impl HeaderCrabApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial: Option<PathBuf>) -> Self {
        setup_fonts(&cc.egui_ctx);
        let get = |key: &str| cc.storage.and_then(|s| s.get_string(key));
        let flag = |key: &str, default: bool| get(key).map_or(default, |v| v == "true");
        let settings = Settings {
            preview_left: flag("preview_left", true),
            keep_date: flag("keep_date", false),
            recursive: flag("recursive", false),
            recent_moves: get("recent_moves")
                .map(|s| {
                    s.lines()
                        .filter(|l| !l.is_empty())
                        .map(PathBuf::from)
                        .collect()
                })
                .unwrap_or_default(),
            check_updates: flag("check_updates", false),
            last_update_check: get("last_update_check")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0),
            last_folder: get("last_folder").map(PathBuf::from),
        };
        let mut tag_sets =
            TagSets::from_storage(get("tag_sets").as_deref(), get("tag_set_active").as_deref());
        tag_sets.shown = flag("tag_sets_shown", true);
        tag_sets.keep_sorted = flag("keep_tags_sorted", false);
        let sort = Sort {
            by: get("sort_by")
                .and_then(|key| SortBy::from_key(&key))
                .unwrap_or(SortBy::Name),
            descending: flag("sort_descending", false),
        };

        let mut app = HeaderCrabApp {
            meta: MetadataWorker::start(cc.egui_ctx.clone()),
            images: ImageLoader::start(cc.egui_ctx.clone()),
            settings,
            source: Source::Nothing,
            files: Vec::new(),
            known: HashSet::new(),
            filter: String::new(),
            sort,
            order: Vec::new(),
            view: Vec::new(),
            selected: BTreeSet::new(),
            anchor: None,
            focus: None,
            scroll_to_focus: false,
            visible_rows: 0..0,
            saved: HashMap::new(),
            load_errors: HashMap::new(),
            drafts: HashMap::new(),
            saving: HashSet::new(),
            reading: HashSet::new(),
            saved_batch: 0,
            previews: HashMap::new(),
            preview_errors: HashMap::new(),
            preview_view: PreviewView::default(),
            preview_for: None,
            preview_focus: None,
            editor: EditorBuffers::default(),
            editor_for: Vec::new(),
            history: History::default(),
            clipboard: None,
            tag_vocab: Vocabulary::from_storage(&get("tag_history").unwrap_or_default()),
            author_vocab: Vocabulary::from_storage(&get("author_history").unwrap_or_default()),
            subject_vocab: Vocabulary::from_storage(&get("subject_history").unwrap_or_default()),
            vocab_dirty: false,
            tag_manager: TagManager::default(),
            tag_sets,
            library: Library::start(
                cc.egui_ctx.clone(),
                eframe::storage_dir("HeaderCrab").map(|dir| dir.join("library.sqlite")),
            ),
            rename: None,
            explorer_menu: None,
            about_open: false,
            update_check: None,
            newer: None,
            crash_notice: crash::logged(),
            crash_this_run: false,
            about_icon: None,
            status: None,
            pending: None,
            after_save: None,
            allow_close: false,
            title_dirty: true,
        };
        let since_check = unix_now().saturating_sub(app.settings.last_update_check);
        if app.settings.check_updates && since_check >= 86_400 {
            app.check_for_updates(&cc.egui_ctx, false);
        }
        if let Some(path) = initial {
            let path = std::path::absolute(&path).unwrap_or(path);
            if path.is_dir() {
                app.open(OpenRequest::Folder(path));
            } else {
                // One picture or video opens its folder, with it selected.
                if let Some(folder) = path.parent() {
                    app.open(OpenRequest::Folder(folder.to_path_buf()));
                }
                match app.files.iter().position(|f| f.path == path) {
                    Some(index) => app.select_only(index),
                    None => app.open(OpenRequest::Files(vec![path])),
                }
            }
        }
        app
    }

    // ----- Opening -----

    fn request_open(&mut self, request: OpenRequest) {
        if self.has_unsaved() {
            self.pending = Some(Pending::Open(request));
        } else {
            self.open(request);
        }
    }

    fn open(&mut self, request: OpenRequest) {
        let (source, files) = match request {
            OpenRequest::Folder(folder) => {
                match scan::scan_folder(&folder, self.settings.recursive) {
                    Ok(files) => {
                        self.settings.last_folder = Some(folder.clone());
                        (Source::Folder(folder), files)
                    }
                    Err(err) => {
                        self.set_status(format!("Couldn't open {}: {err}", folder.display()), true);
                        return;
                    }
                }
            }
            OpenRequest::Files(paths) => {
                let files = scan::from_paths(paths);
                if files.is_empty() {
                    self.set_status("None of those files are JPGs or MP4s.".into(), true);
                    return;
                }
                (Source::Files, files)
            }
        };

        if let Source::Folder(folder) = &source {
            let present = files.iter().map(|f| f.path.clone()).collect();
            self.library.prune(folder, self.settings.recursive, present);
            self.tag_sets.choose_for_folder(folder);
        }
        self.meta.new_generation();
        self.source = source;
        self.known = files.iter().map(|f| f.path.clone()).collect();
        self.files = files;
        self.saved.clear();
        self.load_errors.clear();
        self.reading.clear();
        self.drafts.clear();
        self.previews.clear();
        self.preview_errors.clear();
        self.preview_for = None;
        self.preview_focus = None;
        self.editor_for.clear();
        self.selected.clear();
        self.history.clear();
        self.vocab_dirty = true;
        self.anchor = None;
        self.focus = None;
        self.title_dirty = true;
        self.resort();

        for path in self
            .files
            .iter()
            .map(|f| f.path.clone())
            .collect::<Vec<_>>()
        {
            self.read_metadata(path, false);
        }
        if let Some(&first) = self.view.first() {
            self.select_only(first);
        }
        if self.files.is_empty() {
            self.set_status("No JPG or MP4 files in this folder.".into(), false);
        }
    }

    fn pick_folder(&mut self) {
        let mut dialog = rfd::FileDialog::new();
        if let Some(dir) = &self.settings.last_folder {
            dialog = dialog.set_directory(dir);
        }
        if let Some(folder) = dialog.pick_folder() {
            self.request_open(OpenRequest::Folder(folder));
        }
    }

    fn read_metadata(&mut self, path: PathBuf, urgent: bool) {
        self.reading.insert(path.clone());
        self.meta.read(path, urgent);
    }

    /// Looks at the folder again (F5): adds new files, drops ones that are
    /// gone, and re-reads ones changed on disk, keeping unsaved edits.
    fn refresh(&mut self) {
        let Some((added, gone, lost_edits)) = self.rescan_list() else {
            return;
        };
        let mut parts = Vec::new();
        if added > 0 {
            parts.push(format!("{added} new"));
        }
        if gone > 0 {
            parts.push(format!("{gone} gone"));
        }
        let mut text = if parts.is_empty() {
            "Refreshed: no files added or removed.".to_string()
        } else {
            format!("Refreshed: {}.", parts.join(", "))
        };
        if lost_edits > 0 {
            text.push_str(&format!(
                " {lost_edits} of the files gone had unsaved changes, which were dropped."
            ));
        }
        self.set_status(text, lost_edits > 0);
    }

    /// Lists the files again. Returns how many were added, how many left,
    /// and how many of those had unsaved changes.
    fn rescan_list(&mut self) -> Option<(usize, usize, usize)> {
        let files = match &self.source {
            Source::Nothing => return None,
            Source::Folder(folder) => match scan::scan_folder(folder, self.settings.recursive) {
                Ok(files) => files,
                Err(err) => {
                    let message = format!("Couldn't read {}: {err}", folder.display());
                    self.set_status(message, true);
                    return None;
                }
            },
            Source::Files => scan::from_paths(self.files.iter().map(|f| f.path.clone())),
        };
        let before: HashMap<PathBuf, (Option<SystemTime>, u64)> = self
            .files
            .iter()
            .map(|f| (f.path.clone(), (f.modified, f.size)))
            .collect();
        let mut added = 0;
        let mut changed = Vec::new();
        for file in &files {
            match before.get(&file.path) {
                None => {
                    added += 1;
                    changed.push(file.path.clone());
                }
                Some(&stat) if stat != (file.modified, file.size) => {
                    changed.push(file.path.clone());
                }
                Some(_) => {}
            }
        }
        if let Source::Folder(folder) = &self.source {
            let present = files.iter().map(|f| f.path.clone()).collect();
            self.library.prune(folder, self.settings.recursive, present);
        }
        let (gone, lost_edits) = self.set_files(files);
        for path in changed {
            self.previews.remove(&path);
            self.preview_errors.remove(&path);
            self.load_errors.remove(&path);
            if !self.saving.contains(&path) {
                self.read_metadata(path, false);
            }
        }
        self.preview_focus = None;
        self.editor_for.clear();
        Some((added, gone, lost_edits))
    }

    // ----- Renaming and moving -----

    /// Whether a file at `path` would still be in the list.
    fn stays_listed(&self, path: &Path) -> bool {
        match &self.source {
            Source::Folder(root) => {
                path.parent() == Some(root.as_path())
                    || (self.settings.recursive && path.starts_with(root))
            }
            _ => true,
        }
    }

    /// Reasons the files can't be renamed or moved as asked.
    fn check_relocate(&self, moves: &[(PathBuf, PathBuf)]) -> Result<(), String> {
        if moves.iter().any(|(from, _)| self.saving.contains(from)) {
            return Err("Wait for saving to finish first.".into());
        }
        let edited = moves
            .iter()
            .filter(|(from, to)| self.drafts.contains_key(from) && !self.stays_listed(to))
            .count();
        if edited > 0 {
            return Err(format!(
                "Save or discard the changes to {edited} file{} first: {} would leave the list.",
                plural(edited),
                if edited == 1 { "it" } else { "they" }
            ));
        }
        let problems = file_ops::conflicts(moves);
        if let Some(first) = problems.first() {
            return Err(format!("{first}{}.", and_more(problems.len())));
        }
        Ok(())
    }

    /// Renames or moves files on disk, and follows them in the list and in
    /// undo. Returns whether every file moved; errors go to the status line.
    fn relocate(&mut self, moves: &[(PathBuf, PathBuf)], record: Option<String>) -> bool {
        let (done, errors) = file_ops::execute(moves);
        if !done.is_empty() {
            self.follow_moves(&done);
            if let Some(label) = record {
                self.history.record_moves(label, done);
            }
            self.rescan_list();
        }
        if let Some(first) = errors.first() {
            self.set_status(format!("{first}{}", and_more(errors.len())), true);
        }
        errors.is_empty()
    }

    /// Moves everything known about each file to its new path.
    fn follow_moves(&mut self, done: &[(PathBuf, PathBuf)]) {
        let renamed: HashMap<PathBuf, PathBuf> = done.iter().cloned().collect();
        for (from, to) in done {
            if let Some(m) = self.saved.remove(from) {
                self.saved.insert(to.clone(), m);
            }
            if let Some(m) = self.drafts.remove(from) {
                self.drafts.insert(to.clone(), m);
            }
            if let Some(e) = self.load_errors.remove(from) {
                self.load_errors.insert(to.clone(), e);
            }
            if let Some(p) = self.previews.remove(from) {
                self.previews.insert(to.clone(), p);
            }
            if let Some(e) = self.preview_errors.remove(from) {
                self.preview_errors.insert(to.clone(), e);
            }
            if self.known.remove(from) {
                self.known.insert(to.clone());
            }
            // Its metadata was being read under the old name; ask again.
            if self.reading.remove(from) {
                self.read_metadata(to.clone(), false);
            }
        }
        for file in &mut self.files {
            if let Some(to) = renamed.get(&file.path) {
                file.path.clone_from(to);
            }
        }
        if let Some(to) = self.preview_for.as_ref().and_then(|p| renamed.get(p)) {
            self.preview_for = Some(to.clone());
        }
        self.editor_for.clear();
        self.history.rename_paths(&renamed);
        let indexed = done
            .iter()
            .filter_map(|(_, to)| self.saved.get(to).map(|m| (to.clone(), m.clone())))
            .collect();
        self.library.update(indexed);
    }

    /// The selected files, in the list's order.
    fn selected_in_order(&self) -> Vec<PathBuf> {
        self.view
            .iter()
            .filter(|i| self.selected.contains(i))
            .map(|&i| self.files[i].path.clone())
            .collect()
    }

    fn start_rename(&mut self) {
        let paths = self.selected_in_order();
        let Some(first) = paths.first() else {
            return;
        };
        let stem = file_ops::stem(first);
        let text = if paths.len() == 1 {
            stem
        } else {
            file_ops::suggest_pattern(&stem, paths.len())
        };
        self.rename = Some(RenameDialog {
            paths,
            text,
            start: 1,
            focus: true,
        });
    }

    fn rename_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.rename.take() else {
            return;
        };
        let count = dialog.paths.len();
        let stems: Vec<String> = dialog.paths.iter().map(|p| file_ops::stem(p)).collect();
        let names = if count == 1 {
            file_ops::check_name(&dialog.text).map(|()| vec![dialog.text.clone()])
        } else {
            file_ops::pattern_names(&dialog.text, &stems, dialog.start)
        };
        let moves: Result<Vec<(PathBuf, PathBuf)>, String> = names.map(|names| {
            dialog
                .paths
                .iter()
                .zip(names)
                .map(|(path, name)| (path.clone(), file_ops::with_stem(path, &name)))
                .collect()
        });
        let problem = match &moves {
            Err(problem) => Some(problem.clone()),
            Ok(moves) => self.check_relocate(moves).err(),
        };

        let mut apply = false;
        let mut close = false;
        let modal = egui::Modal::new(Id::unique("rename")).show(ctx, |ui| {
            ui.set_width(440.0);
            let heading = if count == 1 {
                "Rename file".to_string()
            } else {
                format!("Rename {count} files")
            };
            ui.label(RichText::new(heading).strong().size(16.0));
            ui.add_space(6.0);
            let extension = dialog.paths[0]
                .extension()
                .map(|e| format!(".{}", e.to_string_lossy()))
                .unwrap_or_default();
            let output = ui
                .horizontal(|ui| {
                    let output = egui::TextEdit::singleline(&mut dialog.text)
                        .desired_width(320.0)
                        .show(ui);
                    if count == 1 {
                        ui.label(extension);
                    }
                    output
                })
                .inner;
            if dialog.focus {
                dialog.focus = false;
                output.response.request_focus();
                let mut state = output.state.clone();
                let end = egui::text::CCursor::new(dialog.text.chars().count());
                state
                    .cursor
                    .set_char_range(Some(egui::text::CCursorRange::two(
                        egui::text::CCursor::new(0),
                        end,
                    )));
                state.store(ui.ctx(), output.response.id);
            }
            let entered = output.response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if count > 1 {
                ui.horizontal(|ui| {
                    ui.label("Start at");
                    ui.add(egui::DragValue::new(&mut dialog.start).range(0..=9_999_999));
                });
                ui.label(
                    RichText::new(
                        "# is the number (## pads it to two digits), * is the file's \
                         current name. Files are numbered in the list's order and keep \
                         their extensions.",
                    )
                    .weak(),
                );
                if let Ok(moves) = &moves {
                    ui.add_space(4.0);
                    for (from, to) in moves.iter().take(5) {
                        ui.label(format!(
                            "{}  →  {}",
                            from.file_name().unwrap_or_default().to_string_lossy(),
                            to.file_name().unwrap_or_default().to_string_lossy()
                        ));
                    }
                    if moves.len() > 5 {
                        ui.label(RichText::new(format!("…and {} more", moves.len() - 5)).weak());
                    }
                }
            }
            if let Some(problem) = &problem {
                ui.add_space(4.0);
                ui.colored_label(ui.visuals().error_fg_color, problem);
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(problem.is_none(), egui::Button::new("Rename"))
                    .clicked()
                {
                    apply = true;
                }
                if ui.button("Cancel").clicked() {
                    close = true;
                }
            });
            if entered && problem.is_none() {
                apply = true;
            }
        });
        if modal.should_close() {
            close = true;
        }

        if apply {
            if let Ok(moves) = moves {
                let changed = moves.iter().filter(|(a, b)| a != b).count();
                let label = if count == 1 {
                    format!("Rename to {}", dialog.text)
                } else {
                    format!("Rename {count} files")
                };
                if changed > 0 && self.relocate(&moves, Some(label)) {
                    self.set_status(format!("Renamed {changed} file{}.", plural(changed)), false);
                }
            }
        } else if !close {
            self.rename = Some(dialog);
        }
    }

    fn pick_move_folder(&mut self) {
        let start = self
            .settings
            .recent_moves
            .first()
            .cloned()
            .or_else(|| match &self.source {
                Source::Folder(folder) => Some(folder.clone()),
                _ => None,
            });
        let mut dialog = rfd::FileDialog::new().set_title("Move to folder");
        if let Some(dir) = start {
            dialog = dialog.set_directory(dir);
        }
        if let Some(folder) = dialog.pick_folder() {
            self.move_selected(folder);
        }
    }

    fn move_selected(&mut self, folder: PathBuf) {
        let moves: Vec<(PathBuf, PathBuf)> = self
            .selected_in_order()
            .into_iter()
            .filter_map(|path| {
                let to = folder.join(path.file_name()?);
                (to != path).then_some((path, to))
            })
            .collect();
        if moves.is_empty() {
            self.set_status("Those files are already in that folder.".into(), false);
            return;
        }
        if let Err(problem) = self.check_relocate(&moves) {
            self.set_status(problem, true);
            return;
        }
        self.settings.recent_moves.retain(|f| *f != folder);
        self.settings.recent_moves.insert(0, folder.clone());
        self.settings.recent_moves.truncate(8);

        // Where the selection was, to select the next file if they leave.
        let pos = self.selected.iter().filter_map(|&i| self.view_pos(i)).min();
        let n = moves.len();
        let name = folder.file_name().map_or_else(
            || folder.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let label = format!("Move {n} file{} to {name}", plural(n));
        if self.relocate(&moves, Some(label)) {
            self.set_status(format!("Moved {n} file{} to {name}.", plural(n)), false);
        }
        if self.selected.is_empty() && !self.view.is_empty() {
            let pos = pos.unwrap_or(0).min(self.view.len() - 1);
            self.select_only(self.view[pos]);
        }
    }

    /// Rename, move and show in folder, for the File menu and the file
    /// list's right-click menu.
    fn file_menu_items(&mut self, ui: &mut egui::Ui) {
        let n = self.selected.len();
        let rename = if n > 1 {
            format!("Rename {n} files…")
        } else {
            "Rename…".to_string()
        };
        if ui
            .add_enabled(n > 0, egui::Button::new(rename).shortcut_text("Shift+F2"))
            .clicked()
        {
            self.start_rename();
        }
        ui.add_enabled_ui(n > 0, |ui| {
            ui.menu_button("Move to", |ui| {
                for folder in self.settings.recent_moves.clone() {
                    let name = folder.file_name().map_or_else(
                        || folder.display().to_string(),
                        |n| n.to_string_lossy().into_owned(),
                    );
                    if ui
                        .button(name)
                        .on_hover_text(folder.display().to_string())
                        .clicked()
                    {
                        self.move_selected(folder);
                    }
                }
                if !self.settings.recent_moves.is_empty() {
                    ui.separator();
                }
                if ui.button("Choose folder…").clicked() {
                    self.pick_move_folder();
                }
            });
        });
        let shown = self.copy_source().map(|i| self.files[i].path.clone());
        if ui
            .add_enabled(shown.is_some(), egui::Button::new(platform::SHOW_IN_FOLDER))
            .clicked()
        {
            if let Some(path) = shown {
                if let Err(err) = platform::show_in_folder(&path) {
                    self.set_status(format!("Couldn't open the folder: {err}"), true);
                }
            }
        }
    }

    /// Replaces the list of files, keeping the selection and everything known
    /// about files still in it. Returns how many files left the list, and
    /// how many of those had unsaved changes.
    fn set_files(&mut self, files: Vec<FileEntry>) -> (usize, usize) {
        let path_of = |i: usize| self.files.get(i).map(|f| f.path.clone());
        let selected: HashSet<PathBuf> = self.selected.iter().filter_map(|&i| path_of(i)).collect();
        let focus = self.focus.and_then(path_of);
        let anchor = self.anchor.and_then(path_of);

        let present: HashSet<PathBuf> = files.iter().map(|f| f.path.clone()).collect();
        let gone = self.known.difference(&present).count();
        let lost_edits = self.drafts.keys().filter(|p| !present.contains(*p)).count();
        self.saved.retain(|p, _| present.contains(p));
        self.drafts.retain(|p, _| present.contains(p));
        self.load_errors.retain(|p, _| present.contains(p));
        self.reading.retain(|p| present.contains(p));
        self.previews.retain(|p, _| present.contains(p));
        self.preview_errors.retain(|p, _| present.contains(p));
        self.known = present;
        self.files = files;

        let index_of: HashMap<&PathBuf, usize> = self
            .files
            .iter()
            .enumerate()
            .map(|(i, f)| (&f.path, i))
            .collect();
        self.selected = selected
            .iter()
            .filter_map(|p| index_of.get(p).copied())
            .collect();
        self.focus = focus.and_then(|p| index_of.get(&p).copied());
        self.anchor = anchor.and_then(|p| index_of.get(&p).copied());
        self.vocab_dirty = true;
        self.title_dirty = true;
        self.resort();
        if self.focus.is_none() {
            self.focus = self.selected.iter().next().copied();
        }
        (gone, lost_edits)
    }

    fn rescan(&mut self) {
        if let Source::Folder(folder) = &self.source {
            let folder = folder.clone();
            self.request_open(OpenRequest::Folder(folder));
        }
    }

    // ----- Selection -----

    /// Puts the files in the chosen order. Done when the order is chosen and
    /// when files finish loading, not on every edit, so files don't jump
    /// around while you work on them.
    fn resort(&mut self) {
        let (drafts, saved) = (&self.drafts, &self.saved);
        self.order = sorting::order(&self.files, self.sort, |path| {
            drafts.get(path).or_else(|| saved.get(path))
        });
        self.rebuild_view();
        self.scroll_to_focus = true;
    }

    fn rebuild_view(&mut self) {
        let query = Query::parse(&self.filter);
        let empty = Metadata::default();
        self.view = self
            .order
            .iter()
            .copied()
            .filter(|&i| {
                if query.is_empty() {
                    return true;
                }
                // Files still being read are matched by name only.
                let file = &self.files[i];
                let metadata = self.current(&file.path).unwrap_or(&empty);
                query.matches(&file.label, file.kind, metadata)
            })
            .collect();
        let visible: HashSet<usize> = self.view.iter().copied().collect();
        self.selected.retain(|i| visible.contains(i));
        if self.focus.is_some_and(|f| !visible.contains(&f)) {
            self.focus = self.selected.iter().next().copied();
        }
    }

    fn view_pos(&self, index: usize) -> Option<usize> {
        self.view.iter().position(|&i| i == index)
    }

    fn select_only(&mut self, index: usize) {
        self.selected = BTreeSet::from([index]);
        self.anchor = Some(index);
        self.focus = Some(index);
        self.scroll_to_focus = true;
    }

    fn select_range_to(&mut self, index: usize, add: bool) {
        let anchor = self.anchor.unwrap_or(index);
        let (Some(a), Some(b)) = (self.view_pos(anchor), self.view_pos(index)) else {
            return self.select_only(index);
        };
        let range: BTreeSet<usize> = self.view[a.min(b)..=a.max(b)].iter().copied().collect();
        if add {
            self.selected.extend(range);
        } else {
            self.selected = range;
        }
        self.focus = Some(index);
        self.scroll_to_focus = true;
    }

    fn click_row(&mut self, index: usize, modifiers: Modifiers) {
        if modifiers.shift {
            self.select_range_to(index, modifiers.command);
        } else if modifiers.command {
            if !self.selected.remove(&index) {
                self.selected.insert(index);
                self.focus = Some(index);
            } else if self.focus == Some(index) {
                self.focus = self.selected.iter().next().copied();
            }
            self.anchor = Some(index);
        } else {
            self.select_only(index);
        }
    }

    fn move_focus(&mut self, delta: isize, extend: bool) {
        if self.view.is_empty() {
            return;
        }
        let pos = self.focus.and_then(|f| self.view_pos(f));
        let new_pos = match pos {
            Some(p) => (p as isize + delta).clamp(0, self.view.len() as isize - 1) as usize,
            None => 0,
        };
        let index = self.view[new_pos];
        if extend {
            self.select_range_to(index, false);
        } else {
            self.select_only(index);
        }
    }

    fn selected_paths(&self) -> Vec<PathBuf> {
        self.selected
            .iter()
            .map(|&i| self.files[i].path.clone())
            .collect()
    }

    // ----- Metadata -----

    fn current(&self, path: &Path) -> Option<&Metadata> {
        self.drafts.get(path).or_else(|| self.saved.get(path))
    }

    fn has_unsaved(&self) -> bool {
        !self.drafts.is_empty() || !self.saving.is_empty()
    }

    /// Applies an edit to every selected file, as one undo step.
    fn apply(&mut self, patch: &MetadataPatch) {
        self.apply_as(patch, describe(patch));
    }

    fn apply_as(&mut self, patch: &MetadataPatch, label: String) {
        let paths = self.selected_paths();
        self.apply_to(&paths, patch, label);
    }

    /// Applies an edit to the given files, as one undo step.
    fn apply_to(&mut self, paths: &[PathBuf], patch: &MetadataPatch, label: String) {
        let paths = paths.to_vec();
        // With "Keep sorted" on, added tags go to their place in the tag set.
        let sort_order = self
            .tag_sets
            .active()
            .filter(|_| self.tag_sets.keep_sorted && !patch.add_tags.is_empty())
            .map(|set| set.order());
        let mut changes = Vec::new();
        for path in &paths {
            let Some(before) = self.current(path).cloned() else {
                continue;
            };
            let mut after = before.clone();
            if let Err(err) = after.apply(patch) {
                self.set_status(err.to_string(), true);
                break;
            }
            if let Some((order, others_at)) = &sort_order {
                after.sort_items(ListField::Tags, order, *others_at);
            }
            if after != before {
                self.set_current(path, after.clone());
                changes.push(Change {
                    path: path.clone(),
                    before,
                    after,
                });
            }
        }
        if changes.is_empty() {
            return;
        }
        for tag in &patch.add_tags {
            self.tag_vocab.record_use(tag);
        }
        for author in &patch.add_authors {
            self.author_vocab.record_use(author);
        }
        self.history
            .record(label, changes, typing_field(patch).map(|f| (f, paths)));
        self.metadata_changed();
    }

    /// Sets a file's metadata as edited, or clears the edit if it matches
    /// what's on disk.
    fn set_current(&mut self, path: &Path, metadata: Metadata) {
        if self.saved.get(path) == Some(&metadata) {
            self.drafts.remove(path);
        } else {
            self.drafts.insert(path.to_path_buf(), metadata);
        }
    }

    /// Call after metadata changed outside the editor's own text boxes.
    fn metadata_changed(&mut self) {
        self.vocab_dirty = true;
        if !self.filter.trim().is_empty() {
            self.rebuild_view();
        }
    }

    fn undo(&mut self, redo: bool) {
        // Renames and moves are undone on disk, if nothing stands in the way.
        if let Some(step) = self.history.peek(redo).filter(|s| !s.moves.is_empty()) {
            let label = step.label.clone();
            let moves: Vec<(PathBuf, PathBuf)> = if redo {
                step.moves.clone()
            } else {
                step.moves
                    .iter()
                    .rev()
                    .map(|(from, to)| (to.clone(), from.clone()))
                    .collect()
            };
            if let Err(problem) = self.check_relocate(&moves) {
                self.set_status(problem, true);
                return;
            }
            if redo {
                self.history.redo();
            } else {
                self.history.undo();
            }
            if self.relocate(&moves, None) {
                let done = if redo { "Redone" } else { "Undone" };
                self.set_status(format!("{done}: {label}"), false);
            }
            return;
        }
        let step = if redo {
            self.history.redo()
        } else {
            self.history.undo()
        };
        let Some(step) = step else {
            self.set_status(
                format!("Nothing to {}.", if redo { "redo" } else { "undo" }),
                false,
            );
            return;
        };
        let label = step.label.clone();
        let restore: Vec<(PathBuf, Metadata)> = step
            .changes
            .iter()
            .map(|c| {
                let m = if redo { &c.after } else { &c.before };
                (c.path.clone(), m.clone())
            })
            .collect();
        let count = restore.len();
        let touched: BTreeSet<usize> = self
            .view
            .iter()
            .copied()
            .filter(|&i| restore.iter().any(|(p, _)| *p == self.files[i].path))
            .collect();
        for (path, metadata) in restore {
            if self.known.contains(&path) {
                self.set_current(&path, metadata);
            }
        }
        // Show the files the undo touched.
        if !touched.is_empty() && !touched.is_subset(&self.selected) {
            self.selected = touched;
            self.focus = self.selected.iter().next().copied();
            self.anchor = self.focus;
            self.scroll_to_focus = true;
        }
        self.editor_for.clear();
        self.metadata_changed();
        self.set_status(
            format!(
                "{}: {label}{}",
                if redo { "Redone" } else { "Undone" },
                if count > 1 {
                    format!(" ({count} files)")
                } else {
                    String::new()
                }
            ),
            false,
        );
    }

    /// The file whose metadata Copy takes: the one in the preview, if it's
    /// selected, otherwise the first selected.
    fn copy_source(&self) -> Option<usize> {
        self.focus
            .filter(|f| self.selected.contains(f))
            .or_else(|| self.selected.iter().next().copied())
    }

    fn copy_metadata(&mut self, ctx: &egui::Context) {
        let Some(index) = self.copy_source() else {
            return;
        };
        let file = &self.files[index];
        let Some(metadata) = self.current(&file.path).cloned() else {
            self.set_status("That file's metadata is still being read.".into(), true);
            return;
        };
        ctx.copy_text(metadata_as_text(&metadata));
        let from = file.label.clone();
        self.set_status(format!("Copied the metadata of {from}."), false);
        self.clipboard = Some(Copied { from, metadata });
    }

    /// Pastes every field (`tags_only` false) or adds the copied tags.
    fn paste_metadata(&mut self, tags_only: bool) {
        let Some(copied) = &self.clipboard else {
            self.set_status("Copy a file's metadata first (Ctrl+C).".into(), false);
            return;
        };
        if self.selected.is_empty() {
            return;
        }
        let (patch, label) = if tags_only {
            (
                MetadataPatch {
                    add_tags: copied.metadata.tags.clone(),
                    ..Default::default()
                },
                format!("Paste tags of {}", copied.from),
            )
        } else {
            (
                MetadataPatch::from_metadata(&copied.metadata),
                format!("Paste metadata of {}", copied.from),
            )
        };
        let count = self.selected.len();
        let done = if tags_only {
            "Added the copied tags to"
        } else {
            "Pasted onto"
        };
        self.apply_as(&patch, label);
        self.editor_for.clear();
        if !self.status.as_ref().is_some_and(|s| s.error) {
            self.set_status(format!("{done} {count} file{}.", plural(count)), false);
        }
    }

    /// Renames, merges or removes a tag or author in every file in the
    /// list, as one undo step.
    fn rename_everywhere(&mut self, rename: Rename) {
        let Rename { field, from, to } = rename;
        let paths: Vec<PathBuf> = self.files.iter().map(|f| f.path.clone()).collect();
        let mut changes = Vec::new();
        for path in paths {
            let Some(before) = self.current(&path).cloned() else {
                continue;
            };
            let mut after = before.clone();
            if after.rename_items(field, &from, to.as_deref()) {
                self.set_current(&path, after.clone());
                changes.push(Change {
                    path,
                    before,
                    after,
                });
            }
        }
        let noun = match field {
            ListField::Tags => "tag",
            ListField::Authors => "author",
        };
        let label = match (&to, from.len()) {
            (None, 1) => format!("Remove {noun} \"{}\"", from[0]),
            (None, n) => format!("Remove {n} {noun}s"),
            (Some(to), 1) => format!("Rename {noun} \"{}\" to \"{to}\"", from[0]),
            (Some(to), _) => format!("Merge {noun}s into \"{to}\""),
        };
        let count = changes.len();
        if count == 0 {
            self.set_status(format!("{label}: no file needed changing."), false);
            return;
        }
        let vocab = match field {
            ListField::Tags => &mut self.tag_vocab,
            ListField::Authors => &mut self.author_vocab,
        };
        vocab.rename(&from, to.as_deref());
        self.history.record(label.clone(), changes, None);
        self.editor_for.clear();
        self.metadata_changed();
        self.set_status(
            format!(
                "{label}: changed {count} file{}. Save to write them.",
                plural(count)
            ),
            false,
        );
    }

    /// The tags of the selected files, once all of them have been read.
    fn selected_tags(&self) -> Option<ListSummary> {
        let paths = self.selected_paths();
        let metas: Vec<&Metadata> = paths.iter().filter_map(|p| self.current(p)).collect();
        if metas.len() < paths.len() {
            return None;
        }
        Summary::of(&metas).map(|s| s.tags)
    }

    fn tag_set_action(&mut self, action: tag_sets::Action, selection: Option<&ListSummary>) {
        match action {
            tag_sets::Action::Toggle(tag) => {
                let on_all = selection.is_some_and(|s| {
                    s.common
                        .iter()
                        .any(|t| t.to_lowercase() == tag.to_lowercase())
                });
                let patch = if on_all {
                    MetadataPatch {
                        remove_tags: vec![tag],
                        ..Default::default()
                    }
                } else {
                    MetadataPatch {
                        add_tags: vec![tag],
                        ..Default::default()
                    }
                };
                self.apply(&patch);
            }
            tag_sets::Action::Sort => self.sort_selected_tags(),
            tag_sets::Action::StartFromFolder => {
                let Source::Folder(folder) = &self.source else {
                    return;
                };
                let name = folder
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "Tags".into());
                // Every tag in the folder, most used first, in its most used spelling.
                let mut counts: HashMap<String, HashMap<String, usize>> = HashMap::new();
                for file in &self.files {
                    for tag in self.current(&file.path).map_or(&[][..], |m| &m.tags) {
                        *counts
                            .entry(tag.to_lowercase())
                            .or_default()
                            .entry(tag.clone())
                            .or_default() += 1;
                    }
                }
                let mut tags: Vec<(String, usize)> = counts
                    .into_values()
                    .map(|spellings| {
                        let total = spellings.values().sum();
                        let shown = spellings
                            .into_iter()
                            .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
                            .map(|(s, _)| s)
                            .unwrap_or_default();
                        (shown, total)
                    })
                    .collect();
                tags.sort_by(|a, b| {
                    b.1.cmp(&a.1)
                        .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
                });
                let count = tags.len();
                self.tag_sets
                    .add_set(&name, tags.into_iter().map(|(t, _)| t).collect());
                self.set_status(
                    format!(
                        "New tag set \"{name}\" with {count} tag{}. Right-click a group to rename it or add more.",
                        plural(count)
                    ),
                    false,
                );
            }
        }
    }

    /// Puts the selected files' tags in the tag set's order, as one undo step.
    fn sort_selected_tags(&mut self) {
        let Some((order, others_at)) = self.tag_sets.active().map(|s| s.order()) else {
            return;
        };
        let mut changes = Vec::new();
        for path in self.selected_paths() {
            let Some(before) = self.current(&path).cloned() else {
                continue;
            };
            let mut after = before.clone();
            if after.sort_items(ListField::Tags, &order, others_at) {
                self.set_current(&path, after.clone());
                changes.push(Change {
                    path,
                    before,
                    after,
                });
            }
        }
        let count = changes.len();
        if count == 0 {
            self.set_status("The tags are already in order.".into(), false);
            return;
        }
        self.history.record(
            format!("Sort tags of {count} file{}", plural(count)),
            changes,
            None,
        );
        self.metadata_changed();
        self.set_status(
            format!(
                "Sorted the tags of {count} file{}. Save to write them.",
                plural(count)
            ),
            false,
        );
    }

    /// Recounts the tags and authors used in the open folder, for suggestions.
    fn update_vocabulary(&mut self) {
        if !self.vocab_dirty {
            return;
        }
        self.vocab_dirty = false;
        let (drafts, saved) = (&self.drafts, &self.saved);
        let metas: Vec<&Metadata> = self
            .files
            .iter()
            .filter_map(|f| drafts.get(&f.path).or_else(|| saved.get(&f.path)))
            .collect();
        self.tag_vocab
            .set_folder(metas.iter().flat_map(|m| m.tags.iter().map(String::as_str)));
        self.author_vocab.set_folder(
            metas
                .iter()
                .flat_map(|m| m.authors.iter().map(String::as_str)),
        );
        self.subject_vocab
            .set_folder(metas.iter().filter_map(|m| m.subject.as_deref()));
    }

    /// Adds what's typed in the tag and author boxes but not added yet to
    /// the files it was typed for, as if Enter had been pressed. Done before
    /// saving and when moving to other files, so it isn't left behind.
    fn commit_typed_lists(&mut self) {
        let split = |text: String, vocab: &Vocabulary| -> Vec<String> {
            text.split([',', ';'])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| vocab.known(s).unwrap_or(s).to_string())
                .collect()
        };
        let tags = split(std::mem::take(&mut self.editor.tag_input), &self.tag_vocab);
        let authors = split(
            std::mem::take(&mut self.editor.author_input),
            &self.author_vocab,
        );
        if (tags.is_empty() && authors.is_empty()) || self.editor_for.is_empty() {
            return;
        }
        let patch = MetadataPatch {
            add_tags: tags,
            add_authors: authors,
            ..Default::default()
        };
        let paths = self.editor_for.clone();
        self.apply_to(&paths, &patch, describe(&patch));
    }

    fn save_all(&mut self) {
        self.commit_typed_lists();
        let options = WriteOptions {
            keep_modified_date: self.settings.keep_date,
        };
        if self.saving.is_empty() {
            self.saved_batch = 0;
        }
        let mut started = 0;
        for (path, draft) in &self.drafts {
            if self.saving.contains(path) {
                continue;
            }
            let Some(saved) = self.saved.get(path) else {
                continue;
            };
            let fields = draft.changed_fields(saved);
            if fields.is_empty() {
                continue;
            }
            // Remember subjects (series names) for suggestions in other folders.
            if fields.contains(&Field::Subject) {
                if let Some(subject) = &draft.subject {
                    self.subject_vocab.record_use(subject);
                }
            }
            self.meta
                .write(path.clone(), draft.clone(), fields, options);
            self.saving.insert(path.clone());
            started += 1;
        }
        if started > 0 {
            self.set_status(format!("Saving {started} file{}…", plural(started)), false);
        }
    }

    fn discard_selected(&mut self) {
        let mut changes = Vec::new();
        for path in self.selected_paths() {
            if let (Some(before), Some(after)) = (self.drafts.remove(&path), self.saved.get(&path))
            {
                changes.push(Change {
                    path,
                    before,
                    after: after.clone(),
                });
            }
        }
        self.history.record("Discard changes".into(), changes, None);
        self.editor_for.clear();
        self.metadata_changed();
    }

    fn process_responses(&mut self, ctx: &egui::Context) {
        let mut finished = false;
        let mut loaded = false;
        // Read or saved just now, for the library index.
        let mut indexed = Vec::new();
        while let Some(response) = self.meta.try_recv() {
            match response {
                Response::Loaded(path, result) => {
                    self.reading.remove(&path);
                    if !self.known.contains(&path) {
                        continue;
                    }
                    match result {
                        Ok(metadata) => {
                            indexed.push((path.clone(), metadata.clone()));
                            // Changed on disk while edited here: keep the
                            // fields edited here, take the rest from disk.
                            let rebased = match (self.drafts.get(&path), self.saved.get(&path)) {
                                (Some(draft), Some(old)) if *old != metadata => {
                                    let mut rebased = metadata.clone();
                                    for field in draft.changed_fields(old) {
                                        rebased.copy_field(draft, field);
                                    }
                                    Some(rebased)
                                }
                                _ => None,
                            };
                            self.saved.insert(path.clone(), metadata);
                            if let Some(rebased) = rebased {
                                self.set_current(&path, rebased);
                            }
                            self.vocab_dirty = true;
                            loaded = true;
                        }
                        Err(err) => {
                            self.load_errors.insert(path, err);
                        }
                    }
                }
                Response::Saved(path, result) => {
                    self.saving.remove(&path);
                    match result {
                        Ok(metadata) => {
                            indexed.push((path.clone(), metadata.clone()));
                            if self.drafts.get(&path) == Some(&metadata) {
                                self.drafts.remove(&path);
                            }
                            self.saved.insert(path, metadata);
                            self.saved_batch += 1;
                            finished = true;
                        }
                        Err(err) => {
                            self.after_save = None;
                            self.set_status(err, true);
                        }
                    }
                }
            }
        }
        self.library.update(indexed);
        // Files read just now may match the filter (or stop matching it).
        if loaded && !self.filter.trim().is_empty() {
            self.rebuild_view();
        }
        // Sorting by metadata waits for every file to be read.
        if loaded && self.sort.by.needs_metadata() && self.reading.is_empty() {
            self.resort();
        }
        if finished && self.saving.is_empty() && !self.status.as_ref().is_some_and(|s| s.error) {
            let n = self.saved_batch;
            self.set_status(format!("Saved {n} file{}.", plural(n)), false);
        }
        if self.saving.is_empty() && self.drafts.is_empty() {
            if let Some(next) = self.after_save.take() {
                self.run_pending(ctx, next);
            }
        }

        while let Some((path, result)) = self.images.try_recv() {
            if !self.known.contains(&path) {
                continue;
            }
            match result {
                Ok(decoded) => {
                    let options = TextureOptions {
                        mipmap_mode: Some(egui::TextureFilter::Linear),
                        ..TextureOptions::LINEAR
                    };
                    let texture = ctx.load_texture(path.to_string_lossy(), decoded.image, options);
                    let file_size = std::fs::metadata(&path).map_or(0, |m| m.len());
                    self.previews.insert(
                        path,
                        Preview {
                            texture,
                            original_size: decoded.original_size,
                            file_size,
                        },
                    );
                }
                Err(err) => {
                    self.preview_errors.insert(path, err);
                }
            }
        }
    }

    /// Queues previews for the focused file and its neighbours, and frees
    /// ones far away.
    fn update_previews(&mut self) {
        if self.focus == self.preview_focus {
            return;
        }
        self.preview_focus = self.focus;
        let Some(pos) = self.focus.and_then(|f| self.view_pos(f)) else {
            return;
        };

        let mut wanted = Vec::new();
        let mut order = vec![pos];
        for d in 1..=PRELOAD_AROUND {
            order.push(pos + d);
            if let Some(p) = pos.checked_sub(d) {
                order.push(p);
            }
        }
        for p in order {
            let Some(&index) = self.view.get(p) else {
                continue;
            };
            let path = &self.files[index].path;
            if !self.previews.contains_key(path) && !self.preview_errors.contains_key(path) {
                wanted.push(path.clone());
            }
        }
        self.images.want(wanted);

        let keep: HashSet<&PathBuf> = self.view
            [pos.saturating_sub(KEEP_AROUND)..(pos + KEEP_AROUND + 1).min(self.view.len())]
            .iter()
            .map(|&i| &self.files[i].path)
            .collect();
        self.previews.retain(|p, _| keep.contains(p));

        // Make sure the focused file's metadata is read soon.
        let focused = self.files[self.view[pos]].path.clone();
        if !self.saved.contains_key(&focused) && !self.load_errors.contains_key(&focused) {
            self.read_metadata(focused, true);
        }
    }

    fn set_status(&mut self, text: String, error: bool) {
        self.status = Some(Status {
            text,
            error,
            at: Instant::now(),
        });
    }

    fn run_pending(&mut self, ctx: &egui::Context, pending: Pending) {
        match pending {
            Pending::Close => {
                self.allow_close = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            Pending::Open(request) => self.open(request),
        }
    }

    // ----- Input -----

    fn handle_input(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close && self.has_unsaved()
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.pending = Some(Pending::Close);
        }

        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        if !dropped.is_empty() {
            if dropped.len() == 1 && dropped[0].is_dir() {
                self.request_open(OpenRequest::Folder(dropped[0].clone()));
            } else {
                // Several folders (or folders and files) open together.
                let files = scan::expand_folders(dropped, self.settings.recursive);
                self.request_open(OpenRequest::Files(files));
            }
        }

        if self.pending.is_some() || self.rename.is_some() {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S)) {
            self.save_all();
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F5)) {
            self.refresh();
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::O)) {
            self.pick_folder();
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::F)) {
            self.library.show_window();
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::T)) {
            self.tag_sets.shown = !self.tag_sets.shown;
        }

        let focused = ctx.memory(|m| m.focused());
        let typing = focused.is_some();

        // Undo/redo belong to the text box while it has text to undo; in an
        // empty tag or author box (right after adding one) they undo edits.
        let empty_list_box = focused.is_some_and(|id| {
            (id == widgets::input_id(tags_id()) && self.editor.tag_input.is_empty())
                || (id == widgets::input_id(authors_id()) && self.editor.author_input.is_empty())
        });
        if !typing || empty_list_box {
            let redo = ctx.input_mut(|i| {
                i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
                    || i.consume_key(Modifiers::COMMAND, Key::Y)
            });
            if redo {
                self.undo(true);
            } else if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z)) {
                self.undo(false);
            }
        }

        // These work even while typing, so you can tag file after file
        // without reaching for the mouse.
        if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::ArrowDown)) {
            self.move_focus(1, false);
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::ArrowUp)) {
            self.move_focus(-1, false);
        }
        if !typing && ctx.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::F2)) {
            self.start_rename();
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F2)) {
            ctx.memory_mut(|m| m.request_focus(title_id()));
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::T)) {
            ctx.memory_mut(|m| m.request_focus(widgets::input_id(tags_id())));
        }
        for (stars, key) in RATING_KEYS.into_iter().enumerate() {
            let pressed = ctx.input_mut(|i| {
                i.consume_key(Modifiers::ALT, key)
                    || (!typing && i.consume_key(Modifiers::NONE, key))
            });
            if pressed {
                self.apply(&MetadataPatch {
                    rating: Some(stars as u8),
                    ..Default::default()
                });
            }
        }

        if typing {
            if ctx.input(|i| i.key_pressed(Key::Escape)) {
                ctx.memory_mut(|m| {
                    if let Some(id) = m.focused() {
                        m.surrender_focus(id);
                    }
                });
            }
            return;
        }
        let (shift, select_all) = ctx.input(|i| {
            (
                i.modifiers.shift,
                i.modifiers.command && i.key_pressed(Key::A),
            )
        });
        let page = (self.visible_rows.len().max(2) - 1) as isize;
        let moves = [
            (Key::ArrowDown, 1),
            (Key::ArrowUp, -1),
            (Key::PageDown, page),
            (Key::PageUp, -page),
            (Key::End, isize::MAX / 2),
            (Key::Home, -(isize::MAX / 2)),
        ];
        for (key, delta) in moves {
            if ctx.input(|i| i.key_pressed(key)) {
                self.move_focus(delta, shift);
            }
        }
        if select_all {
            self.selected = self.view.iter().copied().collect();
        }

        // Ctrl+C and Ctrl+V arrive as clipboard events, not key presses.
        let (copy, paste) = ctx.input(|i| {
            (
                i.events.iter().any(|e| matches!(e, egui::Event::Copy)),
                i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))),
            )
        });
        if copy {
            self.copy_metadata(ctx);
        }
        if paste {
            self.paste_metadata(false);
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::V)) {
            self.paste_metadata(true);
        }
    }

    /// Undo, redo, copy and paste, for the Edit menu and the file list's
    /// right-click menu.
    fn edit_menu_items(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let undo_label = match self.history.next_undo() {
            Some(label) => format!("Undo {label}"),
            None => "Undo".into(),
        };
        let undo = egui::Button::new(undo_label).shortcut_text("Ctrl+Z");
        if ui
            .add_enabled(self.history.next_undo().is_some(), undo)
            .clicked()
        {
            self.undo(false);
        }
        let redo_label = match self.history.next_redo() {
            Some(label) => format!("Redo {label}"),
            None => "Redo".into(),
        };
        let redo = egui::Button::new(redo_label).shortcut_text("Ctrl+Y");
        if ui
            .add_enabled(self.history.next_redo().is_some(), redo)
            .clicked()
        {
            self.undo(true);
        }
        ui.separator();

        let can_copy = self
            .copy_source()
            .is_some_and(|i| self.current(&self.files[i].path).is_some());
        let copy = egui::Button::new("Copy metadata").shortcut_text("Ctrl+C");
        if ui
            .add_enabled(can_copy, copy)
            .on_hover_text("Copies every field of the file in the preview")
            .clicked()
        {
            self.copy_metadata(&ctx);
        }
        let can_paste = self.clipboard.is_some() && !self.selected.is_empty();
        let from = self
            .clipboard
            .as_ref()
            .map_or(String::new(), |c| format!(" from {}", c.from));
        let paste = egui::Button::new("Paste metadata").shortcut_text("Ctrl+V");
        if ui
            .add_enabled(can_paste, paste)
            .on_hover_text(format!(
                "Replaces every field of the selected files with the copied ones{from}"
            ))
            .clicked()
        {
            self.paste_metadata(false);
        }
        let paste_tags = egui::Button::new("Add copied tags").shortcut_text("Ctrl+Shift+V");
        if ui
            .add_enabled(can_paste, paste_tags)
            .on_hover_text(format!(
                "Adds the copied tags{from} to the selected files, keeping their own"
            ))
            .clicked()
        {
            self.paste_metadata(true);
        }
    }

    /// The Settings checkbox for "Open with HeaderCrab" in Explorer.
    fn explorer_menu_setting(&mut self, ui: &mut egui::Ui) {
        let status = *self.explorer_menu.get_or_insert_with(explorer_menu::status);
        let text = format!("\"{}\" in Explorer", explorer_menu::LABEL);
        if status.for_everyone {
            ui.add_enabled(false, egui::Checkbox::new(&mut true, text))
                .on_disabled_hover_text(
                    "Added by the installer. Uninstalling HeaderCrab takes it away.",
                );
            return;
        }
        let mut on = status.for_you;
        let response = ui.checkbox(&mut on, text).on_hover_text(
            "Adds it to the right-click menu of folders and of JPG and MP4 files, \
             for your account only. On Windows 11 it's under \"Show more options\".",
        );
        if response.changed() {
            match explorer_menu::set_for_you(on) {
                Ok(()) => {
                    self.explorer_menu = Some(explorer_menu::Status {
                        for_you: on,
                        ..status
                    });
                    let done = if on {
                        "Added \"Open with HeaderCrab\" to Explorer's menu."
                    } else {
                        "Took \"Open with HeaderCrab\" out of Explorer's menu."
                    };
                    self.set_status(done.into(), false);
                }
                Err(err) => {
                    self.explorer_menu = None;
                    self.set_status(format!("Couldn't change Explorer's menu: {err}"), true);
                }
            }
        }
    }

    // ----- UI -----

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui.button("Open folder…").on_hover_text("Ctrl+O").clicked() {
                self.pick_folder();
            }
            let can_refresh = !matches!(self.source, Source::Nothing);
            if ui
                .add_enabled(can_refresh, egui::Button::new("Refresh"))
                .on_hover_text("Look for new, deleted and changed files (F5)")
                .clicked()
            {
                self.refresh();
            }
            if ui
                .checkbox(&mut self.settings.recursive, "Include subfolders")
                .changed()
            {
                self.rescan();
            }
            ui.separator();
            let filter = ui
                .add(
                    egui::TextEdit::singleline(&mut self.filter)
                        .hint_text("Filter: words, tag:x, rating>=4…")
                        .desired_width(240.0),
                )
                .on_hover_text(FILTER_HELP);
            if filter.changed() {
                self.rebuild_view();
            }
            ui.menu_button("File", |ui| self.file_menu_items(ui));
            ui.menu_button("Edit", |ui| self.edit_menu_items(ui));
            ui.menu_button("Tools", |ui| {
                if ui.button("Manage tags…").clicked() {
                    self.tag_manager.show_for(ListField::Tags);
                }
                if ui.button("Manage authors…").clicked() {
                    self.tag_manager.show_for(ListField::Authors);
                }
                ui.separator();
                if ui
                    .add(egui::Button::new("Search all folders…").shortcut_text("Ctrl+Shift+F"))
                    .clicked()
                {
                    self.library.show_window();
                }
            });
            ui.toggle_value(&mut self.tag_sets.shown, "Tag sets")
                .on_hover_text("Show or hide the tag sets panel (Ctrl+Shift+T)");

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.menu_button("Settings", |ui| {
                    ui.checkbox(&mut self.settings.preview_left, "Preview on the left");
                    ui.checkbox(
                        &mut self.settings.keep_date,
                        "Keep \"Date modified\" when saving",
                    );
                    if cfg!(windows) {
                        ui.separator();
                        self.explorer_menu_setting(ui);
                    }
                    ui.separator();
                    ui.checkbox(
                        &mut self.settings.check_updates,
                        "Check for updates at startup",
                    )
                    .on_hover_text(
                        "At most once a day. It asks GitHub for the latest version, so \
                         GitHub sees your IP address, as when you visit its page.",
                    );
                    let checking = self.update_check.is_some();
                    let label = if checking {
                        "Checking for updates…"
                    } else {
                        "Check for updates now"
                    };
                    if ui
                        .add_enabled(!checking, egui::Button::new(label))
                        .clicked()
                    {
                        let ctx = ui.ctx().clone();
                        self.check_for_updates(&ctx, true);
                    }
                    ui.separator();
                    if ui.button("About HeaderCrab…").clicked() {
                        self.about_open = true;
                    }
                });
                let unsaved = self.drafts.len();
                let label = if unsaved > 0 {
                    format!("Save {unsaved} file{}", plural(unsaved))
                } else {
                    "Save".into()
                };
                if ui
                    .add_enabled(unsaved > 0, egui::Button::new(label))
                    .on_hover_text("Ctrl+S")
                    .clicked()
                {
                    self.save_all();
                }
            });
        });
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let loading = self.reading.len();
            let mut parts = vec![format!(
                "{} file{}",
                self.files.len(),
                plural(self.files.len())
            )];
            if self.view.len() != self.files.len() {
                parts.push(format!("{} shown", self.view.len()));
            }
            if !self.selected.is_empty() {
                parts.push(format!("{} selected", self.selected.len()));
            }
            if !self.drafts.is_empty() {
                parts.push(format!("{} unsaved", self.drafts.len()));
            }
            if loading > 0 {
                parts.push(format!("reading {loading}…"));
            }
            ui.label(RichText::new(parts.join("  ·  ")).weak());

            let mut about = false;
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // The version, in the corner; click it for the About box.
                let version = egui::Label::new(
                    RichText::new(concat!("v", env!("CARGO_PKG_VERSION")))
                        .weak()
                        .small(),
                )
                .sense(Sense::click());
                about = ui
                    .add(version)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("About HeaderCrab")
                    .clicked();
                if let Some((version, url)) = &self.newer {
                    let link = ui
                        .link(RichText::new(format!("Update available: {version}")).small())
                        .on_hover_text("Opens the download page");
                    if link.clicked() {
                        let _ = platform::open_url(url);
                    }
                }
                if let Some(status) = &self.status {
                    if status.error || status.at.elapsed() < STATUS_TIMEOUT {
                        ui.add_space(12.0);
                        let color = if status.error {
                            ui.visuals().error_fg_color
                        } else {
                            ui.visuals().text_color()
                        };
                        let response = ui.label(RichText::new(&status.text).color(color));
                        if status.error {
                            response.on_hover_text("Click to dismiss");
                        } else {
                            ui.ctx().request_repaint_after(STATUS_TIMEOUT);
                        }
                    }
                }
            });
            if about {
                self.about_open = true;
            }
        });
        if self.status.as_ref().is_some_and(|s| s.error)
            && ui.input(|i| i.pointer.any_click())
            && ui.ui_contains_pointer()
        {
            self.status = None;
        }
    }

    fn file_list(&mut self, ui: &mut egui::Ui) {
        if self.files.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new("No files open.").weak());
            ui.label(RichText::new("Open a folder, or drag files or a folder here.").weak());
            return;
        }

        self.sort_bar(ui);
        let row_step = ROW_HEIGHT + ui.spacing().item_spacing.y;
        let mut scroll = egui::ScrollArea::vertical().auto_shrink(false);
        if self.scroll_to_focus {
            self.scroll_to_focus = false;
            if let Some(pos) = self.focus.and_then(|f| self.view_pos(f)) {
                let rows = self.visible_rows.clone();
                if pos < rows.start + 1 || pos + 2 > rows.end {
                    let viewport = ui.available_height();
                    let offset = if pos < rows.start + 1 {
                        pos as f32 * row_step
                    } else {
                        (pos as f32 + 1.0) * row_step - viewport
                    };
                    scroll = scroll.vertical_scroll_offset(offset.max(0.0));
                }
            }
        }

        let now = SystemTime::now();
        let mut clicked: Option<(usize, Modifiers)> = None;
        let mut rows_shown: Vec<(usize, egui::Response)> = Vec::new();
        // Also take the modifiers carried by this frame's click events: a quick
        // Shift+click can press and release Shift within a single frame.
        let modifiers = ui.input(|i| {
            i.events.iter().fold(i.modifiers, |acc, event| match event {
                egui::Event::PointerButton { modifiers, .. } => acc | *modifiers,
                _ => acc,
            })
        });
        let output = scroll.show_rows(ui, ROW_HEIGHT, self.view.len(), |ui, rows| {
            for pos in rows.clone() {
                let index = self.view[pos];
                let file = &self.files[index];
                let selected = self.selected.contains(&index);
                let (rect, response) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width(), ROW_HEIGHT),
                    Sense::click(),
                );
                let visuals = ui.visuals();
                if selected {
                    ui.painter()
                        .rect_filled(rect, 3.0, visuals.selection.bg_fill);
                } else if response.hovered() {
                    ui.painter()
                        .rect_filled(rect, 3.0, visuals.widgets.hovered.weak_bg_fill);
                }
                if self.focus == Some(index) && self.selected.len() > 1 {
                    ui.painter().rect_stroke(
                        rect,
                        3.0,
                        visuals.selection.stroke,
                        egui::StrokeKind::Inside,
                    );
                }
                let text_color = if selected {
                    visuals.selection.stroke.color
                } else {
                    visuals.text_color()
                };

                let painter = ui.painter_at(rect);
                let font = FontId::proportional(13.5);
                let mut x = rect.left() + 6.0;
                if self.drafts.contains_key(&file.path) || self.saving.contains(&file.path) {
                    painter.text(
                        egui::pos2(x, rect.center().y),
                        Align2::LEFT_CENTER,
                        "●",
                        FontId::proportional(10.0),
                        Color32::from_rgb(0xF2, 0xB0, 0x1E),
                    );
                }
                x += 12.0;
                if file.kind == MediaKind::Mp4 {
                    let r = painter.text(
                        egui::pos2(x, rect.center().y),
                        Align2::LEFT_CENTER,
                        "▶",
                        FontId::proportional(10.0),
                        visuals.weak_text_color(),
                    );
                    x = r.right() + 4.0;
                }
                let stars = self.current(&file.path).map_or(0, |m| m.rating);
                let stars_width = if stars > 0 { 52.0 } else { 0.0 };
                if stars > 0 {
                    painter.text(
                        egui::pos2(rect.right() - 6.0, rect.center().y),
                        Align2::RIGHT_CENTER,
                        "★".repeat(stars as usize),
                        FontId::proportional(10.0),
                        Color32::from_rgb(0xF2, 0xB0, 0x1E),
                    );
                }
                // The value the list is sorted by, faint, at the right.
                let mut right = rect.right() - 6.0 - stars_width;
                let value = sorting::shown_value(self.sort.by, file, self.current(&file.path), now);
                if let Some(value) = value {
                    let galley = painter.layout_no_wrap(
                        value,
                        FontId::proportional(12.0),
                        visuals.weak_text_color(),
                    );
                    let width = galley.size().x.min(rect.width() * 0.45);
                    let left = right - width;
                    let clip = egui::Rect::from_min_max(
                        egui::pos2(left, rect.top()),
                        egui::pos2(right, rect.bottom()),
                    );
                    let y = rect.center().y - galley.size().y / 2.0;
                    ui.painter_at(clip).galley(
                        egui::pos2(left, y),
                        galley,
                        visuals.weak_text_color(),
                    );
                    right = left - 8.0;
                }
                let text_clip = egui::Rect::from_min_max(
                    egui::pos2(x, rect.top()),
                    egui::pos2(right, rect.bottom()),
                );
                ui.painter_at(text_clip).text(
                    egui::pos2(x, rect.center().y),
                    Align2::LEFT_CENTER,
                    &file.label,
                    font,
                    text_color,
                );
                let response = response.on_hover_text(&file.label);
                if response.clicked() {
                    clicked = Some((index, modifiers));
                }
                rows_shown.push((index, response));
            }
            rows
        });
        self.visible_rows = output.inner;
        if let Some((index, modifiers)) = clicked {
            ui.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
            self.click_row(index, modifiers);
        }

        // Right-click a row: select it (unless it's already part of the
        // selection) and offer undo, copy and paste.
        for (index, response) in rows_shown {
            if response.secondary_clicked() && !self.selected.contains(&index) {
                self.select_only(index);
            }
            response.context_menu(|ui| {
                self.file_menu_items(ui);
                ui.separator();
                self.edit_menu_items(ui);
            });
        }
    }

    /// "Sort by" above the file list.
    fn sort_bar(&mut self, ui: &mut egui::Ui) {
        let before = self.sort;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Sort by").weak());
            let mut by = self.sort.by;
            egui::ComboBox::from_id_salt("sort_by")
                .selected_text(by.label())
                .show_ui(ui, |ui| {
                    for option in SortBy::ALL {
                        ui.selectable_value(&mut by, option, option.label());
                    }
                });
            if by != self.sort.by {
                self.sort = Sort {
                    by,
                    descending: by.descending_by_default(),
                };
            }
            let direction = self.sort.by.direction_label(self.sort.descending);
            if ui
                .button(direction)
                .on_hover_text("Click to reverse the order")
                .clicked()
            {
                self.sort.descending = !self.sort.descending;
            }
        });
        if self.sort != before {
            self.resort();
        }
    }

    fn editor(&mut self, ui: &mut egui::Ui) {
        let paths = self.selected_paths();
        // Moving to other files adds what was typed in the tag and author
        // boxes to the files it was typed for.
        if !self.editor_for.is_empty() && self.editor_for != paths {
            self.commit_typed_lists();
        }
        if paths.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new("Select a file to edit its metadata.").weak());
            return;
        }

        ui.add_space(6.0);
        let heading = if paths.len() == 1 {
            self.files[*self.selected.iter().next().unwrap()]
                .label
                .clone()
        } else {
            format!("{} files selected", paths.len())
        };
        ui.label(RichText::new(heading).strong().size(15.0));
        ui.add_space(4.0);

        let errors: Vec<&String> = paths
            .iter()
            .filter_map(|p| self.load_errors.get(p))
            .collect();
        if !errors.is_empty() {
            ui.colored_label(
                ui.visuals().error_fg_color,
                "Couldn't read this file's metadata:",
            );
            for err in errors {
                ui.label(err);
            }
            return;
        }
        let summary = {
            let metas: Vec<&Metadata> = paths.iter().filter_map(|p| self.current(p)).collect();
            if metas.len() < paths.len() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Reading metadata…");
                });
                return;
            }
            Summary::of(&metas).expect("selection isn't empty")
        };

        if self.editor_for != paths {
            self.editor_for = paths.clone();
            // Each text box keeps its own undo history; it belonged to the
            // previous files, so drop it.
            for id in [title_id(), subject_id(), comment_id()] {
                if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), id) {
                    state.clear_undoer();
                    state.store(ui.ctx(), id);
                }
            }
            let text = |v: &Shared<Option<String>>| v.same().cloned().flatten().unwrap_or_default();
            self.editor = EditorBuffers {
                title: text(&summary.title),
                subject: text(&summary.subject),
                comment: text(&summary.comment),
                tag_input: std::mem::take(&mut self.editor.tag_input),
                author_input: std::mem::take(&mut self.editor.author_input),
            };
        }

        let single = paths.len() == 1;
        let mut patch = MetadataPatch::default();
        let mut discard = false;
        let mut save = false;

        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                let hint = |v: &Shared<Option<String>>| match v {
                    Shared::Mixed => "(multiple values)",
                    Shared::Same(_) => "",
                };

                field_label(ui, "Title");
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.editor.title)
                        .id(title_id())
                        .hint_text(hint(&summary.title))
                        .desired_width(f32::INFINITY),
                );
                if response.changed() {
                    patch.title = Some(self.editor.title.clone());
                }
                // Enter saves, and the cursor stays in the box.
                if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    save = true;
                    response.request_focus();
                }

                field_label(ui, "Rating");
                if let Some(stars) = widgets::stars(ui, &summary.rating) {
                    patch.rating = Some(stars);
                }

                field_label(ui, "Tags");
                match widgets::chip_list(
                    ui,
                    tags_id(),
                    &summary.tags,
                    &mut self.editor.tag_input,
                    "Add a tag and press Enter (Enter again saves)",
                    single,
                    &self.tag_vocab,
                    8,
                    &|tag| self.tag_sets.color_of(tag),
                ) {
                    Some(ListEdit::Add(items)) => patch.add_tags = items,
                    Some(ListEdit::Remove(item)) => patch.remove_tags = vec![item],
                    Some(ListEdit::Reorder(order)) => patch.tags = Some(order),
                    Some(ListEdit::Save) => save = true,
                    None => {}
                }
                if single && summary.tags.common.len() > 1 {
                    ui.label(RichText::new("Drag tags to reorder them.").weak().small());
                }

                field_label(ui, "Authors");
                match widgets::chip_list(
                    ui,
                    authors_id(),
                    &summary.authors,
                    &mut self.editor.author_input,
                    "Add an author and press Enter (Enter again saves)",
                    single,
                    &self.author_vocab,
                    4,
                    &|_| None,
                ) {
                    Some(ListEdit::Add(items)) => patch.add_authors = items,
                    Some(ListEdit::Remove(item)) => patch.remove_authors = vec![item],
                    Some(ListEdit::Reorder(order)) => patch.authors = Some(order),
                    Some(ListEdit::Save) => save = true,
                    None => {}
                }

                field_label(ui, "Subject");
                let (changed, entered) = widgets::completing_text(
                    ui,
                    subject_id(),
                    &mut self.editor.subject,
                    hint(&summary.subject),
                    &self.subject_vocab,
                );
                if changed {
                    patch.subject = Some(self.editor.subject.clone());
                }
                if entered {
                    save = true;
                }

                field_label(ui, "Comments");
                let response = ui.add(
                    egui::TextEdit::multiline(&mut self.editor.comment)
                        .id(comment_id())
                        .hint_text(hint(&summary.comment))
                        .desired_rows(5)
                        .desired_width(f32::INFINITY),
                );
                if response.changed() {
                    patch.comment = Some(self.editor.comment.clone());
                }

                ui.add_space(12.0);
                let selection_dirty = paths.iter().any(|p| self.drafts.contains_key(p));
                ui.horizontal(|ui| {
                    // `|=`: Enter in a box above may already have asked to save.
                    save |= ui
                        .add_enabled(!self.drafts.is_empty(), egui::Button::new("Save"))
                        .on_hover_text("Saves every file with changes (Ctrl+S)")
                        .clicked();
                    discard = ui
                        .add_enabled(selection_dirty, egui::Button::new("Discard changes"))
                        .on_hover_text("Undo unsaved changes to the selected files")
                        .clicked();
                });
            });

        if !patch.is_empty() {
            self.apply(&patch);
        }
        if save {
            self.save_all();
        }
        if discard {
            self.discard_selected();
        }
    }

    fn preview(&mut self, ui: &mut egui::Ui) {
        let Some(focus) = self.focus else {
            ui.centered_and_justified(|ui| {
                if self.files.is_empty() {
                    if ui.button("Open a folder to start").clicked() {
                        self.pick_folder();
                    }
                } else {
                    ui.label(RichText::new("Nothing selected").weak());
                }
            });
            return;
        };
        let file = &self.files[focus];
        if self.preview_for.as_ref() != Some(&file.path) {
            self.preview_view.reset();
            self.preview_for = Some(file.path.clone());
        }

        if let Some(preview) = self.previews.get(&file.path) {
            let rect = ui.available_rect_before_wrap();
            self.preview_view
                .show(ui, &preview.texture, preview.original_size);

            let info = format!(
                "{} × {}  ·  {}  ·  {}",
                preview.original_size[0],
                preview.original_size[1],
                sorting::human_size(preview.file_size),
                if file.kind == MediaKind::Mp4 {
                    "video frame".to_string()
                } else {
                    self.preview_view.zoom_label()
                }
            );
            let painter = ui.painter_at(rect);
            let galley = painter.layout_no_wrap(info, FontId::proportional(12.0), Color32::WHITE);
            let pos = rect.left_bottom() + Vec2::new(8.0, -8.0 - galley.size().y);
            painter.rect_filled(
                egui::Rect::from_min_size(pos, galley.size()).expand(4.0),
                4.0,
                Color32::from_black_alpha(150),
            );
            painter.galley(pos, galley, Color32::WHITE);

            if file.kind == MediaKind::Mp4 {
                let button_rect = egui::Rect::from_min_size(
                    rect.right_top() + Vec2::new(-140.0, 8.0),
                    Vec2::new(132.0, 28.0),
                );
                if ui
                    .put(button_rect, egui::Button::new("▶ Open in player"))
                    .clicked()
                {
                    if let Err(err) = platform::open_in_default_app(&file.path) {
                        self.set_status(format!("Couldn't open the video: {err}"), true);
                    }
                }
            }
        } else if let Some(err) = self.preview_errors.get(&file.path) {
            ui.centered_and_justified(|ui| {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    format!("Couldn't show a preview: {err}"),
                );
            });
        } else {
            ui.centered_and_justified(|ui| {
                ui.spinner();
            });
        }
    }

    fn unsaved_dialog(&mut self, ctx: &egui::Context) {
        let Some(pending) = &self.pending else {
            return;
        };
        let action = match pending {
            Pending::Close => "closing",
            Pending::Open(_) => "opening other files",
        };
        let count = self.drafts.len() + self.saving.len();
        let mut choice = None;
        let modal = egui::Modal::new(Id::unique("unsaved")).show(ctx, |ui| {
            ui.set_max_width(360.0);
            ui.label(RichText::new("Save your changes?").strong().size(16.0));
            ui.add_space(4.0);
            ui.label(format!(
                "{count} file{} {} unsaved changes. Save them before {action}?",
                plural(count),
                if count == 1 { "has" } else { "have" }
            ));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button("Save").clicked() {
                    choice = Some(UnsavedChoice::Save);
                }
                if ui.button("Don't save").clicked() {
                    choice = Some(UnsavedChoice::Discard);
                }
                if ui.button("Cancel").clicked() {
                    choice = Some(UnsavedChoice::Cancel);
                }
            });
        });
        if modal.should_close() && choice.is_none() {
            choice = Some(UnsavedChoice::Cancel);
        }

        match choice {
            Some(UnsavedChoice::Save) => {
                self.after_save = self.pending.take();
                self.save_all();
            }
            Some(UnsavedChoice::Discard) => {
                self.drafts.clear();
                if let Some(pending) = self.pending.take() {
                    self.run_pending(ctx, pending);
                }
            }
            Some(UnsavedChoice::Cancel) => self.pending = None,
            None => {}
        }
    }

    /// Asks GitHub for the latest version, in the background. `asked`: the
    /// user asked, so say what came of it (an automatic check only speaks up
    /// when there's a new version).
    fn check_for_updates(&mut self, ctx: &egui::Context, asked: bool) {
        if self.update_check.is_some() {
            return;
        }
        self.update_check = Some((updates::start(ctx.clone()), asked));
        self.settings.last_update_check = unix_now();
        if asked {
            self.set_status("Checking for updates…".into(), false);
        }
    }

    fn receive_update_check(&mut self) {
        let Some((receiver, asked)) = &self.update_check else {
            return;
        };
        let asked = *asked;
        let outcome = match receiver.try_recv() {
            Ok(outcome) => outcome,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                updates::Outcome::Failed("the check stopped".into())
            }
        };
        self.update_check = None;
        match outcome {
            updates::Outcome::Newer { version, url } => {
                if asked {
                    self.set_status(
                        format!(
                            "HeaderCrab {version} is out: see \"Update available\" in the corner."
                        ),
                        false,
                    );
                }
                self.newer = Some((version, url));
            }
            updates::Outcome::UpToDate if asked => self.set_status(
                format!("You have the latest version ({}).", updates::VERSION),
                false,
            ),
            updates::Outcome::Failed(err) if asked => {
                self.set_status(format!("Couldn't check for updates: {err}"), true);
            }
            _ => {}
        }
    }

    /// Says when HeaderCrab crashed, now or last time, and where the log is.
    fn crash_dialog(&mut self, ctx: &egui::Context) {
        if !self.crash_notice && crash::crashed_now() {
            self.crash_notice = true;
            self.crash_this_run = true;
        }
        if !self.crash_notice {
            return;
        }
        let mut close = false;
        let modal = egui::Modal::new(Id::unique("crash")).show(ctx, |ui| {
            ui.set_width(420.0);
            let (title, text) = if self.crash_this_run {
                (
                    "Something went wrong",
                    "Part of HeaderCrab stopped working. Save what you can, then restart it.",
                )
            } else {
                ("HeaderCrab closed unexpectedly last time", "")
            };
            ui.label(RichText::new(title).strong().size(16.0));
            ui.add_space(4.0);
            if !text.is_empty() {
                ui.label(text);
            }
            ui.label(
                "What went wrong is written in a log file. Attaching it to a report on \
                 GitHub helps get it fixed.",
            );
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button("Open the log").clicked() {
                    if let Some(path) = crash::log_path() {
                        if let Err(err) = platform::open_in_default_app(&path) {
                            self.set_status(format!("Couldn't open the log: {err}"), true);
                        }
                    }
                }
                if ui.button("Report on GitHub").clicked() {
                    let _ =
                        platform::open_url("https://github.com/VB6Enjoyer/headercrab/issues/new");
                }
                if ui
                    .button("Close")
                    .on_hover_text("Closes this and deletes the log")
                    .clicked()
                {
                    close = true;
                }
            });
        });
        if close || modal.should_close() {
            crash::forget();
            self.crash_notice = false;
            self.crash_this_run = false;
        }
    }

    /// Version, build date, author and the no-copyright notice.
    fn about_dialog(&mut self, ctx: &egui::Context) {
        if !self.about_open {
            return;
        }
        let texture = self
            .about_icon
            .get_or_insert_with(|| {
                let rgba = icon::rgba(64).unwrap_or_else(|| vec![0; 64 * 64 * 4]);
                let image = egui::ColorImage::from_rgba_unmultiplied([64, 64], &rgba);
                ctx.load_texture("about_icon", image, TextureOptions::LINEAR)
            })
            .clone();
        let mut close = false;
        let modal = egui::Modal::new(Id::unique("about")).show(ctx, |ui| {
            ui.set_width(400.0);
            ui.horizontal(|ui| {
                ui.add(egui::Image::new(egui::load::SizedTexture::new(
                    texture.id(),
                    Vec2::splat(56.0),
                )));
                ui.vertical(|ui| {
                    ui.label(RichText::new("HeaderCrab").strong().size(20.0));
                    ui.label(format!(
                        "Version {}, built {}",
                        env!("CARGO_PKG_VERSION"),
                        env!("HEADERCRAB_BUILD_DATE")
                    ));
                    ui.label("Made by VB6Enjoyer");
                });
            });
            ui.add_space(8.0);
            ui.label(
                "Edits the title, subject, rating, tags, comments and authors of JPG and \
                 MP4 files, where Windows Explorer reads them, so Explorer can sort and \
                 search by them.",
            );
            let repository = "https://github.com/VB6Enjoyer/headercrab";
            if ui
                .link("github.com/VB6Enjoyer/headercrab")
                .on_hover_text(repository)
                .clicked()
            {
                let _ = platform::open_url(repository);
            }
            ui.separator();
            ui.label(RichText::new("No copyright").strong());
            ui.label(
                "HeaderCrab is free and unencumbered software released into the public \
                 domain (The Unlicense). Feel free to copy the code, change it, share it \
                 or sell it, for any purpose, with or without credit. No permission needed.",
            );
            ui.add_space(10.0);
            if ui.button("Close").clicked() {
                close = true;
            }
        });
        if close || modal.should_close() {
            self.about_open = false;
        }
    }

    /// While files are dragged over the window: what dropping them does.
    fn drop_overlay(&self, ctx: &egui::Context) {
        let hovered: Vec<Option<PathBuf>> =
            ctx.input(|i| i.raw.hovered_files.iter().map(|f| f.path.clone()).collect());
        if hovered.is_empty() {
            return;
        }
        let paths: Vec<&PathBuf> = hovered.iter().flatten().collect();
        let folders = paths.iter().filter(|p| p.is_dir()).count();
        let media = paths
            .iter()
            .filter(|p| !p.is_dir() && MediaKind::from_path(p).is_some())
            .count();
        let detail = match (folders, media) {
            _ if paths.is_empty() => String::new(),
            (1, 0) => {
                let name = paths
                    .iter()
                    .find(|p| p.is_dir())
                    .and_then(|p| p.file_name())
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                format!("Opens the folder \"{name}\"")
            }
            (0, 0) => "None of these are JPGs, MP4s or folders.".into(),
            (0, n) => format!("Opens {n} file{}", plural(n)),
            (f, 0) => format!("Opens the files in {f} folders together"),
            (f, n) => format!(
                "Opens {n} file{} and the files in {f} folder{} together",
                plural(n),
                plural(f)
            ),
        };

        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            Id::unique("drop_overlay"),
        ));
        let rect = ctx.content_rect();
        let accent = ctx.global_style().visuals.selection.bg_fill;
        painter.rect_filled(rect, 0.0, Color32::from_black_alpha(170));
        painter.rect_stroke(
            rect.shrink(16.0),
            12.0,
            egui::Stroke::new(3.0, accent),
            egui::StrokeKind::Inside,
        );
        let center = rect.center();
        painter.text(
            center - Vec2::new(0.0, 18.0),
            Align2::CENTER_CENTER,
            "Drop to open",
            FontId::proportional(28.0),
            Color32::WHITE,
        );
        let mut lines = vec![detail];
        if self.has_unsaved() {
            lines.push("You'll be asked about your unsaved changes first.".into());
        }
        painter.text(
            center + Vec2::new(0.0, 22.0),
            Align2::CENTER_TOP,
            lines.join(
                "
",
            ),
            FontId::proportional(15.0),
            Color32::from_gray(220),
        );
    }

    fn update_title(&mut self, ctx: &egui::Context) {
        if !self.title_dirty {
            return;
        }
        self.title_dirty = false;
        let title = match &self.source {
            Source::Folder(folder) => format!(
                "{} — HeaderCrab",
                folder.file_name().map_or_else(
                    || folder.display().to_string(),
                    |n| n.to_string_lossy().into_owned()
                )
            ),
            Source::Files => "Files — HeaderCrab".into(),
            Source::Nothing => "HeaderCrab".into(),
        };
        ctx.send_viewport_cmd(ViewportCommand::Title(title));
    }
}

impl eframe::App for HeaderCrabApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.process_responses(&ctx);
        self.receive_update_check();
        self.handle_input(&ctx);
        self.update_previews();
        self.update_vocabulary();
        self.update_title(&ctx);

        egui::Panel::top("toolbar").show(ui, |ui| {
            ui.add_space(4.0);
            self.toolbar(ui);
            ui.add_space(2.0);
        });
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        egui::Panel::left("files")
            .resizable(true)
            .default_size(260.0)
            .min_size(160.0)
            .show(ui, |ui| self.file_list(ui));
        let editor = if self.settings.preview_left {
            egui::Panel::right("editor")
        } else {
            egui::Panel::left("editor")
        };
        editor
            .resizable(true)
            .default_size(340.0)
            .min_size(260.0)
            .show(ui, |ui| self.editor(ui));
        if self.tag_sets.shown {
            let selection = self.selected_tags();
            let folder = match &self.source {
                Source::Folder(folder) => Some(folder.clone()),
                _ => None,
            };
            let action = egui::Panel::bottom("tag_sets")
                .resizable(true)
                .default_size(190.0)
                .min_size(80.0)
                .show(ui, |ui| {
                    self.tag_sets
                        .show(ui, selection.as_ref(), folder.as_deref(), &self.tag_vocab)
                })
                .inner;
            if let Some(action) = action {
                self.tag_set_action(action, selection.as_ref());
            }
        }
        egui::CentralPanel::default().show(ui, |ui| self.preview(ui));

        if let Some(paths) = self.library.show(&ctx) {
            self.request_open(OpenRequest::Files(paths));
        }
        if self.tag_manager.open {
            let (drafts, saved) = (&self.drafts, &self.saved);
            let metas: Vec<&Metadata> = self
                .files
                .iter()
                .filter_map(|f| drafts.get(&f.path).or_else(|| saved.get(&f.path)))
                .collect();
            // Files that couldn't be read never will be; don't wait for them.
            let failed = self
                .files
                .iter()
                .filter(|f| self.load_errors.contains_key(&f.path))
                .count();
            let loading = self.files.len().saturating_sub(metas.len() + failed);
            if let Some(rename) = self.tag_manager.show(&ctx, &metas, loading) {
                self.rename_everywhere(rename);
            }
        }
        self.unsaved_dialog(&ctx);
        self.rename_dialog(&ctx);
        self.about_dialog(&ctx);
        self.crash_dialog(&ctx);
        self.drop_overlay(&ctx);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        let flag = |b: bool| if b { "true" } else { "false" }.to_string();
        storage.set_string("preview_left", flag(self.settings.preview_left));
        storage.set_string("keep_date", flag(self.settings.keep_date));
        storage.set_string("recursive", flag(self.settings.recursive));
        storage.set_string("tag_history", self.tag_vocab.to_storage());
        storage.set_string("author_history", self.author_vocab.to_storage());
        storage.set_string("subject_history", self.subject_vocab.to_storage());
        let (sets, active) = self.tag_sets.to_storage();
        storage.set_string("tag_sets", sets);
        storage.set_string("tag_set_active", active);
        storage.set_string("tag_sets_shown", flag(self.tag_sets.shown));
        storage.set_string("keep_tags_sorted", flag(self.tag_sets.keep_sorted));
        storage.set_string("sort_by", self.sort.by.key().to_string());
        storage.set_string("sort_descending", flag(self.sort.descending));
        let recent: Vec<String> = self
            .settings
            .recent_moves
            .iter()
            .map(|f| f.to_string_lossy().into_owned())
            .collect();
        storage.set_string("recent_moves", recent.join("\n"));
        storage.set_string("check_updates", flag(self.settings.check_updates));
        storage.set_string(
            "last_update_check",
            self.settings.last_update_check.to_string(),
        );
        if let Some(folder) = &self.settings.last_folder {
            storage.set_string("last_folder", folder.to_string_lossy().into_owned());
        }
    }
}

fn title_id() -> Id {
    Id::unique("title")
}

fn subject_id() -> Id {
    Id::unique("subject")
}

fn comment_id() -> Id {
    Id::unique("comment")
}

fn tags_id() -> Id {
    Id::unique("tags")
}

fn authors_id() -> Id {
    Id::unique("authors")
}

fn field_label(ui: &mut egui::Ui, text: &str) {
    ui.add_space(8.0);
    ui.label(RichText::new(text).weak().small());
}

/// The text field an edit types into, if that's all it does. Typing in one
/// field merges into a single undo step.
fn typing_field(patch: &MetadataPatch) -> Option<Field> {
    let only_text = patch.rating.is_none()
        && patch.tags.is_none()
        && patch.authors.is_none()
        && patch.add_tags.is_empty()
        && patch.remove_tags.is_empty()
        && patch.add_authors.is_empty()
        && patch.remove_authors.is_empty();
    match (&patch.title, &patch.subject, &patch.comment) {
        (Some(_), None, None) if only_text => Some(Field::Title),
        (None, Some(_), None) if only_text => Some(Field::Subject),
        (None, None, Some(_)) if only_text => Some(Field::Comment),
        _ => None,
    }
}

/// A short description of an edit, for the undo menu and status line.
fn describe(patch: &MetadataPatch) -> String {
    let names = |items: &[String]| {
        items
            .iter()
            .map(|i| format!("\u{201c}{i}\u{201d}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut parts = Vec::new();
    if patch.title.is_some() {
        parts.push("Edit title".to_string());
    }
    if patch.subject.is_some() {
        parts.push("Edit subject".to_string());
    }
    if patch.comment.is_some() {
        parts.push("Edit comments".to_string());
    }
    if let Some(stars) = patch.rating {
        parts.push(match stars {
            0 => "Clear rating".to_string(),
            1 => "Rate 1 star".to_string(),
            n => format!("Rate {n} stars"),
        });
    }
    if patch.tags.is_some() {
        parts.push("Reorder tags".to_string());
    }
    if patch.authors.is_some() {
        parts.push("Reorder authors".to_string());
    }
    for (items, one, many) in [
        (&patch.add_tags, "Add tag", "Add tags"),
        (&patch.remove_tags, "Remove tag", "Remove tags"),
        (&patch.add_authors, "Add author", "Add authors"),
        (&patch.remove_authors, "Remove author", "Remove authors"),
    ] {
        if !items.is_empty() {
            let verb = if items.len() == 1 { one } else { many };
            parts.push(format!("{verb} {}", names(items)));
        }
    }
    if parts.is_empty() {
        "Edit".into()
    } else {
        parts.join(", ")
    }
}

/// Copied metadata as readable text, for pasting into other programs.
fn metadata_as_text(m: &Metadata) -> String {
    let mut lines = Vec::new();
    let mut add = |name: &str, value: String| {
        if !value.is_empty() {
            lines.push(format!("{name}: {value}"));
        }
    };
    add("Title", m.title.clone().unwrap_or_default());
    add("Subject", m.subject.clone().unwrap_or_default());
    add(
        "Rating",
        if m.rating > 0 {
            format!("{} / 5", m.rating)
        } else {
            String::new()
        },
    );
    add("Tags", m.tags.join("; "));
    add("Authors", m.authors.join("; "));
    add("Comments", m.comment.clone().unwrap_or_default());
    lines.join("\n")
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// " (and 2 more)" after the first of several problems.
fn and_more(count: usize) -> String {
    if count > 1 {
        format!(" (and {} more)", count - 1)
    } else {
        String::new()
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

/// Adds a system font with Japanese/CJK glyphs as a fallback.
fn setup_fonts(ctx: &egui::Context) {
    let Some(bytes) = platform::cjk_font_candidates()
        .into_iter()
        .find_map(|path| std::fs::read(path).ok())
    else {
        return;
    };
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "cjk".into(),
        std::sync::Arc::new(egui::FontData::from_owned(bytes)),
    );
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        fonts.families.entry(family).or_default().push("cjk".into());
    }
    ctx.set_fonts(fonts);
}
