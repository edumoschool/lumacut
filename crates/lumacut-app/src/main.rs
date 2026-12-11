// Release builds are GUI-only (no console window).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod audio_out;
mod icon_art;
mod media_cache;
mod playback;
mod script;
mod settings;
mod theme;
mod ui;

fn main() -> eframe::Result {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Lumacut")
            .with_inner_size([1440.0, 880.0])
            .with_min_inner_size([1024.0, 640.0])
            .with_drag_and_drop(true)
            .with_icon(theme::icon()),
        // OpenGL renderer: works on old iGPUs without DX12/Vulkan.
        centered: true,
        ..Default::default()
    };
    eframe::run_native("Lumacut", options, Box::new(|cc| Ok(Box::new(app::LumacutApp::new(cc)))))
}
