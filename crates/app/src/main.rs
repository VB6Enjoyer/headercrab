//! HeaderCrab: browse a folder of images and videos, preview them, and edit
//! their metadata the way the old Explorer details pane let you.

// No console window behind the app, in debug builds too: crashes go to
// crash.log (see crash.rs) rather than a console.
#![windows_subsystem = "windows"]

mod app;
mod crash;
mod explorer_menu;
mod file_ops;
mod history;
mod icon;
mod images;
mod library;
mod names;
mod platform;
mod preview;
mod scan;
mod sorting;
mod suggest;
mod tag_sets;
mod tags;
mod updates;
mod widgets;
mod worker;

use std::path::PathBuf;

use eframe::egui;

fn main() -> eframe::Result {
    crash::install();
    // A folder or file passed on the command line (or via "Open with") is
    // opened straight away.
    let initial = std::env::args_os().nth(1).map(PathBuf::from);

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("HeaderCrab")
        .with_inner_size([1280.0, 800.0])
        .with_min_inner_size([800.0, 500.0])
        .with_drag_and_drop(true);
    // The crab in the title bar and the taskbar.
    if let Some(rgba) = icon::rgba(64) {
        viewport = viewport.with_icon(egui::IconData {
            rgba,
            width: 64,
            height: 64,
        });
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "HeaderCrab",
        options,
        Box::new(move |cc| Ok(Box::new(app::HeaderCrabApp::new(cc, initial)))),
    )
}
