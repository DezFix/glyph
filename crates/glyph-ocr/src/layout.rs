//! Сборка страницы: таблицы, картинки, колонки и абзацы.
//!
//! Строки внутри картинок отбрасываются (узор картинки), строки внутри
//! таблиц раскладываются по ячейкам. Остальное делится рекурсивным
//! разрезом X-Y: сначала вертикальный коридор во всю высоту области
//! (колонки, слева направо), иначе горизонтальные промежутки больше
//! пустой строки (сверху вниз). В конечной области строки собираются в
//! абзацы: новый абзац при большом промежутке, красной строке или ручном
//! разрыве.
//!
//! Для каждого абзаца определяется и то, как он напечатан: шрифт и
//! кегль (по начертанию, на которое похожи буквы, и x-высоте),
//! выравнивание (по краям строк относительно колонки текста), отступы
//! и промежутки. По этому экспорт в Word повторяет вёрстку оригинала.

use glyph_core::{Align, Block, BlockKind, ParaFormat, Rect, Source, TextStyle, Word};
use glyph_fonts::Face;

use crate::{Line, LineStyle, PageRead, TableGrid};

/// Абзацы из строк одной колонки (вся страница — одна колонка).
pub fn blocks_from_lines(lines: Vec<Line>) -> Vec<Block> {
    let face = majority_face(&lines);
    paragraphs(lines, face, &mut None, None)
}

/// Абзацы из строк одной области. `page_face` — основное начертание
/// страницы (жирность — относительно него), `prev_baseline` — базовая
/// линия последней строки предыдущего абзаца (для промежутков).
/// `col` — края колонки текста; `None` — по самим строкам.
fn paragraphs(
    mut lines: Vec<Line>,
    page_face: Option<Face>,
    prev_baseline: &mut Option<f32>,
    col: Option<(f32, f32)>,
) -> Vec<Block> {
    lines.retain(|l| !l.text.trim().is_empty());
    if lines.is_empty() {
        return Vec::new();
    }
    // 1. Склеить фрагменты одной строки (детектор иногда режет строку на куски).
    lines.sort_by(|a, b| (a.y + a.h / 2.0).total_cmp(&(b.y + b.h / 2.0)));
    let mut rows: Vec<Vec<Line>> = Vec::new();
    for l in lines {
        let cy = l.y + l.h / 2.0;
        match rows.last_mut() {
            Some(row) if (cy - (row[0].y + row[0].h / 2.0)).abs() < row[0].h.min(l.h) * 0.5 => {
                row.push(l)
            }
            _ => rows.push(vec![l]),
        }
    }
    let rows: Vec<Line> = rows.into_iter().map(merge_row).collect();

    // 2. Мерки страницы: высота строки, шаг строк, края колонки текста.
    let line_h = median(rows.iter().map(|r| r.h)).unwrap_or(1.0);
    let known = |r: &&Line| r.style.x_height > 0.0;
    let xh = median(rows.iter().filter(known).map(|r| r.style.x_height)).unwrap_or(line_h / 2.0);
    let pitch = median(
        rows.windows(2)
            .filter(|w| w[0].style.x_height > 0.0 && w[1].style.x_height > 0.0)
            .map(|w| w[1].style.baseline - w[0].style.baseline)
            // Шаг внутри абзаца — до двух высот строки.
            .filter(|&d| d > 0.0 && d < line_h * 2.0),
    );
    let (left, right) = col.unwrap_or_else(|| extent(&rows));

    // 3. Абзацы.
    let mut blocks: Vec<Vec<Line>> = Vec::new();
    for (i, r) in rows.iter().enumerate() {
        let new_par = match i {
            0 => true,
            _ => {
                let prev = &rows[i - 1];
                let gap = match pitch {
                    Some(p) if r.style.x_height > 0.0 && prev.style.x_height > 0.0 => {
                        r.style.baseline - prev.style.baseline > p * 1.4
                    }
                    _ => r.y - (prev.y + prev.h) > line_h * 0.9,
                };
                let indent = r.x - left > line_h * 1.2;
                let short_prev = prev.x + prev.w < right * 0.8;
                // Первое слово строки влезло бы в конец предыдущей — значит,
                // там ручной разрыв: новый абзац («Директор …» / «Бухгалтер …»).
                // Строка, кончающаяся дефисом, — перенос слова, не разрыв.
                let fits = !prev.text.trim_end().ends_with('-')
                    && r.words()
                        .first()
                        .and_then(|w| w.bbox)
                        .is_some_and(|b| prev.x + prev.w + SPACE_XH * xh + b.w < right - xh * 0.5);
                gap || fits
                    || (indent && short_prev)
                    || (r.h > line_h * 1.4) != (prev.h > line_h * 1.4)
            }
        };
        if new_par {
            blocks.push(Vec::new());
        }
        blocks.last_mut().unwrap().push(r.clone());
    }

    blocks
        .into_iter()
        .map(|ls| {
            let tall = ls.iter().all(|l| l.h > line_h * 1.4);
            let words: Vec<Word> = ls.iter().flat_map(Line::words).collect();
            // Перенос со знаком дефиса: «стро-» + «ка» → «строка».
            let mut merged: Vec<Word> = Vec::new();
            for w in words {
                if let Some(prev) = merged.last_mut() {
                    if prev.text.ends_with('-')
                        && prev.text.chars().count() > 2
                        && w.text.chars().next().is_some_and(char::is_lowercase)
                    {
                        prev.text.pop();
                        prev.text.push_str(&w.text);
                        prev.confidence = prev.confidence.min(w.confidence);
                        continue;
                    }
                }
                merged.push(w);
            }
            let x0 = ls.iter().map(|l| l.x).fold(f32::INFINITY, f32::min);
            let y0 = ls[0].y;
            let x1 = ls.iter().map(|l| l.x + l.w).fold(0.0, f32::max);
            let y1 = ls.last().map(|l| l.y + l.h).unwrap_or(y0);

            let style = block_style(&ls, page_face);
            let mut format = block_format(&ls, left, right, xh.max(1.0));
            let own_pitch = median(
                ls.windows(2)
                    .map(|w| w[1].style.baseline - w[0].style.baseline)
                    .filter(|&d| d > 0.0),
            );
            format.line_pitch = own_pitch.or(pitch);
            if ls[0].style.x_height > 0.0 {
                let first = ls[0].style.baseline;
                format.first_baseline = Some(first);
                format.baselines = ls.iter().map(|l| l.style.baseline).collect();
                if let (Some(pb), Some(p)) = (*prev_baseline, format.line_pitch) {
                    format.space_before = (first - pb - p).max(0.0);
                }
                *prev_baseline = Some(ls.last().map_or(first, |l| l.style.baseline));
            }
            Block {
                kind: if tall && ls.len() <= 2 {
                    BlockKind::Heading
                } else {
                    BlockKind::Paragraph
                },
                words: merged,
                bbox: Some(Rect {
                    x: x0,
                    y: y0,
                    w: x1 - x0,
                    h: y1 - y0,
                }),
                source: Source::Ocr,
                style,
                format,
            }
        })
        .collect()
}

/// Собрать страницу: картинки, таблицы, колонки, абзацы — в порядке
/// чтения.
pub fn blocks_from_page(read: PageRead) -> Vec<Block> {
    let PageRead {
        mut lines,
        tables,
        pictures,
        ..
    } = read;
    lines.retain(|l| !l.text.trim().is_empty());
    let face = majority_face(&lines);
    let inside = |r: &Rect, l: &Line| {
        let (cx, cy) = (l.x + l.w / 2.0, l.y + l.h / 2.0);
        cx >= r.x && cx <= r.x + r.w && cy >= r.y && cy <= r.y + r.h
    };
    // 1. Узор картинок — не текст.
    lines.retain(|l| !pictures.iter().any(|p| inside(&p.rect, l)));
    let mut items: Vec<Item> = Vec::new();
    for p in pictures {
        items.push(Item::Atom(Block {
            kind: BlockKind::Image { image: p.image },
            words: Vec::new(),
            bbox: Some(p.rect),
            source: Source::Ocr,
            style: TextStyle::default(),
            format: ParaFormat::default(),
        }));
    }
    // 2. Таблицы: строки внутри сетки — по ячейкам.
    for t in tables {
        let r = Rect {
            x: t.cols[0],
            y: t.rows[0],
            w: t.cols[t.cols.len() - 1] - t.cols[0],
            h: t.rows[t.rows.len() - 1] - t.rows[0],
        };
        let (cells_lines, rest): (Vec<Line>, Vec<Line>) =
            lines.into_iter().partition(|l| inside(&r, l));
        lines = rest;
        items.push(Item::Atom(table_block(&t, r, &cells_lines, face)));
    }
    items.extend(lines.into_iter().map(Item::Line));
    let xh = median(items.iter().filter_map(|i| match i {
        Item::Line(l) if l.style.x_height > 0.0 => Some(l.style.x_height),
        _ => None,
    }))
    .unwrap_or(10.0);
    let line_h = median(items.iter().filter_map(|i| match i {
        Item::Line(l) => Some(l.h),
        _ => None,
    }))
    .unwrap_or(2.0 * xh);
    // 3. Разрез X-Y и абзацы.
    let mut prev = None;
    build(items, xh, line_h, face, &mut prev, None)
}

/// Строка или готовый блок (таблица, картинка) при разрезе страницы.
enum Item {
    Line(Line),
    Atom(Block),
}

impl Item {
    fn rect(&self) -> Rect {
        match self {
            Item::Line(l) => l.rect(),
            Item::Atom(b) => b.bbox.unwrap_or_default(),
        }
    }
}

/// Коридор между колонками — не уже этого (x-высоты).
const GUTTER_XH: f32 = 2.0;
/// Горизонтальный разрез — по промежутку больше этой доли высоты строки
/// (между строками абзаца промежуток меньше, пустая строка — больше).
const BAND_GAP: f32 = 0.7;

/// Разрезать область и собрать блоки в порядке чтения.
/// `col` — края колонки, в которой лежит область (полосы колонки
/// наследуют их: короткие строки подписи меряются по колонке, а не по
/// себе); `None` — по самой области.
fn build(
    items: Vec<Item>,
    xh: f32,
    line_h: f32,
    face: Option<Face>,
    prev: &mut Option<f32>,
    col: Option<(f32, f32)>,
) -> Vec<Block> {
    if items.is_empty() {
        return Vec::new();
    }
    let col = col.or_else(|| {
        let rects: Vec<Rect> = items.iter().map(Item::rect).collect();
        Some((
            rects.iter().map(|r| r.x).fold(f32::INFINITY, f32::min),
            rects.iter().map(|r| r.x + r.w).fold(0.0, f32::max),
        ))
    });
    // Колонки: коридор по x, свободный во всю высоту области.
    if let Some(cols) = split(&items, true, GUTTER_XH * xh) {
        let parts = partition(items, &cols, true);
        if parts.iter().filter(|p| p.len() >= 2).count() >= 2 {
            let columns: Vec<Vec<Block>> = parts
                .into_iter()
                .map(|p| build(p, xh, line_h, face, &mut None, None))
                .collect();
            let bbox = columns
                .iter()
                .flatten()
                .filter_map(|b| b.bbox)
                .reduce(Rect::union);
            *prev = None;
            return vec![Block {
                kind: BlockKind::Columns { columns },
                words: Vec::new(),
                bbox,
                source: Source::Ocr,
                style: TextStyle::default(),
                format: ParaFormat::default(),
            }];
        }
        // Коридор отделил одну-две строки (подпись сбоку) — не колонки.
        return leaf(merge_parts(parts), face, prev, col);
    }
    // Полосы сверху вниз по большим промежуткам.
    if let Some(cuts) = split(&items, false, BAND_GAP * line_h) {
        let parts = partition(items, &cuts, false);
        if parts.len() > 1 {
            return parts
                .into_iter()
                .flat_map(|p| build(p, xh, line_h, face, prev, col))
                .collect();
        }
        return leaf(merge_parts(parts), face, prev, col);
    }
    leaf(items, face, prev, col)
}

fn merge_parts(parts: Vec<Vec<Item>>) -> Vec<Item> {
    parts.into_iter().flatten().collect()
}

/// Конечная область: абзацы из строк, блоки-атомы на своих местах по y.
fn leaf(
    mut items: Vec<Item>,
    face: Option<Face>,
    prev: &mut Option<f32>,
    col: Option<(f32, f32)>,
) -> Vec<Block> {
    items.sort_by(|a, b| a.rect().y.total_cmp(&b.rect().y));
    let mut out = Vec::new();
    let mut run: Vec<Line> = Vec::new();
    for it in items {
        match it {
            Item::Line(l) => run.push(l),
            Item::Atom(b) => {
                out.extend(paragraphs(std::mem::take(&mut run), face, prev, col));
                *prev = None;
                out.push(b);
            }
        }
    }
    out.extend(paragraphs(run, face, prev, col));
    out
}

/// Места разреза: середины промежутков между занятыми отрезками (по x
/// для `vertical`, иначе по y) не уже `min_gap`. `None` — разрезать
/// негде.
fn split(items: &[Item], vertical: bool, min_gap: f32) -> Option<Vec<f32>> {
    let mut spans: Vec<(f32, f32)> = items
        .iter()
        .map(|i| {
            let r = i.rect();
            if vertical {
                (r.x, r.x + r.w)
            } else {
                (r.y, r.y + r.h)
            }
        })
        .collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut cuts = Vec::new();
    let mut end = spans[0].1;
    for &(s, e) in &spans[1..] {
        if s - end >= min_gap {
            cuts.push((s + end) / 2.0);
        }
        end = end.max(e);
    }
    (!cuts.is_empty()).then_some(cuts)
}

/// Разложить по частям между разрезами (по центру рамки).
fn partition(items: Vec<Item>, cuts: &[f32], vertical: bool) -> Vec<Vec<Item>> {
    let mut parts: Vec<Vec<Item>> = (0..=cuts.len()).map(|_| Vec::new()).collect();
    for it in items {
        let r = it.rect();
        let c = if vertical {
            r.x + r.w / 2.0
        } else {
            r.y + r.h / 2.0
        };
        let k = cuts.iter().filter(|&&x| c > x).count();
        parts[k].push(it);
    }
    parts.retain(|p| !p.is_empty());
    parts
}

/// Таблица: слова строк внутри сетки — по ячейкам (по центру слова).
fn table_block(t: &TableGrid, r: Rect, lines: &[Line], face: Option<Face>) -> Block {
    let (nr, nc) = (t.rows.len() - 1, t.cols.len() - 1);
    let mut cells: Vec<Vec<Vec<(f32, f32, String)>>> = vec![vec![Vec::new(); nc]; nr];
    let mut words = Vec::new();
    for l in lines {
        for w in l.words() {
            let Some(b) = w.bbox else { continue };
            let (cx, cy) = (b.x + b.w / 2.0, b.y + b.h / 2.0);
            let ci = t.cols.iter().filter(|&&x| cx > x).count();
            let ri = t.rows.iter().filter(|&&y| cy > y).count();
            if (1..=nc).contains(&ci) && (1..=nr).contains(&ri) {
                cells[ri - 1][ci - 1].push((b.y, b.x, w.text.clone()));
            }
            words.push(w);
        }
    }
    let rows = cells
        .into_iter()
        .map(|row| {
            row.into_iter()
                .map(|mut c| {
                    // По строкам, слева направо (строка — до полувысоты).
                    c.sort_by(|a, b| a.0.total_cmp(&b.0));
                    let mut lines: Vec<Vec<(f32, f32, String)>> = Vec::new();
                    for w in c {
                        match lines.last_mut() {
                            Some(l) if (w.0 - l[0].0).abs() < 1.0 + (r.h / nr as f32) * 0.25 => {
                                l.push(w)
                            }
                            _ => lines.push(vec![w]),
                        }
                    }
                    lines
                        .into_iter()
                        .map(|mut l| {
                            l.sort_by(|a, b| a.1.total_cmp(&b.1));
                            l.into_iter().map(|w| w.2).collect::<Vec<_>>().join(" ")
                        })
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .collect()
        })
        .collect();
    let style = if lines.is_empty() {
        TextStyle::default()
    } else {
        block_style(lines, face)
    };
    Block {
        kind: BlockKind::Table {
            rows,
            cols: t.cols.clone(),
            rows_y: t.rows.clone(),
        },
        words,
        bbox: Some(r),
        source: Source::Ocr,
        style,
        format: ParaFormat::default(),
    }
}

/// Края строк по x.
fn extent(rows: &[Line]) -> (f32, f32) {
    (
        rows.iter().map(|r| r.x).fold(f32::INFINITY, f32::min),
        rows.iter().map(|r| r.x + r.w).fold(0.0, f32::max),
    )
}

/// Ширина пробела в x-высотах (у Times и Arial около 0.25 em ≈ 0.55 x).
const SPACE_XH: f32 = 0.55;

fn median(v: impl Iterator<Item = f32>) -> Option<f32> {
    let mut v: Vec<f32> = v.collect();
    if v.is_empty() {
        return None;
    }
    v.sort_by(f32::total_cmp);
    Some(v[v.len() / 2])
}

/// Начертание, за которое больше всего текста (по длине строк).
fn majority_face(ls: &[Line]) -> Option<Face> {
    let mut votes: Vec<(Face, usize)> = Vec::new();
    for l in ls {
        let Some(f) = l.style.face else { continue };
        let n = l.text.chars().count();
        match votes.iter_mut().find(|v| v.0 == f) {
            Some(v) => v.1 += n,
            None => votes.push((f, n)),
        }
    }
    votes.into_iter().max_by_key(|v| v.1).map(|v| v.0)
}

/// Шрифт и кегль абзаца.
fn block_style(ls: &[Line], page_face: Option<Face>) -> TextStyle {
    let Some(face) = majority_face(ls).or(page_face) else {
        return TextStyle::default();
    };
    // Кегль по высотам букв, а если их мало — по x-высоте.
    let by_glyphs = median(ls.iter().map(|l| l.style.size).filter(|&v| v > 0.0));
    let xh = median(ls.iter().map(|l| l.style.x_height).filter(|&v| v > 0.0));
    // Жирность — относительно основного текста: размытый скан или снимок
    // делает жирным всё, а сплошь жирные документы редки.
    let body_bold = page_face.is_some_and(|f| f.bold);
    let bold = face.bold && !body_bold;
    let face = Face::new(face.family, bold, face.italic);
    TextStyle {
        font: Some(face.family.docx_name().to_owned()),
        size: by_glyphs.or(xh.map(|xh| crate::classify::font_size_px(face, xh))),
        bold,
        italic: face.italic,
    }
}

/// Выравнивание и отступы абзаца относительно колонки [`left`, `right`].
fn block_format(ls: &[Line], left: f32, right: f32, xh: f32) -> ParaFormat {
    let tol = (xh * 0.8).max((right - left) * 0.01);
    // По ширине края строк совпадают до пикселя; у текста «влево» правый
    // край гуляет на длину слова.
    let tight = (xh * 0.25).max(2.0);
    let col_mid = (left + right) / 2.0;
    let at_left = |l: &Line| (l.x - left).abs() <= tol;
    let at_right = |l: &Line| (right - (l.x + l.w)).abs() <= tol;
    let centered = |l: &Line| ((l.x + l.w / 2.0) - col_mid).abs() <= tol;
    let mut f = ParaFormat::default();
    if ls.len() == 1 {
        let l = &ls[0];
        if !at_left(l) && centered(l) {
            f.align = Align::Center;
        } else if !at_left(l) && at_right(l) {
            f.align = Align::Right;
        } else {
            f.align = Align::Left;
            let indent = l.x - left;
            if indent > tol / 2.0 {
                f.first_line = indent;
            }
        }
        return f;
    }
    // Все строки, кроме последней, — во всю ширину: по ширине.
    let body = &ls[..ls.len() - 1];
    let rest = &ls[1..];
    let rest_left = rest.iter().map(|l| l.x).fold(f32::INFINITY, f32::min);
    let flush = |l: &Line| (right - (l.x + l.w)).abs() <= tight;
    // Одна полная строка ничего не говорит: она может просто оказаться
    // самой длинной на странице.
    if body.len() >= 2 && body.iter().all(flush) && rest.iter().all(at_left) {
        f.align = Align::Justify;
    } else if ls.iter().all(centered) && !ls.iter().all(at_left) {
        f.align = Align::Center;
        return f;
    } else if ls.iter().all(at_right) && !ls.iter().all(at_left) {
        f.align = Align::Right;
        return f;
    }
    f.left = (rest_left - left).max(0.0);
    if f.left <= tol {
        f.left = 0.0;
    }
    let first = ls[0].x - rest_left;
    if first.abs() > tol / 2.0 {
        f.first_line = first;
    }
    f
}

fn merge_row(mut row: Vec<Line>) -> Line {
    row.sort_by(|a, b| a.x.total_cmp(&b.x));
    let x0 = row.iter().map(|l| l.x).fold(f32::INFINITY, f32::min);
    let y0 = row.iter().map(|l| l.y).fold(f32::INFINITY, f32::min);
    let x1 = row.iter().map(|l| l.x + l.w).fold(0.0, f32::max);
    let y1 = row.iter().map(|l| l.y + l.h).fold(0.0, f32::max);
    let n = row.len() as f32;
    let words = row.iter().flat_map(Line::words).collect();
    // Стиль — от самого длинного куска.
    let style: LineStyle = row
        .iter()
        .max_by_key(|l| l.text.chars().count())
        .map(|l| l.style)
        .unwrap_or_default();
    Line {
        words,
        text: row
            .iter()
            .map(|l| l.text.trim())
            .collect::<Vec<_>>()
            .join(" "),
        confidence: row.iter().map(|l| l.confidence).sum::<f32>() / n,
        x: x0,
        y: y0,
        w: x1 - x0,
        h: y1 - y0,
        style,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(t: &str, x: f32, y: f32, w: f32) -> Line {
        Line {
            text: t.into(),
            confidence: 0.9,
            x,
            y,
            w,
            h: 20.0,
            ..Default::default()
        }
    }

    #[test]
    fn paragraphs_and_hyphens() {
        let b = blocks_from_lines(vec![
            l("стро-", 120.0, 12.0, 80.0),
            l("Первая", 10.0, 10.0, 100.0),
            l("ка абзаца.", 10.0, 36.0, 150.0),
            l("Новый абзац", 10.0, 90.0, 300.0),
        ]);
        assert_eq!(b.len(), 2);
        assert_eq!(b[0].text(), "Первая строка абзаца.");
        assert_eq!(b[1].text(), "Новый абзац");
        // Рамки слов на месте; у перенесённого слова — рамка первой части.
        let w = &b[0].words;
        assert!(w.iter().all(|w| w.bbox.is_some()));
        assert_eq!(w[1].text, "строка");
        assert_eq!(w[1].bbox.unwrap().x, 120.0);
        assert_eq!(b[1].words[1].bbox.unwrap().y, 90.0);
    }

    /// Строка с базовой линией и x-высотой 10.
    fn sl(t: &str, x: f32, base: f32, w: f32) -> Line {
        Line {
            text: t.into(),
            confidence: 0.9,
            x,
            y: base - 15.0,
            w,
            h: 20.0,
            style: LineStyle {
                x_height: 10.0,
                baseline: base,
                face: Some(Face::new(glyph_fonts::Family::Serif, false, false)),
                size: 0.0,
            },
            ..Default::default()
        }
    }

    #[test]
    fn columns_table_and_picture_in_reading_order() {
        let mut lines = vec![sl("Заголовок страницы во всю ширину", 100.0, 50.0, 400.0)];
        // Две колонки 100..280 и 320..500, по три строки.
        for k in 0..3 {
            let b = 100.0 + 24.0 * k as f32;
            lines.push(sl(&format!("левая строка {k}"), 100.0, b, 180.0));
            lines.push(sl(&format!("правая строка {k}"), 320.0, b, 180.0));
        }
        // Таблица 2×2 ниже: 100..500 × 200..260, слова в ячейках.
        let cell = |t: &str, x: f32, base: f32| {
            let mut l = sl(t, x, base, 60.0);
            l.words = vec![Word {
                text: t.into(),
                confidence: 1.0,
                bbox: Some(Rect {
                    x,
                    y: base - 15.0,
                    w: 60.0,
                    h: 20.0,
                }),
            }];
            l
        };
        lines.push(cell("А1", 110.0, 222.0));
        lines.push(cell("Б1", 310.0, 222.0));
        lines.push(cell("А2", 110.0, 252.0));
        lines.push(cell("Б2", 310.0, 252.0));
        // «Текст» внутри картинки — узор, его быть не должно.
        lines.push(sl("шум", 120.0, 330.0, 50.0));
        let read = PageRead {
            lines,
            width: 600.0,
            height: 800.0,
            tables: vec![TableGrid {
                cols: vec![100.0, 300.0, 500.0],
                rows: vec![200.0, 230.0, 260.0],
            }],
            pictures: vec![crate::Picture {
                rect: Rect {
                    x: 100.0,
                    y: 300.0,
                    w: 200.0,
                    h: 100.0,
                },
                image: None,
            }],
        };
        let b = blocks_from_page(read);
        let kinds: Vec<&str> = b
            .iter()
            .map(|b| match &b.kind {
                BlockKind::Columns { .. } => "колонки",
                BlockKind::Table { .. } => "таблица",
                BlockKind::Image { .. } => "картинка",
                _ => "абзац",
            })
            .collect();
        assert_eq!(kinds, ["абзац", "колонки", "таблица", "картинка"]);
        let BlockKind::Columns { columns } = &b[1].kind else {
            unreachable!()
        };
        assert_eq!(columns.len(), 2);
        assert!(
            b[1].text().starts_with("левая строка 0 левая строка 1"),
            "{}",
            b[1].text()
        );
        let BlockKind::Table { rows, .. } = &b[2].kind else {
            unreachable!()
        };
        assert_eq!(
            rows,
            &vec![
                vec!["А1".to_string(), "Б1".into()],
                vec!["А2".into(), "Б2".into()]
            ]
        );
        assert!(!b.iter().any(|b| b.text().contains("шум")));
    }

    #[test]
    fn alignment_indent_and_spacing() {
        let b = blocks_from_lines(vec![
            // Заголовок по центру колонки 100..500.
            sl("ДОГОВОР", 250.0, 50.0, 100.0),
            // Абзац по ширине с красной строкой 30 и шагом 24.
            sl("Первая строка абзаца с отступом", 130.0, 110.0, 370.0),
            sl("вторая строка абзаца во всю ширину", 100.0, 134.0, 400.0),
            sl("последняя короткая.", 100.0, 158.0, 150.0),
            // Подпись справа.
            sl("Директор", 400.0, 230.0, 100.0),
        ]);
        assert_eq!(b.len(), 3);
        assert_eq!(b[0].format.align, Align::Center);
        assert_eq!(b[1].format.align, Align::Justify);
        assert_eq!(b[1].format.first_line, 30.0);
        assert_eq!(b[1].format.line_pitch, Some(24.0));
        assert_eq!(b[2].format.align, Align::Right);
        // От последней строки абзаца (158) до подписи (230) — 72 = 24 + 48.
        assert_eq!(b[2].format.space_before, 48.0);
        assert_eq!(b[1].style.font.as_deref(), Some("Times New Roman"));
        let size = b[1].style.size.unwrap();
        assert!(
            (20.0..24.0).contains(&size),
            "кегль {size} px при x-высоте 10"
        );
    }
}
