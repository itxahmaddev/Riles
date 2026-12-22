//! Riles, a fast file manager.

// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod format;
mod input;
mod selection;
mod tasks;
mod views;

use eframe::egui;
use std::path::PathBuf;

fn window_icon() -> egui::IconData {
    let png = include_bytes!("../../../assets/riles.png");
    let image = image::load_from_memory(png).expect("the bundled icon is a valid PNG");
    let image = image
        .resize(256, 256, image::imageops::FilterType::Lanczos3)
        .into_rgba8();
    egui::IconData {
        width: image.width(),
        height: image.height(),
        rgba: image.into_raw(),
    }
}

fn main() -> eframe::Result {
    // `riles <folder>` starts in that folder.
    let start = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."));
    let start = std::path::absolute(&start).unwrap_or(start);

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Riles")
            .with_inner_size([1100.0, 700.0])
            .with_min_inner_size([640.0, 360.0])
            .with_icon(window_icon()),
        ..Default::default()
    };
    // Fonts for non-Latin file names are loaded on demand by eframe's `system_fonts` feature.
    eframe::run_native(
        "Riles",
        options,
        Box::new(move |cc| Ok(Box::new(app::RilesApp::new(cc.egui_ctx.clone(), start)))),
    )
}
