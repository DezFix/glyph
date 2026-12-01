//! Страницы со сложной вёрсткой для замера: абзацы во всю ширину,
//! колонки, таблица с линейками, картинка. Правда — текст в порядке
//! чтения, ячейки таблиц и рамки картинок.

use glyph_core::Rect;

use crate::{blit, mm_to_px, Gray, PageSpec};

/// Часть страницы сверху вниз.
#[derive(Debug, Clone)]
pub enum Part {
    /// Абзац во всю ширину.
    Text(String),
    /// Колонки рядом (текст каждой), промежуток между ними — 8 мм.
    Columns(Vec<String>),
    /// Таблица с линейками: строки ячеек (по одной строке текста).
    Table(Vec<Vec<String>>),
    /// Картинка (серый узор) высотой `h_mm` и шириной `w_mm` у левого поля.
    Picture { w_mm: f32, h_mm: f32 },
}

/// Нарисованная страница и правильный ответ.
#[derive(Debug, Clone)]
pub struct DocSynth {
    pub image: Gray,
    /// Текст в порядке чтения: абзацы, колонки по очереди, ячейки таблиц
    /// по строкам.
    pub text: String,
    pub tables: Vec<Vec<Vec<String>>>,
    /// Рамки картинок в пикселях.
    pub pictures: Vec<Rect>,
    /// Сколько колонок в каждой группе колонок.
    pub columns: Vec<usize>,
}

/// Промежуток между колонками, мм.
const GUTTER_MM: f32 = 8.0;

pub fn render_doc(parts: &[Part], spec: &PageSpec) -> DocSynth {
    let font = glyph_fonts::font(spec.face).expect("шрифт вшит");
    let px = spec.size_pt * spec.dpi / 72.0;
    let (w, h) = (
        mm_to_px(spec.page_mm.0, spec.dpi).round() as u32,
        mm_to_px(spec.page_mm.1, spec.dpi).round() as u32,
    );
    let margin = mm_to_px(spec.margin_mm, spec.dpi);
    let full_w = w as f32 - 2.0 * margin;
    let lm = font.horizontal_line_metrics(px).expect("метрики");
    let line_h = lm.new_line_size * spec.line_spacing;
    let width_of = |s: &str| -> f32 { s.chars().map(|c| font.metrics(c, px).advance_width).sum() };
    let wrap = |text: &str, max_w: f32| -> Vec<String> {
        let mut out = Vec::new();
        let mut cur = String::new();
        for word in text.split_whitespace() {
            let cand = if cur.is_empty() {
                word.to_owned()
            } else {
                format!("{cur} {word}")
            };
            if !cur.is_empty() && width_of(&cand) > max_w {
                out.push(std::mem::take(&mut cur));
                cur = word.to_owned();
            } else {
                cur = cand;
            }
        }
        if !cur.is_empty() {
            out.push(cur);
        }
        out
    };
    let mut img = Gray::white(w, h);
    let draw = |img: &mut Gray, line: &str, x0: f32, baseline: f32| {
        let mut x = x0;
        for c in line.chars() {
            if c != ' ' {
                let (m, cov) = font.rasterize(c, px);
                let gx = (x + m.xmin as f32).round() as i64;
                let gy = (baseline - (m.ymin as f32 + m.height as f32)).round() as i64;
                blit(img, &cov, m.width, m.height, gx, gy);
            }
            x += font.metrics(c, px).advance_width;
        }
    };
    let mut out = DocSynth {
        image: Gray::white(1, 1),
        text: String::new(),
        tables: Vec::new(),
        pictures: Vec::new(),
        columns: Vec::new(),
    };
    let mut push_text = |t: &str| {
        if !out.text.is_empty() {
            out.text.push('\n');
        }
        out.text.push_str(t);
    };
    // y — верх следующей части.
    let mut y = margin;
    let gap = line_h; // пустая строка между частями
    let mut tables = Vec::new();
    let mut pictures = Vec::new();
    let mut columns = Vec::new();
    for part in parts {
        match part {
            Part::Text(t) => {
                for l in wrap(t, full_w) {
                    draw(&mut img, &l, margin, y + lm.ascent);
                    push_text(&l);
                    y += line_h;
                }
            }
            Part::Columns(cols) => {
                let n = cols.len() as f32;
                let gutter = mm_to_px(GUTTER_MM, spec.dpi);
                let col_w = (full_w - gutter * (n - 1.0)) / n;
                let mut bottom = y;
                for (i, t) in cols.iter().enumerate() {
                    let x = margin + i as f32 * (col_w + gutter);
                    let mut cy = y;
                    for l in wrap(t, col_w) {
                        draw(&mut img, &l, x, cy + lm.ascent);
                        push_text(&l);
                        cy += line_h;
                    }
                    bottom = bottom.max(cy);
                }
                columns.push(cols.len());
                y = bottom;
            }
            Part::Table(rows) => {
                let ncol = rows.iter().map(Vec::len).max().unwrap_or(0);
                let pad = px * 0.4;
                let widths: Vec<f32> = (0..ncol)
                    .map(|c| {
                        rows.iter()
                            .filter_map(|r| r.get(c))
                            .map(|s| width_of(s))
                            .fold(0.0, f32::max)
                            + 2.0 * pad
                    })
                    .collect();
                let row_h = line_h * 1.5;
                let rule = (spec.dpi / 150.0).round().max(1.0) as u32; // ~0.5 пт
                let x_edges: Vec<f32> = std::iter::once(margin)
                    .chain(widths.iter().scan(margin, |acc, w| {
                        *acc += w;
                        Some(*acc)
                    }))
                    .collect();
                let table_w = x_edges[ncol] - margin;
                for (ri, row) in rows.iter().enumerate() {
                    let top = y + ri as f32 * row_h;
                    for (ci, cell) in row.iter().enumerate() {
                        let base = top + (row_h - (lm.ascent - lm.descent)) / 2.0 + lm.ascent;
                        draw(&mut img, cell, x_edges[ci] + pad, base);
                    }
                    push_text(&row.join(" "));
                }
                let table_h = rows.len() as f32 * row_h;
                let fill = |img: &mut Gray, x0: f32, y0: f32, ww: f32, hh: f32| {
                    for yy in y0 as u32..(y0 + hh).ceil() as u32 {
                        for xx in x0 as u32..(x0 + ww).ceil() as u32 {
                            if xx < img.width && yy < img.height {
                                img.px[(yy * img.width + xx) as usize] = 0;
                            }
                        }
                    }
                };
                for r in 0..=rows.len() {
                    fill(
                        &mut img,
                        margin,
                        y + r as f32 * row_h,
                        table_w + rule as f32,
                        rule as f32,
                    );
                }
                for &x in &x_edges {
                    fill(&mut img, x, y, rule as f32, table_h);
                }
                tables.push(rows.clone());
                y += table_h;
            }
            Part::Picture { w_mm, h_mm } => {
                let (pw, ph) = (mm_to_px(*w_mm, spec.dpi), mm_to_px(*h_mm, spec.dpi));
                // «Фото»: плавный градиент, круги и полосы.
                for yy in 0..ph as u32 {
                    for xx in 0..pw as u32 {
                        let (fx, fy) = (xx as f32 / pw, yy as f32 / ph);
                        let mut v = 90.0 + 110.0 * fx * (1.0 - 0.5 * fy);
                        let (dx, dy) = (fx - 0.35, fy - 0.45);
                        if dx * dx + dy * dy < 0.04 {
                            v *= 0.5;
                        }
                        v += 25.0 * ((xx as f32 / 9.0).sin() * (yy as f32 / 13.0).cos());
                        let (x, yy2) = (margin as u32 + xx, y as u32 + yy);
                        if x < w && yy2 < h {
                            img.px[(yy2 * w + x) as usize] = v.clamp(0.0, 255.0) as u8;
                        }
                    }
                }
                pictures.push(Rect {
                    x: margin,
                    y,
                    w: pw,
                    h: ph,
                });
                y += ph;
            }
        }
        y += gap;
    }
    out.image = img;
    out.tables = tables;
    out.pictures = pictures;
    out.columns = columns;
    out
}

/// Абзацы корпуса (без пустых).
fn paragraphs(text: &str) -> Vec<String> {
    text.split("\n\n")
        .map(|p| p.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|p| !p.is_empty())
        .collect()
}

/// Таблица для языка.
fn table(lang: &str) -> Vec<Vec<String>> {
    let rows: &[&[&str]] = match lang {
        "ru" => &[
            &["№", "Наименование", "Кол-во", "Цена, грн"],
            &["1", "Бумага офисная А4", "120", "186,50"],
            &["2", "Папка-регистратор", "15", "74,00"],
            &["3", "Ручка шариковая", "200", "12,30"],
        ],
        "uk" => &[
            &["№", "Найменування", "Кількість", "Ціна, грн"],
            &["1", "Папір офісний А4", "120", "186,50"],
            &["2", "Папка-реєстратор", "15", "74,00"],
            &["3", "Ручка кулькова", "200", "12,30"],
        ],
        _ => &[
            &["No.", "Item", "Qty", "Price, EUR"],
            &["1", "Office paper A4", "120", "6.40"],
            &["2", "Lever arch file", "15", "3.10"],
            &["3", "Ballpoint pen", "200", "0.45"],
        ],
    };
    rows.iter()
        .map(|r| r.iter().map(|s| s.to_string()).collect())
        .collect()
}

/// Страницы стенда: (название, язык, части).
pub fn pages() -> Vec<(&'static str, &'static str, Vec<Part>)> {
    let mut out = Vec::new();
    for (lang, text) in crate::corpus::ALL {
        let p = paragraphs(text);
        out.push((
            "две колонки",
            lang,
            vec![
                Part::Text(p[0].clone()),
                Part::Columns(vec![
                    format!("{} {}", p[2], p[3]),
                    format!("{} {}", p[4], p[5]),
                ]),
                Part::Text(p[p.len() - 1].clone()),
            ],
        ));
        out.push((
            "таблица",
            lang,
            vec![
                Part::Text(p[0].clone()),
                Part::Text(p[2].clone()),
                Part::Table(table(lang)),
                Part::Text(p[3].clone()),
            ],
        ));
        out.push((
            "картинка",
            lang,
            vec![
                Part::Text(p[0].clone()),
                Part::Picture {
                    w_mm: 70.0,
                    h_mm: 45.0,
                },
                Part::Text(p[2].clone()),
            ],
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_all_parts() {
        for (name, lang, parts) in pages() {
            let d = render_doc(&parts, &PageSpec::default());
            assert!(!d.text.is_empty(), "{name} {lang}");
            let dark = d.image.px.iter().filter(|&&v| v < 128).count();
            assert!(dark > 1000, "{name} {lang}: пусто");
            match name {
                "таблица" => assert_eq!(d.tables.len(), 1),
                "картинка" => assert_eq!(d.pictures.len(), 1),
                _ => assert_eq!(d.columns, vec![2]),
            }
        }
    }
}
