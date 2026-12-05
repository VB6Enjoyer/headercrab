//! The library: every file HeaderCrab has read, indexed in a background
//! thread, and the window to search it across folders.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};

use eframe::egui::{self, RichText};
use headercrab_core::{Metadata, Query};
use headercrab_index::{Found, Index};

/// The most files a search lists (and opens).
const MAX_HITS: usize = 2000;

enum Message {
    Update(Vec<(PathBuf, Metadata)>),
    Prune {
        folder: PathBuf,
        recursive: bool,
        present: Vec<PathBuf>,
    },
    Search {
        id: u64,
        query: String,
    },
}

enum Event {
    Found { id: u64, found: Found },
    Error(String),
}

/// The index, run on its own thread so the window never waits for it.
pub struct Library {
    messages: Sender<Message>,
    events: Receiver<Event>,
    window: SearchWindow,
}

#[derive(Default)]
struct SearchWindow {
    open: bool,
    focus: bool,
    query: String,
    /// The search waiting for an answer.
    waiting: Option<u64>,
    next_id: u64,
    found: Option<Found>,
    error: Option<String>,
}

impl Library {
    /// Starts the index thread on the database at `db` (`None` if there's
    /// nowhere to keep it, which disables the library).
    pub fn start(ctx: egui::Context, db: Option<PathBuf>) -> Library {
        let (messages, inbox) = mpsc::channel();
        let (outbox, events) = mpsc::channel();
        std::thread::Builder::new()
            .name("library".into())
            .spawn(move || run(db, inbox, outbox, ctx))
            .expect("couldn't start the library thread");
        Library {
            messages,
            events,
            window: SearchWindow::default(),
        }
    }

    /// Records files as read or saved.
    pub fn update(&self, files: Vec<(PathBuf, Metadata)>) {
        if !files.is_empty() {
            let _ = self.messages.send(Message::Update(files));
        }
    }

    /// Forgets indexed files in `folder` that aren't in it any more.
    pub fn prune(&self, folder: &Path, recursive: bool, present: Vec<PathBuf>) {
        let _ = self.messages.send(Message::Prune {
            folder: folder.to_path_buf(),
            recursive,
            present,
        });
    }

    pub fn show_window(&mut self) {
        self.window.open = true;
        self.window.focus = true;
        self.search();
    }

    fn search(&mut self) {
        let id = self.window.next_id;
        self.window.next_id += 1;
        self.window.waiting = Some(id);
        let _ = self.messages.send(Message::Search {
            id,
            query: self.window.query.clone(),
        });
    }

    fn receive(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Found { id, found } => {
                    if self.window.waiting == Some(id) {
                        self.window.waiting = None;
                    }
                    self.window.found = Some(found);
                    self.window.error = None;
                }
                Event::Error(err) => {
                    self.window.waiting = None;
                    self.window.error = Some(err);
                }
            }
        }
    }

    /// Shows the search window if it's open. Returns files to open.
    pub fn show(&mut self, ctx: &egui::Context) -> Option<Vec<PathBuf>> {
        self.receive();
        if !self.window.open {
            return None;
        }
        let mut open = true;
        let mut chosen = None;
        let mut search = false;
        egui::Window::new("Search all folders")
            .open(&mut open)
            .default_size([560.0, 520.0])
            .collapsible(false)
            .show(ctx, |ui| {
                let w = &mut self.window;
                ui.label(
                    RichText::new(
                        "Searches every folder you've opened in HeaderCrab, using the same terms as the \
                         filter box (hover over it for the list). Plain words also match folder names.",
                    )
                    .weak(),
                );
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut w.query)
                        .hint_text("tag:smug -tag:pov rating>=4")
                        .desired_width(f32::INFINITY),
                );
                if w.focus {
                    edit.request_focus();
                    w.focus = false;
                }
                search = edit.changed();

                if let Some(err) = &w.error {
                    ui.colored_label(ui.visuals().error_fg_color, err);
                }
                let Some(found) = &w.found else {
                    ui.label(RichText::new("Searching…").weak());
                    return;
                };
                ui.horizontal(|ui| {
                    let mut text = format!(
                        "{} match{} in {} indexed file{}",
                        found.matches,
                        if found.matches == 1 { "" } else { "es" },
                        found.indexed,
                        if found.indexed == 1 { "" } else { "s" },
                    );
                    if found.matches > found.hits.len() {
                        text.push_str(&format!(" (showing the first {})", found.hits.len()));
                    }
                    if w.waiting.is_some() {
                        text.push_str("  ·  searching…");
                    }
                    ui.label(RichText::new(text).weak());
                });
                if found.indexed == 0 {
                    ui.label("Nothing indexed yet: files are added as you open folders.");
                    return;
                }
                let open_label = format!(
                    "Open {} file{}",
                    found.hits.len(),
                    if found.hits.len() == 1 { "" } else { "s" }
                );
                if ui
                    .add_enabled(!found.hits.is_empty(), egui::Button::new(open_label))
                    .on_hover_text("Shows these files in the main window, to view and edit them")
                    .clicked()
                {
                    chosen = Some(found.hits.iter().map(|h| h.path.clone()).collect());
                }
                ui.separator();
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show_rows(ui, 20.0, found.hits.len(), |ui, rows| {
                        for hit in &found.hits[rows] {
                            ui.horizontal(|ui| {
                                let name = hit
                                    .path
                                    .file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .unwrap_or_default();
                                ui.label(name).on_hover_text(hit.path.display().to_string());
                                if hit.metadata.rating > 0 {
                                    ui.label(
                                        RichText::new("★".repeat(hit.metadata.rating.into()))
                                            .color(egui::Color32::from_rgb(0xF2, 0xB0, 0x1E))
                                            .small(),
                                    );
                                }
                                if let Some(folder) = hit.path.parent() {
                                    ui.label(RichText::new(folder.display().to_string()).weak().small());
                                }
                            });
                        }
                    });
            });
        self.window.open = open;
        if search {
            self.search();
        }
        if chosen.is_some() {
            self.window.open = false;
        }
        chosen
    }
}

fn run(db: Option<PathBuf>, inbox: Receiver<Message>, outbox: Sender<Event>, ctx: egui::Context) {
    let opened = match &db {
        Some(path) => Index::open(path),
        None => Err(headercrab_core::Error::Backend(
            "there's no folder to keep the library index in".into(),
        )),
    };
    let mut index = match opened {
        Ok(index) => Some(index),
        Err(err) => {
            let _ = outbox.send(Event::Error(format!("The library isn't available: {err}")));
            None
        }
    };

    while let Ok(first) = inbox.recv() {
        // Handle everything queued at once: all updates in one transaction,
        // and only the latest search.
        let mut updates = Vec::new();
        let mut prunes = Vec::new();
        let mut search = None;
        for message in std::iter::once(first).chain(inbox.try_iter()) {
            match message {
                Message::Update(files) => updates.extend(files),
                Message::Prune {
                    folder,
                    recursive,
                    present,
                } => prunes.push((folder, recursive, present)),
                Message::Search { id, query } => search = Some((id, query)),
            }
        }
        let Some(index) = index.as_mut() else {
            if let Some((_, _)) = search {
                let _ = outbox.send(Event::Error("The library isn't available.".into()));
                ctx.request_repaint();
            }
            continue;
        };
        let mut result = index.update(&updates);
        for (folder, recursive, present) in prunes {
            result = result.and(index.prune_folder(&folder, recursive, &present).map(drop));
        }
        if let Err(err) = result {
            let _ = outbox.send(Event::Error(err.to_string()));
        }
        if let Some((id, query)) = search {
            let event = match index.search(&Query::parse(&query), MAX_HITS) {
                Ok(found) => Event::Found { id, found },
                Err(err) => Event::Error(err.to_string()),
            };
            let _ = outbox.send(event);
            ctx.request_repaint();
        }
    }
}
