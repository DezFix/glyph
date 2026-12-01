//! Снимок окна для проверки интерфейса без рук (разработка и CI).
//!
//! `GLYPH_SHOT=out.png glyph-app файл.pdf` — открыть файл, дождаться,
//! пока видимые страницы нарисуются, сохранить снимок окна и выйти.
//! Дополнительно: `GLYPH_SHOT_LANG=uk` — язык интерфейса,
//! `GLYPH_SHOT_PAGE=25` — прокрутить к странице, `GLYPH_SHOT_ZOOM=150` — масштаб в %,
//! `GLYPH_SHOT_RECOGNIZE=1` — распознать и выбрать первое сомнительное слово.

use std::path::PathBuf;

use eframe::egui;

pub struct Shot {
    pub out: PathBuf,
    pub lang: Option<String>,
    pub page: Option<usize>,
    pub zoom: Option<f32>,
    pub recognize: bool,
    /// Сколько кадров подряд всё готово.
    calm: u32,
    started: bool,
    page_done: bool,
}

impl Shot {
    pub fn from_env() -> Option<Self> {
        let out = std::env::var_os("GLYPH_SHOT")?.into();
        let num = |k: &str| std::env::var(k).ok().and_then(|v| v.parse::<f32>().ok());
        Some(Self {
            out,
            lang: std::env::var("GLYPH_SHOT_LANG").ok(),
            page: num("GLYPH_SHOT_PAGE").map(|p| (p as usize).saturating_sub(1)),
            zoom: num("GLYPH_SHOT_ZOOM"),
            recognize: std::env::var_os("GLYPH_SHOT_RECOGNIZE").is_some(),
            calm: 0,
            started: false,
            page_done: false,
        })
    }

    /// Прокрутку к странице надо сделать один раз, когда документ открыт.
    pub fn take_page(&mut self) -> Option<usize> {
        if self.page_done {
            return None;
        }
        self.page_done = true;
        self.page
    }

    /// Вызывается каждый кадр. `ready` — всё, что видно, уже нарисовано.
    pub fn tick(&mut self, ctx: &egui::Context, ready: bool) {
        // Снимок делается в следующем кадре, поэтому кадры нужны и после запроса.
        ctx.request_repaint();
        if self.started {
            return;
        }
        self.calm = if ready { self.calm + 1 } else { 0 };
        if self.calm < 10 {
            return;
        }
        self.started = true;
        let out = self.out.clone();
        let ctx2 = ctx.clone();
        ctx.request_screenshot(move |img| {
            let [w, h] = img.size;
            let rgba: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
            if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, rgba) {
                if let Err(e) = buf.save(&out) {
                    eprintln!("снимок {}: {e}", out.display());
                }
            }
            ctx2.send_viewport_cmd(egui::ViewportCommand::Close);
        });
    }
}
