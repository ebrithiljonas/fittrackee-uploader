// No console window next to the application on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use eframe::egui;
use ftu_core::config::{AppDirs, Config};
use ftu_gui::{
    APP_ID,
    app::{App, Options},
    worker::Handle,
};

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_max_level(tracing_subscriber::filter::LevelFilter::WARN)
        .init();
    let dirs = AppDirs::discover()?;
    let (config, config_problem) = match Config::load(&dirs.config_file()) {
        Ok(config) => (config, None),
        Err(error) => (Config::default(), Some(error.to_string())),
    };
    let options = Options {
        config,
        config_problem,
        online: true,
        tile_cache: Some(dirs.tile_cache()),
    };
    let icon =
        eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).unwrap_or_default();
    let native = eframe::NativeOptions {
        // Window size and panel widths, next to the application's other data.
        persistence_path: Some(dirs.data.join("window.ron")),
        viewport: egui::ViewportBuilder::default()
            .with_icon(icon)
            .with_title("FitTrackee Uploader")
            .with_app_id(APP_ID)
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([940.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        APP_ID,
        native,
        Box::new(move |cc| {
            let worker = Handle::spawn(dirs, cc.egui_ctx.clone())?;
            Ok(Box::new(App::new(&cc.egui_ctx, options, worker)))
        }),
    )
    .map_err(|error| anyhow::anyhow!("the window could not be opened: {error}"))
}
