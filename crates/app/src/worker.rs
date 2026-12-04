//! A background thread that reads and writes metadata, so slow disks or
//! big folders never freeze the window.

use std::path::PathBuf;

use eframe::egui;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;

use headercrab_core::{Field, Metadata, WriteOptions};

use crate::platform;

enum Request {
    /// Reads from an older folder are skipped once a new one is opened.
    Read { path: PathBuf, generation: u64 },
    Write {
        path: PathBuf,
        metadata: Metadata,
        fields: Vec<Field>,
        options: WriteOptions,
    },
}

pub enum Response {
    Loaded(PathBuf, Result<Metadata, String>),
    /// After a successful save, the metadata as read back from disk.
    Saved(PathBuf, Result<Metadata, String>),
}

pub struct MetadataWorker {
    /// Saves and the files the user is looking at; always handled first.
    urgent: Sender<Request>,
    /// Background loading of the whole folder.
    bulk: Sender<Request>,
    responses: Receiver<Response>,
    generation: Arc<AtomicU64>,
}

impl MetadataWorker {
    pub fn start(ctx: egui::Context) -> Self {
        let (urgent, urgent_rx) = mpsc::channel();
        let (bulk, bulk_rx) = mpsc::channel();
        let (response_tx, responses) = mpsc::channel();
        let generation = Arc::new(AtomicU64::new(0));
        let current = Arc::clone(&generation);

        std::thread::Builder::new()
            .name("metadata".into())
            .spawn(move || run(urgent_rx, bulk_rx, response_tx, current, ctx))
            .expect("couldn't start the metadata thread");

        MetadataWorker {
            urgent,
            bulk,
            responses,
            generation,
        }
    }

    /// Forgets pending background reads (call when opening another folder).
    pub fn new_generation(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
    }

    pub fn read(&self, path: PathBuf, urgent: bool) {
        let request = Request::Read {
            path,
            generation: self.generation.load(Ordering::SeqCst),
        };
        let _ = if urgent {
            self.urgent.send(request)
        } else {
            self.bulk.send(request)
        };
    }

    pub fn write(
        &self,
        path: PathBuf,
        metadata: Metadata,
        fields: Vec<Field>,
        options: WriteOptions,
    ) {
        let _ = self.urgent.send(Request::Write {
            path,
            metadata,
            fields,
            options,
        });
    }

    pub fn try_recv(&self) -> Option<Response> {
        self.responses.try_recv().ok()
    }
}

fn run(
    urgent: Receiver<Request>,
    bulk: Receiver<Request>,
    responses: Sender<Response>,
    generation: Arc<AtomicU64>,
    ctx: egui::Context,
) {
    let backend = platform::backend().map_err(|e| e.to_string());
    loop {
        let request = match urgent.try_recv() {
            Ok(request) => request,
            Err(mpsc::TryRecvError::Disconnected) => return,
            Err(mpsc::TryRecvError::Empty) => match bulk.recv_timeout(Duration::from_millis(20)) {
                Ok(request) => request,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return,
            },
        };

        let response = match request {
            Request::Read {
                path,
                generation: g,
            } => {
                if g != generation.load(Ordering::SeqCst) {
                    continue;
                }
                let result = match &backend {
                    Ok(b) => b.read(&path).map_err(|e| e.to_string()),
                    Err(e) => Err(e.clone()),
                };
                Response::Loaded(path, result)
            }
            Request::Write {
                path,
                metadata,
                fields,
                options,
            } => {
                let result = match &backend {
                    Ok(b) => b
                        .write(&path, &metadata, &fields, &options)
                        .and_then(|()| b.read(&path))
                        .map_err(|e| e.to_string()),
                    Err(e) => Err(e.clone()),
                };
                Response::Saved(path, result)
            }
        };
        if responses.send(response).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}
