//! Riles, a fast file manager.

// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod clipboard;
mod commands;
mod data;
mod dnd;
mod format;
mod git;
mod icon_data;
mod icons;
mod input;
mod jobs;
mod location;
mod native;
mod recycle;
mod remote;
mod selection;
mod settings;
mod shell;
mod shell_menu;
mod tasks;
mod theme;
mod views;

use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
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
    // `riles <folder>` starts in that folder, otherwise on the Home page.
    let mut start = std::env::args_os().nth(1).map(PathBuf::from);
    // An FTP address is connected to once the window is there.
    let server = start.take_if(|start| location::is_ftp(start));
    let start = start.map_or_else(app::pane::home, |start| {
        std::path::absolute(&start).unwrap_or(start)
    });

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            // Riles registers a drop target of its own.
            .with_drag_and_drop(false)
            .with_title("Riles")
            .with_inner_size([1100.0, 700.0])
            .with_min_inner_size([720.0, 420.0])
            // The tab bar is the title bar, as in Files.
            .with_decorations(false)
            .with_icon(window_icon()),
        ..Default::default()
    };
    // Fonts for non-Latin file names are loaded on demand by eframe's `system_fonts` feature.
    eframe::run_native(
        "Riles",
        options,
        Box::new(move |cc| {
            theme::install_fonts(&cc.egui_ctx);
            let mut app = app::RilesApp::new(cc.egui_ctx.clone(), start);
            if let Some(file) = settings::Settings::default_file() {
                app.use_settings_file(file);
            }
            match riles_data::Store::open_default() {
                Ok(store) => app.use_store(store),
                Err(error) => app.error = Some(format!("Riles cannot save its data: {error}")),
            }
            if let Ok(handle) = cc.window_handle()
                && let RawWindowHandle::Win32(handle) = handle.as_raw()
            {
                app.use_window(handle.hwnd.get());
            }
            if let Some(server) = server {
                app.go_to_server(&server.to_string_lossy());
            }
            Ok(Box::new(app))
        }),
    )
}
