//! Decoding previews in the background. The file being looked at is decoded
//! first, then its neighbours, so moving through a folder feels instant.

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};

use eframe::egui;

use headercrab_core::MediaKind;
use image::{DynamicImage, ImageDecoder, ImageReader};

use crate::platform;

/// Previews larger than this (on their longest side) are scaled down. Plenty
/// for a detailed look, and it keeps a 50-megapixel photo from using
/// hundreds of MB of memory.
const MAX_SIDE: u32 = 4096;
/// Size requested for video frames.
const VIDEO_FRAME_SIZE: u32 = 1280;
const THREADS: usize = 2;

pub struct Decoded {
    /// The full size of the original, before any scaling down.
    pub original_size: [u32; 2],
    pub image: egui::ColorImage,
}

struct Pending {
    wanted: VecDeque<PathBuf>,
    /// Being decoded right now; not queued again.
    in_flight: HashSet<PathBuf>,
}

struct Queue {
    pending: Mutex<Pending>,
    ready: Condvar,
}

pub struct ImageLoader {
    queue: Arc<Queue>,
    results: Receiver<(PathBuf, Result<Decoded, String>)>,
}

impl ImageLoader {
    pub fn start(ctx: egui::Context) -> Self {
        let queue = Arc::new(Queue {
            pending: Mutex::new(Pending {
                wanted: VecDeque::new(),
                in_flight: HashSet::new(),
            }),
            ready: Condvar::new(),
        });
        let (tx, results) = mpsc::channel();
        for i in 0..THREADS {
            let queue = Arc::clone(&queue);
            let tx = tx.clone();
            let ctx = ctx.clone();
            std::thread::Builder::new()
                .name(format!("images-{i}"))
                .spawn(move || run(queue, tx, ctx))
                .expect("couldn't start an image thread");
        }
        ImageLoader { queue, results }
    }

    /// Replaces the queue with `paths`, most important first.
    pub fn want(&self, paths: Vec<PathBuf>) {
        let mut pending = self.queue.pending.lock().unwrap();
        let in_flight = &pending.in_flight;
        let wanted: VecDeque<PathBuf> = paths
            .into_iter()
            .filter(|p| !in_flight.contains(p))
            .collect();
        pending.wanted = wanted;
        self.queue.ready.notify_all();
    }

    pub fn try_recv(&self) -> Option<(PathBuf, Result<Decoded, String>)> {
        self.results.try_recv().ok()
    }
}

fn run(queue: Arc<Queue>, results: Sender<(PathBuf, Result<Decoded, String>)>, ctx: egui::Context) {
    // Video frames come from the Windows shell, which needs COM on this thread.
    let _com = platform::backend().ok();
    loop {
        let path = {
            let mut pending = queue.pending.lock().unwrap();
            loop {
                if let Some(path) = pending.wanted.pop_front() {
                    pending.in_flight.insert(path.clone());
                    break path;
                }
                pending = queue.ready.wait(pending).unwrap();
            }
        };
        let result = decode(&path);
        queue.pending.lock().unwrap().in_flight.remove(&path);
        if results.send((path, result)).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}

fn decode(path: &Path) -> Result<Decoded, String> {
    match MediaKind::from_path(path) {
        Some(MediaKind::Jpeg) => decode_jpeg(path).map_err(|e| e.to_string()),
        Some(MediaKind::Mp4) => {
            let (w, h, pixels) =
                platform::video_frame(path, VIDEO_FRAME_SIZE).map_err(|e| e.to_string())?;
            Ok(Decoded {
                original_size: [w, h],
                image: egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &pixels),
            })
        }
        None => Err("unsupported file type".into()),
    }
}

fn decode_jpeg(path: &Path) -> image::ImageResult<Decoded> {
    let mut decoder = ImageReader::open(path)?
        .with_guessed_format()?
        .into_decoder()?;
    // Photos from phones are often stored sideways with a "rotate me" flag.
    let orientation = decoder.orientation()?;
    let mut img = DynamicImage::from_decoder(decoder)?;
    img.apply_orientation(orientation);

    let original_size = [img.width(), img.height()];
    if img.width().max(img.height()) > MAX_SIDE {
        img = img.resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::Triangle);
    }
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Ok(Decoded {
        original_size,
        image: egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()),
    })
}
