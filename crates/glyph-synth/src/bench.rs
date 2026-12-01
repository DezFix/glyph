//! Прогон движка распознавания по набору условий.

use std::path::Path;
use std::time::{Duration, Instant};

use glyph_fonts::{Face, Family};
use glyph_ocr::OcrEngine;

use crate::{cer, degrade, render, wer, Degrade, PageSpec};

/// Условие замера: как напечатано и как испорчено.
#[derive(Debug, Clone)]
pub struct Condition {
    pub name: &'static str,
    pub spec: PageSpec,
    pub degrade: Degrade,
}

fn spec(family: Family, size_pt: f32, dpi: f32) -> PageSpec {
    PageSpec {
        face: Face::new(family, false, false),
        size_pt,
        dpi,
        ..PageSpec::default()
    }
}

/// Стандартный набор: от чистого скана до снимка телефоном.
pub fn conditions() -> Vec<Condition> {
    let d = Degrade::default;
    vec![
        Condition {
            name: "чистый, Serif 12, 300 dpi",
            spec: spec(Family::Serif, 12.0, 300.0),
            degrade: d(),
        },
        Condition {
            name: "чистый, Sans 11, 300 dpi",
            spec: spec(Family::Sans, 11.0, 300.0),
            degrade: d(),
        },
        Condition {
            name: "мелкий, Serif 9, 300 dpi",
            spec: spec(Family::Serif, 9.0, 300.0),
            degrade: d(),
        },
        Condition {
            name: "200 dpi, Serif 12",
            spec: spec(Family::Serif, 12.0, 200.0),
            degrade: d(),
        },
        Condition {
            name: "наклон 1.5°",
            spec: spec(Family::Serif, 12.0, 300.0),
            degrade: Degrade {
                skew_deg: 1.5,
                ..d()
            },
        },
        Condition {
            name: "размытие",
            spec: spec(Family::Serif, 12.0, 300.0),
            degrade: Degrade { blur: 1.3, ..d() },
        },
        Condition {
            name: "шум и точки",
            spec: spec(Family::Sans, 11.0, 300.0),
            degrade: Degrade {
                noise: 25.0,
                speckle: 0.002,
                seed: 1,
                ..d()
            },
        },
        Condition {
            name: "бледная печать",
            spec: spec(Family::Serif, 11.0, 300.0),
            degrade: Degrade {
                contrast: 0.3,
                noise: 5.0,
                seed: 3,
                ..d()
            },
        },
        Condition {
            name: "ч/б скан (порог)",
            spec: spec(Family::Serif, 11.0, 300.0),
            degrade: Degrade {
                blur: 0.8,
                threshold: Some(150),
                ..d()
            },
        },
        Condition {
            name: "как фото: тень, шум, наклон",
            spec: spec(Family::Sans, 11.0, 200.0),
            degrade: Degrade {
                skew_deg: 0.7,
                blur: 1.0,
                shadow: 0.35,
                noise: 12.0,
                seed: 2,
                ..d()
            },
        },
        Condition {
            name: "снимок: лист на столе",
            spec: spec(Family::Serif, 12.0, 250.0),
            degrade: Degrade {
                margin: 0.08,
                background: 70,
                perspective: 0.04,
                blur: 0.8,
                shadow: 0.3,
                noise: 8.0,
                seed: 4,
                ..d()
            },
        },
        Condition {
            name: "снимок: сильная перспектива",
            spec: spec(Family::Sans, 11.0, 220.0),
            degrade: Degrade {
                skew_deg: 3.0,
                margin: 0.1,
                background: 110,
                perspective: 0.08,
                blur: 1.0,
                shadow: 0.4,
                noise: 12.0,
                seed: 5,
                ..d()
            },
        },
    ]
}

#[derive(Debug, Clone)]
pub struct Row {
    pub condition: &'static str,
    pub lang: &'static str,
    pub cer: f64,
    pub wer: f64,
    pub time: Duration,
    /// Ошибка движка, если он не смог распознать страницу.
    pub error: Option<String>,
}

/// Прогнать движок. `save` — папка для картинок и правильного текста.
pub fn run(
    engine: &dyn OcrEngine,
    conditions: &[Condition],
    langs: &[&str],
    save: Option<&Path>,
) -> std::io::Result<Vec<Row>> {
    let mut rows = Vec::new();
    for (ci, c) in conditions.iter().enumerate() {
        for (lang, text) in crate::corpus::ALL {
            if !langs.contains(&lang) {
                continue;
            }
            let page = render(text, &c.spec);
            let img = degrade(&page.image, &c.degrade);
            let truth = page.text();
            if let Some(dir) = save {
                std::fs::create_dir_all(dir)?;
                let stem = format!("{ci:02}-{lang}");
                img.save_png(&dir.join(format!("{stem}.png")))?;
                std::fs::write(dir.join(format!("{stem}.txt")), &truth)?;
            }
            let started = Instant::now();
            let result = engine.recognize(&img.to_image());
            let time = started.elapsed();
            let (got, error) = match result {
                Ok(blocks) => (
                    blocks
                        .iter()
                        .map(glyph_core::Block::text)
                        .collect::<Vec<_>>()
                        .join("\n"),
                    None,
                ),
                Err(e) => (String::new(), Some(e.to_string())),
            };
            rows.push(Row {
                condition: c.name,
                lang,
                cer: cer(&truth, &got),
                wer: wer(&truth, &got),
                time,
                error,
            });
        }
    }
    Ok(rows)
}

/// Замер подготовки скана на одной странице.
#[derive(Debug, Clone)]
pub struct PrepRow {
    pub condition: &'static str,
    pub lang: &'static str,
    /// F-мера маски чернил после подготовки против чистой страницы.
    pub f: f64,
    /// То же для простого порога Оцу без подготовки (для сравнения).
    pub f_otsu: f64,
    pub skew_true: f32,
    pub skew_found: f32,
    pub noise: f32,
    pub specks: usize,
    pub time: Duration,
}

/// Прогнать подготовку скана: бинаризацию, наклон, чистку.
pub fn run_prep(
    conditions: &[Condition],
    langs: &[&str],
    save: Option<&Path>,
) -> std::io::Result<Vec<PrepRow>> {
    use glyph_ocr::binarize::otsu;
    use glyph_ocr::prep::{f_measure, prepare};
    use glyph_ocr::raster::Bitmap;

    let mut rows = Vec::new();
    // Снимки с перспективой не сравнить с маской листа пиксель в пиксель.
    for (ci, c) in conditions
        .iter()
        .enumerate()
        .filter(|(_, c)| c.degrade.margin == 0.0)
    {
        for (lang, text) in crate::corpus::ALL {
            if !langs.contains(&lang) {
                continue;
            }
            let page = render(text, &c.spec);
            let truth = Bitmap::threshold(&page.image, 128);
            let img = degrade(&page.image, &c.degrade);
            let started = Instant::now();
            let p = prepare(&img.to_image());
            let time = started.elapsed();
            if let Some(dir) = save {
                std::fs::create_dir_all(dir)?;
                p.ink
                    .to_gray()
                    .save_png(&dir.join(format!("{ci:02}-{lang}-ink.png")))?;
            }
            rows.push(PrepRow {
                condition: c.name,
                lang,
                f: f_measure(&p.ink.downscale(p.scale), &truth),
                f_otsu: f_measure(&Bitmap::threshold(&img, otsu(&img)), &truth),
                skew_true: c.degrade.skew_deg,
                skew_found: p.skew,
                noise: p.noise,
                specks: p.specks,
                time,
            });
        }
    }
    Ok(rows)
}

/// Замер сложной вёрстки: колонки, таблицы, картинки.
#[derive(Debug, Clone)]
pub struct DocRow {
    pub page: &'static str,
    pub lang: &'static str,
    /// Текст в порядке чтения.
    pub cer: f64,
    pub wer: f64,
    /// Колонки: сколько должно быть и сколько найдено (0 — не найдены).
    pub columns_true: usize,
    pub columns_found: usize,
    /// Таблицы: найдена ли, доля ячеек, прочитанных точно.
    pub tables_true: usize,
    pub tables_found: usize,
    pub cells_ok: f64,
    /// Картинки: пересечение найденной с настоящей к объединению (0–1).
    pub picture_iou: f64,
    pub time: Duration,
}

/// Прогнать страницы с колонками, таблицей и картинкой.
pub fn run_doc(langs: &[&str]) -> Vec<DocRow> {
    use glyph_core::BlockKind;
    let engine = glyph_ocr::default_engine();
    let spec = PageSpec::default();
    let mut rows = Vec::new();
    for (page, lang, parts) in crate::doc::pages() {
        if !langs.contains(&lang) {
            continue;
        }
        let d = crate::doc::render_doc(&parts, &spec);
        let started = Instant::now();
        let Ok(ocr) = engine.recognize_page(&d.image.to_image()) else {
            continue;
        };
        let time = started.elapsed();
        let got = ocr
            .blocks
            .iter()
            .map(glyph_core::Block::text)
            .collect::<Vec<_>>()
            .join(
                "
",
            );
        let columns_found = ocr
            .blocks
            .iter()
            .find_map(|b| match &b.kind {
                BlockKind::Columns { columns } => Some(columns.len()),
                _ => None,
            })
            .unwrap_or(0);
        let tables: Vec<&Vec<Vec<String>>> = ocr
            .blocks
            .iter()
            .filter_map(|b| match &b.kind {
                BlockKind::Table { rows, .. } => Some(rows),
                _ => None,
            })
            .collect();
        let mut cells_ok = 0.0;
        if let (Some(truth), Some(found)) = (d.tables.first(), tables.first()) {
            let total: usize = truth.iter().map(Vec::len).sum();
            let ok = truth
                .iter()
                .enumerate()
                .flat_map(|(r, row)| row.iter().enumerate().map(move |(c, cell)| (r, c, cell)))
                .filter(|(r, c, cell)| found.get(*r).and_then(|row| row.get(*c)) == Some(cell))
                .count();
            cells_ok = ok as f64 / total.max(1) as f64;
        }
        let mut picture_iou = 0.0;
        if let Some(t) = d.pictures.first() {
            for b in &ocr.blocks {
                if let (BlockKind::Image { .. }, Some(r)) = (&b.kind, b.bbox) {
                    let ix = (t.x + t.w).min(r.x + r.w) - t.x.max(r.x);
                    let iy = (t.y + t.h).min(r.y + r.h) - t.y.max(r.y);
                    let inter = (ix.max(0.0) * iy.max(0.0)) as f64;
                    let union = (t.w * t.h + r.w * r.h) as f64 - inter;
                    picture_iou = f64::max(picture_iou, inter / union);
                }
            }
        }
        rows.push(DocRow {
            page,
            lang,
            cer: cer(&d.text, &got),
            wer: wer(&d.text, &got),
            columns_true: d.columns.first().copied().unwrap_or(0),
            columns_found,
            tables_true: d.tables.len(),
            tables_found: tables.len(),
            cells_ok,
            picture_iou,
            time,
        });
    }
    rows
}

/// Замер вёрстки: шрифт, кегль, поля и шаг строк, найденные движком,
/// против того, как страница нарисована.
#[derive(Debug, Clone)]
pub struct LayoutRow {
    pub condition: &'static str,
    pub lang: &'static str,
    /// Доля текста (по символам) в абзацах с правильным шрифтом.
    pub font_ok: f64,
    /// Кегль: правда и медиана найденного по абзацам, пункты.
    pub size_true: f32,
    pub size_found: f32,
    /// Левое и верхнее поле (до базовой линии первой строки): правда и
    /// найдено, мм.
    pub left_true: f32,
    pub left_found: f32,
    pub base_true: f32,
    pub base_found: f32,
    /// Шаг строк: правда и найдено, пункты.
    pub pitch_true: f32,
    pub pitch_found: f32,
    /// Доля абзацев, выровненных влево (стенд рисует только так).
    pub left_aligned: f64,
    /// Доля абзацев, которые Word разобьёт на строки так же, как в
    /// оригинале (по ширинам букв шрифта в полях и отступах из DOCX).
    pub breaks_ok: f64,
}

/// Прогнать движок и сравнить вёрстку.
pub fn run_layout(conditions: &[Condition], langs: &[&str]) -> Vec<LayoutRow> {
    let engine = glyph_ocr::default_engine();
    let mut rows = Vec::new();
    for c in conditions {
        for (lang, text) in crate::corpus::ALL {
            if !langs.contains(&lang) {
                continue;
            }
            let page = render(text, &c.spec);
            let img = degrade(&page.image, &c.degrade);
            let Ok(ocr) = engine.recognize_page(&img.to_image()) else {
                continue;
            };
            // У снимка лист выпрямлен в своём масштабе: разрешение — по
            // ширине листа (как при выборе формата бумаги в конвертере).
            let dpi = if c.degrade.margin > 0.0 {
                ocr.width / (c.spec.page_mm.0 / 25.4)
            } else {
                c.spec.dpi
            };
            let pt = 72.0 / dpi;
            let mm = 25.4 / dpi;
            let font = glyph_fonts::font(c.spec.face).expect("шрифт вшит");
            let px = c.spec.size_pt * c.spec.dpi / 72.0;
            let lm = font.horizontal_line_metrics(px).expect("метрики");
            let blocks: Vec<&glyph_core::Block> = ocr
                .blocks
                .iter()
                .filter(|b| b.format.first_baseline.is_some())
                .collect();
            let chars = |b: &&glyph_core::Block| b.text().chars().count();
            let total: usize = blocks.iter().map(chars).sum();
            let want = c.spec.face.family.docx_name();
            let ok: usize = blocks
                .iter()
                .filter(|b| b.style.font.as_deref() == Some(want))
                .map(chars)
                .sum();
            let med = |mut v: Vec<f32>| {
                if v.is_empty() {
                    return f32::NAN;
                }
                v.sort_by(f32::total_cmp);
                v[v.len() / 2]
            };
            // Переносы, как их сделает Word по DOCX (после подгонки кегля).
            let mut page_model = glyph_core::Page {
                width: ocr.width,
                height: ocr.height,
                blocks: ocr.blocks.clone(),
                pt_per_unit: Some(pt),
                ..Default::default()
            };
            glyph_export::fit_page(&mut page_model);
            let geo = glyph_export::geometry(&page_model);
            let (mut breaks_ok, mut breaks_n) = (0usize, 0usize);
            if let Some(g) = geo {
                for b in page_model
                    .blocks
                    .iter()
                    .filter(|b| b.format.first_baseline.is_some())
                {
                    let Some(sz) = b.style.size.map(|s| (s * pt * 2.0).round() / 2.0) else {
                        continue;
                    };
                    if let Some(ok) = glyph_export::breaks_match(b, &g, pt, sz) {
                        breaks_n += 1;
                        breaks_ok += usize::from(ok);
                    }
                }
            }
            let blocks: Vec<&glyph_core::Block> = page_model
                .blocks
                .iter()
                .filter(|b| b.format.first_baseline.is_some())
                .collect();
            let left_aligned = blocks
                .iter()
                .filter(|b| b.format.align == glyph_core::Align::Left)
                .count();
            rows.push(LayoutRow {
                condition: c.name,
                lang,
                font_ok: ok as f64 / total.max(1) as f64,
                size_true: c.spec.size_pt,
                size_found: med(blocks
                    .iter()
                    .filter_map(|b| b.style.size)
                    .map(|s| s * pt)
                    .collect()),
                left_true: c.spec.margin_mm,
                left_found: blocks
                    .iter()
                    .filter_map(|b| b.bbox)
                    .map(|r| r.x * mm)
                    .fold(f32::INFINITY, f32::min),
                base_true: c.spec.margin_mm + lm.ascent * 25.4 / c.spec.dpi,
                base_found: blocks[0].format.first_baseline.unwrap_or(f32::NAN) * mm,
                pitch_true: lm.new_line_size * c.spec.line_spacing * 72.0 / c.spec.dpi,
                pitch_found: med(blocks
                    .iter()
                    .filter_map(|b| b.format.line_pitch)
                    .map(|p| p * pt)
                    .collect()),
                left_aligned: left_aligned as f64 / blocks.len().max(1) as f64,
                breaks_ok: breaks_ok as f64 / breaks_n.max(1) as f64,
            });
        }
    }
    rows
}

/// Замер разрезания на строки, слова и буквы.
#[derive(Debug, Clone, Default)]
pub struct SegRow {
    pub condition: &'static str,
    pub lang: &'static str,
    /// Букв в правильном ответе.
    pub chars: usize,
    /// Буква найдена ровно одним кандидатом, и в нём больше ничего нет.
    pub chars_ok: usize,
    /// Буква слиплась с соседней в одного кандидата.
    pub merged: usize,
    /// Из слипшихся: у кандидата есть место разреза на каждой границе букв.
    pub merged_cuttable: usize,
    /// Буква развалилась на несколько кандидатов.
    pub split: usize,
    /// Буква не найдена совсем.
    pub missed: usize,
    pub words: usize,
    pub words_ok: usize,
    pub lines: usize,
    pub lines_ok: usize,
    pub lines_found: usize,
    pub time: Duration,
}

/// Сравнить разрезание с правильными рамками букв.
pub fn score_segmentation(page: &crate::Synth, seg: &glyph_ocr::segment::Segmentation) -> SegRow {
    use std::collections::{HashMap, HashSet};

    // Правильные строка и слово каждой буквы (в порядке page.chars).
    let mut gt: Vec<(usize, usize)> = Vec::new();
    let (mut gl, mut gw) = (0usize, 0usize);
    for line in page.lines.iter().filter(|l| !l.trim().is_empty()) {
        for word in line.split(' ').filter(|w| !w.is_empty()) {
            gt.extend(std::iter::repeat_n((gl, gw), word.chars().count()));
            gw += 1;
        }
        gl += 1;
    }
    assert_eq!(gt.len(), page.chars.len(), "буквы и текст не совпали");

    // Найденные кандидаты: (строка, (строка, слово), рамка, разрезы, x-высота).
    let mut found = Vec::new();
    for (li, l) in seg.lines.iter().enumerate() {
        for (wi, w) in l.words.iter().enumerate() {
            for g in &w.glyphs {
                found.push((li, (li, wi), g.bbox, g.cuts.clone(), l.x_height));
            }
        }
    }
    let center = |b: &glyph_ocr::segment::Bbox| {
        (
            (b.x0 + b.x1) as f32 / 2.0 + 0.5,
            (b.y0 + b.y1) as f32 / 2.0 + 0.5,
        )
    };

    // Буква → кандидат, содержащий её центр (самый маленький из таких).
    let assign: Vec<Option<usize>> = page
        .chars
        .iter()
        .map(|c| {
            let (cx, cy) = (c.bbox.x + c.bbox.w / 2.0, c.bbox.y + c.bbox.h / 2.0);
            found
                .iter()
                .enumerate()
                .filter(|(_, f)| f.2.contains(cx, cy))
                .min_by_key(|(_, f)| f.2.width() * f.2.height())
                .map(|(i, _)| i)
        })
        .collect();
    let mut per_glyph: HashMap<usize, usize> = HashMap::new();
    let mut members: HashMap<usize, Vec<usize>> = HashMap::new();
    for (ci, g) in assign.iter().enumerate() {
        if let Some(g) = g {
            *per_glyph.entry(*g).or_default() += 1;
            members.entry(*g).or_default().push(ci);
        }
    }
    // Слипшиеся кандидаты, которые можно разрезать по найденным местам.
    let mut cuttable: HashSet<usize> = HashSet::new();
    for (g, cs) in &members {
        if cs.len() < 2 {
            continue;
        }
        let (cuts, xh) = (&found[*g].3, found[*g].4);
        let ok = cs.windows(2).all(|w| {
            let (a, b) = (&page.chars[w[0]].bbox, &page.chars[w[1]].bbox);
            let boundary = (a.x + a.w + b.x) / 2.0;
            cuts.iter()
                .any(|&x| (x as f32 + 0.5 - boundary).abs() <= 0.2 * xh)
        });
        if ok {
            cuttable.insert(*g);
        }
    }
    let mut row = SegRow {
        chars: page.chars.len(),
        lines_found: seg.lines.len(),
        ..Default::default()
    };
    for (ci, c) in page.chars.iter().enumerate() {
        let inside = found
            .iter()
            .filter(|f| {
                let (x, y) = center(&f.2);
                x >= c.bbox.x
                    && x <= c.bbox.x + c.bbox.w
                    && y >= c.bbox.y
                    && y <= c.bbox.y + c.bbox.h
            })
            .count();
        match assign[ci] {
            None => row.missed += 1,
            Some(g) if per_glyph[&g] > 1 => {
                row.merged += 1;
                if cuttable.contains(&g) {
                    row.merged_cuttable += 1;
                }
            }
            Some(_) if inside > 1 => row.split += 1,
            Some(_) => row.chars_ok += 1,
        }
    }

    // Слово (строка) правильно, если все его буквы попали в один найденный
    // элемент, а в нём нет букв из других слов (строк).
    let check = |key: &dyn Fn(usize) -> usize, found_key: &dyn Fn(usize) -> (usize, usize)| {
        let mut gt_to_found: HashMap<usize, HashSet<(usize, usize)>> = HashMap::new();
        let mut found_to_gt: HashMap<(usize, usize), HashSet<usize>> = HashMap::new();
        for (ci, a) in assign.iter().enumerate() {
            let k = key(ci);
            let fk = match a {
                Some(g) => found_key(*g),
                None => (usize::MAX, ci),
            };
            gt_to_found.entry(k).or_default().insert(fk);
            found_to_gt.entry(fk).or_default().insert(k);
        }
        let ok = gt_to_found
            .values()
            .filter(|fs| fs.len() == 1 && found_to_gt[fs.iter().next().unwrap()].len() == 1)
            .count();
        (gt_to_found.len(), ok)
    };
    (row.words, row.words_ok) = check(&|ci| gt[ci].1, &|g| found[g].1);
    (row.lines, row.lines_ok) = check(&|ci| gt[ci].0, &|g| (found[g].0, 0));
    row
}

/// Прогнать подготовку и разрезание.
pub fn run_seg(
    conditions: &[Condition],
    langs: &[&str],
    params: glyph_ocr::segment::Params,
) -> Vec<SegRow> {
    let mut rows = Vec::new();
    // Снимки с перспективой: рамки букв не совпадут с выпрямленным листом.
    for c in conditions.iter().filter(|c| c.degrade.margin == 0.0) {
        for (lang, text) in crate::corpus::ALL {
            if !langs.contains(&lang) {
                continue;
            }
            let page = render(text, &c.spec);
            let img = degrade(&page.image, &c.degrade);
            let started = Instant::now();
            let p = glyph_ocr::prep::prepare(&img.to_image());
            let seg = glyph_ocr::segment::segment(&p.ink, params);
            let time = started.elapsed();
            // Рамки букв — в масштабе подготовленной страницы.
            let mut scaled = page.clone();
            let k = p.scale as f32;
            for ch in &mut scaled.chars {
                ch.bbox.x *= k;
                ch.bbox.y *= k;
                ch.bbox.w *= k;
                ch.bbox.h *= k;
            }
            let mut row = score_segmentation(&scaled, &seg);
            row.condition = c.name;
            row.lang = lang;
            row.time = time;
            rows.push(row);
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyph_core::{Block, Source};
    use glyph_ocr::Line;

    /// «Движок», который подглядывает в правильный ответ: проверка стенда.
    struct Oracle(String);
    impl OcrEngine for Oracle {
        fn name(&self) -> &'static str {
            "oracle"
        }
        fn lines(&self, _: &glyph_core::Image) -> glyph_core::Result<Vec<Line>> {
            Ok(vec![])
        }
        fn recognize(&self, _: &glyph_core::Image) -> glyph_core::Result<Vec<Block>> {
            Ok(vec![Block::paragraph(&self.0, Source::Ocr)])
        }
    }

    #[test]
    fn perfect_engine_scores_zero_and_stub_scores_one() {
        let c = &conditions()[..1];
        let truth = render(crate::corpus::EN, &c[0].spec).text();
        let rows = run(&Oracle(truth), c, &["en"], None).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].cer, 0.0);
        let rows = run(&glyph_ocr::NotInstalled, c, &["en"], None).unwrap();
        assert_eq!(rows[0].cer, 1.0);
        assert!(rows[0].error.is_some());
    }

    #[test]
    fn default_engine_reads_clean_pages() {
        let c = &conditions()[..1];
        let rows = run(
            glyph_ocr::default_engine().as_ref(),
            c,
            &["ru", "uk", "en"],
            None,
        )
        .unwrap();
        for r in rows {
            assert!(r.error.is_none(), "{r:?}");
            assert!(
                r.cer < 0.005,
                "{} / {}: CER {:.3}",
                r.condition,
                r.lang,
                r.cer
            );
        }
    }

    #[test]
    fn prep_on_clean_page_matches_truth() {
        let c = &conditions()[..1];
        let rows = run_prep(c, &["uk"], None).unwrap();
        assert!(rows[0].f > 0.9, "{:?}", rows[0]);
        assert_eq!(rows[0].skew_found, 0.0);
    }

    #[test]
    fn segmentation_of_clean_page_is_mostly_right() {
        let rows = run_seg(&conditions()[..1], &["en"], Default::default());
        let r = &rows[0];
        assert!(r.chars_ok as f64 / r.chars as f64 > 0.9, "{r:?}");
        assert!(r.lines_ok as f64 / r.lines as f64 > 0.9, "{r:?}");
    }

    #[test]
    fn corpus_fits_on_one_page_in_every_condition() {
        for c in conditions() {
            for (lang, text) in crate::corpus::ALL {
                let p = render(text, &c.spec);
                assert!(p.overflow.is_empty(), "{} / {lang} не влез", c.name);
            }
        }
    }
}
