// No console window next to the application on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use eframe::egui;
use ftu_core::config::AppDirs;
use ftu_gui::{
    APP_ID,
    app::{App, Options},
};

fn main() -> eframe::Result {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_max_level(tracing_subscriber::filter::LevelFilter::WARN)
        .init();
    let options = Options {
        online: true,
        tile_cache: AppDirs::discover().ok().map(|d| d.tile_cache()),
        ..Options::default()
    };
    let native = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("FitTrackee Uploader")
            .with_app_id(APP_ID)
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([940.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        APP_ID,
        native,
        Box::new(move |cc| Ok(Box::new(App::new(&cc.egui_ctx, options)))),
    )
}
