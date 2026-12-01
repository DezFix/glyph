//! Glyph — окно программы. Запуск: `glyph-app [файл]`.

// В релизной сборке под Windows без чёрного окна консоли.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod fonts;
mod recognize;
mod review;
mod shot;
mod viewer;
mod worker;

fn main() -> eframe::Result {
    let open = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Glyph")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([720.0, 480.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "Glyph",
        options,
        Box::new(|cc| Ok(Box::new(app::GlyphApp::new(cc, open)))),
    )
}
