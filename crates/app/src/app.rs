//! The main window: file list, preview and metadata editor.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, Color32, FontId, Id, Key, Layout, Modifiers, RichText, Sense,
    TextureHandle, TextureOptions, Vec2, ViewportCommand,
};
use headercrab_core::{MediaKind, Metadata, MetadataPatch, Shared, Summary, WriteOptions};

use crate::images::ImageLoader;
use crate::platform;
use crate::preview::PreviewView;
use crate::scan::{self, FileEntry};
use crate::widgets::{self, ListEdit};
use crate::worker::{MetadataWorker, Response};

/// Neighbours (each side) decoded ahead of time, and kept in memory.
const PRELOAD_AROUND: usize = 2;
const KEEP_AROUND: usize = 4;
const ROW_HEIGHT: f32 = 22.0;
const STATUS_TIMEOUT: Duration = Duration::from_secs(6);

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
    last_folder: Option<PathBuf>,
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
    /// Files saved since the current batch of saves began, for the status line.
    saved_batch: usize,

    previews: HashMap<PathBuf, Preview>,
    preview_errors: HashMap<PathBuf, String>,
    preview_view: PreviewView,
    preview_for: Option<PathBuf>,
    preview_focus: Option<usize>,

    editor: EditorBuffers,
    editor_for: Vec<PathBuf>,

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
            last_folder: get("last_folder").map(PathBuf::from),
        };

        let mut app = HeaderCrabApp {
            meta: MetadataWorker::start(cc.egui_ctx.clone()),
            images: ImageLoader::start(cc.egui_ctx.clone()),
            settings,
            source: Source::Nothing,
            files: Vec::new(),
            known: HashSet::new(),
            filter: String::new(),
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
            saved_batch: 0,
            previews: HashMap::new(),
            preview_errors: HashMap::new(),
            preview_view: PreviewView::default(),
            preview_for: None,
            preview_focus: None,
            editor: EditorBuffers::default(),
            editor_for: Vec::new(),
            status: None,
            pending: None,
            after_save: None,
            allow_close: false,
            title_dirty: true,
        };
        if let Some(path) = initial {
            if path.is_dir() {
                app.open(OpenRequest::Folder(path));
            } else {
                app.open(OpenRequest::Files(vec![path]));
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

        self.meta.new_generation();
        self.source = source;
        self.known = files.iter().map(|f| f.path.clone()).collect();
        self.files = files;
        self.saved.clear();
        self.load_errors.clear();
        self.drafts.clear();
        self.previews.clear();
        self.preview_errors.clear();
        self.preview_for = None;
        self.preview_focus = None;
        self.editor_for.clear();
        self.selected.clear();
        self.anchor = None;
        self.focus = None;
        self.title_dirty = true;
        self.rebuild_view();

        for file in &self.files {
            self.meta.read(file.path.clone(), false);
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

    fn rescan(&mut self) {
        if let Source::Folder(folder) = &self.source {
            let folder = folder.clone();
            self.request_open(OpenRequest::Folder(folder));
        }
    }

    // ----- Selection -----

    fn rebuild_view(&mut self) {
        let needle = self.filter.trim().to_lowercase();
        self.view = (0..self.files.len())
            .filter(|&i| {
                if needle.is_empty() {
                    return true;
                }
                let file = &self.files[i];
                file.label.to_lowercase().contains(&needle)
                    || self.current(&file.path).is_some_and(|m| {
                        m.tags
                            .iter()
                            .chain(&m.authors)
                            .any(|t| t.to_lowercase().contains(&needle))
                            || [&m.title, &m.subject]
                                .into_iter()
                                .flatten()
                                .any(|t| t.to_lowercase().contains(&needle))
                    })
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

    /// Applies an edit to every selected file.
    fn apply(&mut self, patch: &MetadataPatch) {
        for path in self.selected_paths() {
            let Some(saved) = self.saved.get(&path) else {
                continue;
            };
            let mut draft = self.drafts.get(&path).unwrap_or(saved).clone();
            if let Err(err) = draft.apply(patch) {
                self.set_status(err.to_string(), true);
                return;
            }
            if &draft == saved {
                self.drafts.remove(&path);
            } else {
                self.drafts.insert(path, draft);
            }
        }
    }

    fn save_all(&mut self) {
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
        for path in self.selected_paths() {
            self.drafts.remove(&path);
        }
        self.editor_for.clear();
    }

    fn process_responses(&mut self, ctx: &egui::Context) {
        let mut finished = false;
        while let Some(response) = self.meta.try_recv() {
            match response {
                Response::Loaded(path, result) => {
                    if !self.known.contains(&path) {
                        continue;
                    }
                    match result {
                        Ok(metadata) => {
                            self.saved.insert(path, metadata);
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
            self.meta.read(focused, true);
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
                self.request_open(OpenRequest::Files(dropped));
            }
        }

        if self.pending.is_some() {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S)) {
            self.save_all();
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::O)) {
            self.pick_folder();
        }

        let typing = ctx.memory(|m| m.focused().is_some());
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
    }

    // ----- UI -----

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui.button("Open folder…").on_hover_text("Ctrl+O").clicked() {
                self.pick_folder();
            }
            if ui
                .checkbox(&mut self.settings.recursive, "Include subfolders")
                .changed()
            {
                self.rescan();
            }
            ui.separator();
            let filter = ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .hint_text("Filter by name, tag, author…")
                    .desired_width(240.0),
            );
            if filter.changed() {
                self.rebuild_view();
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.menu_button("Settings", |ui| {
                    ui.checkbox(&mut self.settings.preview_left, "Preview on the left");
                    ui.checkbox(
                        &mut self.settings.keep_date,
                        "Keep \"Date modified\" when saving",
                    );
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
            let loading = self
                .files
                .len()
                .saturating_sub(self.saved.len() + self.load_errors.len());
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

            if let Some(status) = &self.status {
                if status.error || status.at.elapsed() < STATUS_TIMEOUT {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let color = if status.error {
                            ui.visuals().error_fg_color
                        } else {
                            ui.visuals().text_color()
                        };
                        let response = ui.label(RichText::new(&status.text).color(color));
                        if status.error {
                            response.on_hover_text("Click to dismiss");
                        }
                    });
                    if !status.error {
                        ui.ctx().request_repaint_after(STATUS_TIMEOUT);
                    }
                }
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

        let mut clicked: Option<(usize, Modifiers)> = None;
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
                let text_clip = egui::Rect::from_min_max(
                    egui::pos2(x, rect.top()),
                    egui::pos2(rect.right() - 6.0 - stars_width, rect.bottom()),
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
    }

    fn editor(&mut self, ui: &mut egui::Ui) {
        let paths = self.selected_paths();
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
                        .hint_text(hint(&summary.title))
                        .desired_width(f32::INFINITY),
                );
                if response.changed() {
                    patch.title = Some(self.editor.title.clone());
                }

                field_label(ui, "Rating");
                if let Some(stars) = widgets::stars(ui, &summary.rating) {
                    patch.rating = Some(stars);
                }

                field_label(ui, "Tags");
                match widgets::chip_list(
                    ui,
                    Id::unique("tags"),
                    &summary.tags,
                    &mut self.editor.tag_input,
                    "Add a tag and press Enter",
                    single,
                ) {
                    Some(ListEdit::Add(items)) => patch.add_tags = items,
                    Some(ListEdit::Remove(item)) => patch.remove_tags = vec![item],
                    Some(ListEdit::Reorder(order)) => patch.tags = Some(order),
                    None => {}
                }
                if single && summary.tags.common.len() > 1 {
                    ui.label(RichText::new("Drag tags to reorder them.").weak().small());
                }

                field_label(ui, "Authors");
                match widgets::chip_list(
                    ui,
                    Id::unique("authors"),
                    &summary.authors,
                    &mut self.editor.author_input,
                    "Add an author and press Enter",
                    single,
                ) {
                    Some(ListEdit::Add(items)) => patch.add_authors = items,
                    Some(ListEdit::Remove(item)) => patch.remove_authors = vec![item],
                    Some(ListEdit::Reorder(order)) => patch.authors = Some(order),
                    None => {}
                }

                field_label(ui, "Subject");
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.editor.subject)
                        .hint_text(hint(&summary.subject))
                        .desired_width(f32::INFINITY),
                );
                if response.changed() {
                    patch.subject = Some(self.editor.subject.clone());
                }

                field_label(ui, "Comments");
                let response = ui.add(
                    egui::TextEdit::multiline(&mut self.editor.comment)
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
                    save = ui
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
                human_size(preview.file_size),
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
        self.handle_input(&ctx);
        self.update_previews();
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
        egui::CentralPanel::default().show(ui, |ui| self.preview(ui));

        self.unsaved_dialog(&ctx);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        let flag = |b: bool| if b { "true" } else { "false" }.to_string();
        storage.set_string("preview_left", flag(self.settings.preview_left));
        storage.set_string("keep_date", flag(self.settings.keep_date));
        storage.set_string("recursive", flag(self.settings.recursive));
        if let Some(folder) = &self.settings.last_folder {
            storage.set_string("last_folder", folder.to_string_lossy().into_owned());
        }
    }
}

fn field_label(ui: &mut egui::Ui, text: &str) {
    ui.add_space(8.0);
    ui.label(RichText::new(text).weak().small());
}

fn plural(n: usize) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

fn human_size(bytes: u64) -> String {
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
