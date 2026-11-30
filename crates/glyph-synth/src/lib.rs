//! Стенд для замера распознавания: страницы с заранее известным текстом.
//!
//! [`render`] рисует текст шрифтом из `glyph-fonts` на странице нужного
//! размера и разрешения и запоминает рамку каждой буквы. [`degrade`]
//! портит картинку как сканер или телефон: наклон, размытие, шум, низкое
//! разрешение. [`cer`] и [`wer`] считают долю ошибок распознавания.

pub mod bench;
pub mod corpus;
mod degrade;
mod metrics;

use glyph_core::Rect;
use glyph_fonts::Face;

pub use degrade::{degrade, Degrade};
pub use metrics::{cer, normalize, wer};

/// Полутоновая картинка: 0 — чёрный, 255 — белый, строки подряд.
#[derive(Clone, PartialEq)]
pub struct Gray {
    pub width: u32,
    pub height: u32,
    pub px: Vec<u8>,
}

impl Gray {
    pub fn white(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            px: vec![255; (width * height) as usize],
        }
    }

    pub fn get(&self, x: u32, y: u32) -> u8 {
        self.px[(y * self.width + x) as usize]
    }

    /// RGB-картинка для движка распознавания.
    pub fn to_image(&self) -> glyph_core::Image {
        glyph_core::Image {
            width: self.width,
            height: self.height,
            rgb: self.px.iter().flat_map(|&v| [v, v, v]).collect(),
        }
    }

    pub fn save_png(&self, path: &std::path::Path) -> std::io::Result<()> {
        image::GrayImage::from_raw(self.width, self.height, self.px.clone())
            .expect("размер совпадает")
            .save(path)
            .map_err(std::io::Error::other)
    }
}

impl std::fmt::Debug for Gray {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Gray({}×{})", self.width, self.height)
    }
}

/// Что и как рисовать.
#[derive(Debug, Clone)]
pub struct PageSpec {
    pub face: Face,
    /// Кегль в пунктах.
    pub size_pt: f32,
    pub dpi: f32,
    /// Размер листа в миллиметрах (A4 — 210 × 297).
    pub page_mm: (f32, f32),
    pub margin_mm: f32,
    /// Межстрочный интервал (1.0 — одинарный по метрикам шрифта).
    pub line_spacing: f32,
}

impl Default for PageSpec {
    fn default() -> Self {
        Self {
            face: Face::new(glyph_fonts::Family::Serif, false, false),
            size_pt: 12.0,
            dpi: 300.0,
            page_mm: (210.0, 297.0),
            margin_mm: 20.0,
            line_spacing: 1.15,
        }
    }
}

/// Буква на странице: символ и его чернильная рамка в пикселях.
#[derive(Debug, Clone, PartialEq)]
pub struct GtChar {
    pub ch: char,
    pub bbox: Rect,
}

/// Нарисованная страница и правильный ответ к ней.
#[derive(Debug, Clone)]
pub struct Synth {
    pub image: Gray,
    /// Строки так, как они легли на страницу (после переноса по ширине).
    pub lines: Vec<String>,
    /// Видимые буквы с рамками (пробелы не входят).
    pub chars: Vec<GtChar>,
    /// Текст, который не поместился на страницу.
    pub overflow: String,
}

impl Synth {
    /// Весь текст страницы: строки через перевод строки.
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }
}

fn mm_to_px(mm: f32, dpi: f32) -> f32 {
    mm / 25.4 * dpi
}

/// Нарисовать текст. Абзацы разделяются пустой строкой во входном тексте,
/// длинные строки переносятся по словам. Что не влезло — в `overflow`.
pub fn render(text: &str, spec: &PageSpec) -> Synth {
    let font = glyph_fonts::font(spec.face).expect("шрифт вшит");
    let px = spec.size_pt * spec.dpi / 72.0;
    let (w, h) = (
        mm_to_px(spec.page_mm.0, spec.dpi).round() as u32,
        mm_to_px(spec.page_mm.1, spec.dpi).round() as u32,
    );
    let margin = mm_to_px(spec.margin_mm, spec.dpi);
    let max_w = w as f32 - 2.0 * margin;
    let lm = font
        .horizontal_line_metrics(px)
        .expect("горизонтальные метрики");
    let line_h = lm.new_line_size * spec.line_spacing;

    let advance = |a: char, next: Option<char>| -> f32 {
        let adv = font.metrics(a, px).advance_width;
        let kern = next
            .and_then(|b| font.horizontal_kern(a, b, px))
            .unwrap_or(0.0);
        adv + kern
    };
    let width_of = |s: &str| -> f32 {
        let cs: Vec<char> = s.chars().collect();
        (0..cs.len())
            .map(|i| advance(cs[i], cs.get(i + 1).copied()))
            .sum()
    };

    // Перенос по словам. Строки исходного текста сохраняют свои переводы,
    // пустая строка даёт пустую строку на странице (отбивку абзаца).
    let mut laid: Vec<String> = Vec::new();
    for src in text.lines() {
        if src.trim().is_empty() {
            laid.push(String::new());
            continue;
        }
        let mut cur = String::new();
        for word in src.split(' ').filter(|w| !w.is_empty()) {
            let cand = if cur.is_empty() {
                word.to_owned()
            } else {
                format!("{cur} {word}")
            };
            if !cur.is_empty() && width_of(&cand) > max_w {
                laid.push(std::mem::take(&mut cur));
                cur = word.to_owned();
            } else {
                cur = cand;
            }
        }
        laid.push(cur);
    }

    let mut img = Gray::white(w, h);
    let mut chars = Vec::new();
    let mut lines = Vec::new();
    let mut overflow = Vec::new();
    let mut baseline = margin + lm.ascent;
    for line in laid {
        if baseline - lm.descent > h as f32 - margin {
            overflow.push(line);
            continue;
        }
        let cs: Vec<char> = line.chars().collect();
        let mut x = margin;
        for i in 0..cs.len() {
            let c = cs[i];
            if c != ' ' {
                let (m, cov) = font.rasterize(c, px);
                let gx = (x + m.xmin as f32).round() as i64;
                let gy = (baseline - (m.ymin as f32 + m.height as f32)).round() as i64;
                blit(&mut img, &cov, m.width, m.height, gx, gy);
                if m.width > 0 && m.height > 0 {
                    chars.push(GtChar {
                        ch: c,
                        bbox: Rect {
                            x: gx as f32,
                            y: gy as f32,
                            w: m.width as f32,
                            h: m.height as f32,
                        },
                    });
                }
            }
            x += advance(c, cs.get(i + 1).copied());
        }
        lines.push(line);
        baseline += line_h;
    }
    // Хвостовые пустые строки ничего не значат.
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    Synth {
        image: img,
        lines,
        chars,
        overflow: overflow.join("\n"),
    }
}

/// Наложить покрытие глифа (0 — пусто, 255 — залито) чёрной краской.
fn blit(img: &mut Gray, cov: &[u8], gw: usize, gh: usize, gx: i64, gy: i64) {
    for y in 0..gh {
        let py = gy + y as i64;
        if py < 0 || py >= img.height as i64 {
            continue;
        }
        for x in 0..gw {
            let px = gx + x as i64;
            if px < 0 || px >= img.width as i64 {
                continue;
            }
            let a = cov[y * gw + x] as u16;
            let i = (py as u32 * img.width + px as u32) as usize;
            let v = img.px[i] as u16;
            img.px[i] = (v * (255 - a) / 255) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_a4_with_char_boxes() {
        let spec = PageSpec::default();
        let s = render("Договір № 14\n\nҐанок і під’їзд. Test 2026.", &spec);
        assert_eq!((s.image.width, s.image.height), (2480, 3508));
        assert_eq!(
            s.lines,
            vec!["Договір № 14", "", "Ґанок і під’їзд. Test 2026."]
        );
        let visible: String = s.text().chars().filter(|c| !c.is_whitespace()).collect();
        let boxed: String = s.chars.iter().map(|c| c.ch).collect();
        assert_eq!(boxed, visible);
        // Под каждой рамкой есть чернила.
        for c in &s.chars {
            let b = c.bbox;
            let mut dark = 0;
            for y in b.y as u32..(b.y + b.h) as u32 {
                for x in b.x as u32..(b.x + b.w) as u32 {
                    dark += (s.image.get(x, y) < 128) as u32;
                }
            }
            assert!(dark > 0, "пустая рамка у {:?}", c.ch);
        }
        // «Ґ» выше «а»: заглавная поднимается над строчными.
        let g = s.chars.iter().find(|c| c.ch == 'Ґ').unwrap().bbox;
        let a = s.chars.iter().find(|c| c.ch == 'а').unwrap().bbox;
        assert!(g.y < a.y);
        assert!(s.overflow.is_empty());
    }

    #[test]
    fn wraps_long_lines_and_overflows() {
        let spec = PageSpec {
            page_mm: (60.0, 30.0),
            margin_mm: 5.0,
            ..PageSpec::default()
        };
        let text = "слово ".repeat(60);
        let s = render(&text, &spec);
        assert!(s.lines.len() > 1);
        assert!(!s.overflow.is_empty());
        for l in &s.lines {
            assert!(l.chars().count() < 60);
        }
    }
}
