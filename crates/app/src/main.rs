//! HeaderCrab: browse a folder of images and videos, preview them, and edit
//! their metadata the way the old Explorer details pane let you.

// No console window behind the app in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod explorer_menu;
mod file_ops;
mod history;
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
mod widgets;
mod worker;

use std::path::PathBuf;

use eframe::egui;

fn main() -> eframe::Result {
    // A folder or file passed on the command line (or via "Open with") is
    // opened straight away.
    let initial = std::env::args_os().nth(1).map(PathBuf::from);

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("HeaderCrab")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([800.0, 500.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "HeaderCrab",
        options,
        Box::new(move |cc| Ok(Box::new(app::HeaderCrabApp::new(cc, initial)))),
    )
}
