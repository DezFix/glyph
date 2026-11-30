//! Шрифт интерфейса. Встроенный шрифт egui тонкий и плохо читается,
//! поэтому берём системный шрифт с полной кириллицей (і ї є ґ).
//! Если ни одного не нашлось, остаётся шрифт egui (кириллица в нём есть).

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::{self, FontData, FontDefinitions, FontFamily};

fn candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if cfg!(windows) {
        let windir = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
        let fonts = PathBuf::from(windir).join("Fonts");
        out.push(fonts.join("segoeui.ttf"));
        out.push(fonts.join("arial.ttf"));
    } else if cfg!(target_os = "macos") {
        out.push("/System/Library/Fonts/Supplemental/Arial.ttf".into());
    } else {
        for p in [
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
        ] {
            out.push(p.into());
        }
    }
    out
}

pub fn install(ctx: &egui::Context) {
    let Some(bytes) = candidates().into_iter().find_map(|p| std::fs::read(p).ok()) else {
        return;
    };
    let mut fonts = FontDefinitions::default();
    fonts
        .font_data
        .insert("system-ui".into(), Arc::new(FontData::from_owned(bytes)));
    if let Some(f) = fonts.families.get_mut(&FontFamily::Proportional) {
        f.insert(0, "system-ui".into());
    }
    // Моноширинному шрифту egui кириллица нужна как запасной вариант.
    if let Some(f) = fonts.families.get_mut(&FontFamily::Monospace) {
        f.push("system-ui".into());
    }
    ctx.set_fonts(fonts);
}
