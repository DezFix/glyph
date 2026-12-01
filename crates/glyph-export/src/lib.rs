//! Экспортёры читают только [`Document`] и ничего не знают про OCR.

use std::fs::File;
use std::path::Path;

use docx_rs::{
    AlignmentType, Docx, DrawingPosition, HeightRule, LineSpacing, LineSpacingType, PageMargin,
    Paragraph, Pic, RelativeFromHType, RelativeFromVType, Run, RunFonts, SpecialIndentType, Table,
    TableCell, TableCellMargins, TableLayoutType, TablePositionProperty, TableRow, VAlignType,
    WidthType,
};
use glyph_core::{Align, Block, BlockKind, Document, Error, Page, Rect, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Docx,
    Txt,
}

impl Format {
    pub fn from_path(path: &Path) -> Option<Self> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "docx" => Some(Self::Docx),
            "txt" => Some(Self::Txt),
            _ => None,
        }
    }
}

/// Как собирать Word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// Обычный документ: абзацы, колонки, таблицы — удобно править.
    #[default]
    Editable,
    /// Точная копия: каждая строка в рамке на своём месте листа, длина
    /// строки подогнана межбуквенным интервалом, таблицы и картинки на
    /// своих местах. Выглядит как оригинал, править менее удобно.
    Exact,
}

pub fn export(doc: &Document, path: &Path, format: Format) -> Result<()> {
    export_with(doc, path, format, Mode::Editable)
}

pub fn export_with(doc: &Document, path: &Path, format: Format, mode: Mode) -> Result<()> {
    let werr = |msg: String| Error::Write {
        path: path.to_owned(),
        msg,
    };
    match format {
        Format::Txt => std::fs::write(path, doc.plain_text()).map_err(|e| werr(e.to_string())),
        Format::Docx => {
            let file = File::create(path).map_err(|e| werr(e.to_string()))?;
            let d = match mode {
                Mode::Editable => to_docx(doc),
                Mode::Exact => to_docx_exact(doc),
            };
            d.build().pack(file).map_err(|e| werr(e.to_string()))
        }
    }
}

/// Пункт — 20 твипов (единица размеров Word).
const TWIPS: f32 = 20.0;

/// Лист и поля в пунктах.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Geometry {
    pub width: f32,
    pub height: f32,
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
}

/// Лист и поля страницы по распознанной вёрстке: поля — края текста.
/// `None`, если вёрстки нет (текстовый слой PDF: абзацы без рамок).
pub fn geometry(page: &Page) -> Option<Geometry> {
    let k = page.pt_per_unit.unwrap_or(1.0);
    let laid: Vec<&Block> = page
        .blocks
        .iter()
        .filter(|b| b.bbox.is_some() && b.format.first_baseline.is_some())
        .collect();
    let first = laid.first()?;
    let left = laid
        .iter()
        .filter_map(|b| b.bbox)
        .map(|r| r.x)
        .fold(f32::INFINITY, f32::min);
    let right = laid
        .iter()
        .filter_map(|b| b.bbox)
        .map(|r| r.x + r.w)
        .fold(0.0, f32::max);
    let pitch = first.format.line_pitch.unwrap_or(first.bbox?.h);
    // Word ставит базовую линию первой строки примерно на 0.8 шага
    // строк ниже верхнего поля.
    let top = first.format.first_baseline? - 0.8 * pitch;
    let bottom_text = laid
        .iter()
        .filter_map(|b| b.bbox)
        .map(|r| r.y + r.h)
        .fold(0.0, f32::max);
    // Нижнее поле — не больше настоящего и не больше 1 см: небольшая
    // погрешность шага строк не должна выталкивать текст на новую страницу.
    let bottom = (page.height - bottom_text).clamp(0.0, 28.0 / k);
    let (mut width, mut height) = (page.width * k, page.height * k);
    // Почти стандартный лист — точно стандартный.
    for (w, h) in PAPER_PT {
        for (w, h) in [(w, h), (h, w)] {
            if (width / w - 1.0).abs() < 0.005 && (height / h - 1.0).abs() < 0.005 {
                (width, height) = (w, h);
            }
        }
    }
    // Правый край текста «влево» неровный, самая длинная строка не
    // доходит до поля. Поле — там, где переносы оригинала: каждая
    // перенесённая строка влезла, а следующее слово уже нет.
    let (lo, hi) = wrap_bounds(&laid, right);
    let symmetric = page.width - left;
    let edge = if symmetric >= lo && symmetric < hi {
        symmetric
    } else if hi.is_finite() && hi > lo {
        (lo + hi) / 2.0
    } else {
        lo
    };
    let left = left.max(0.0) * k;
    let right = (page.width - edge).max(0.0) * k;
    Some(Geometry {
        width,
        height,
        left,
        right,
        top: top.max(0.0) * k,
        bottom: bottom * k,
    })
}

/// Где может быть правый край колонки, чтобы строки переносились как в
/// оригинале: не левее самой длинной строки (`widest`) и левее, чем край
/// любой перенесённой строки плюс пробел и следующее слово.
fn wrap_bounds(blocks: &[&Block], widest: f32) -> (f32, f32) {
    let mut hi = f32::INFINITY;
    for b in blocks {
        if matches!(b.format.align, Align::Center | Align::Right) {
            continue;
        }
        let ws: Vec<Rect> = b.words.iter().filter_map(|w| w.bbox).collect();
        // Пробел — медиана промежутков между словами одной строки.
        let mut gaps: Vec<f32> = ws
            .windows(2)
            .filter(|p| p[1].x > p[0].x)
            .map(|p| p[1].x - (p[0].x + p[0].w))
            .collect();
        if gaps.is_empty() {
            continue;
        }
        gaps.sort_by(f32::total_cmp);
        let space = gaps[gaps.len() / 2];
        for p in ws.windows(2) {
            // Перенос: следующее слово левее (новая строка).
            if p[1].x < p[0].x {
                hi = hi.min(p[0].x + p[0].w + space + p[1].w);
            }
        }
    }
    (widest, hi)
}

/// Начертание вшитого шрифта, которым Word нарисует блок.
fn face_of(style: &glyph_core::TextStyle) -> Option<glyph_fonts::Face> {
    let font = style.font.as_deref()?;
    glyph_fonts::FACES
        .iter()
        .map(|f| f.0)
        .find(|f| f.family.docx_name() == font && f.bold == style.bold && f.italic == style.italic)
}

/// Строки абзаца, как их разобьёт Word: жадно по словам, ширины — по
/// шрифту и кеглю (пункты), без кернинга, как в Word по умолчанию.
/// Число слов в каждой строке.
pub fn word_breaks(
    words: &[&str],
    face: glyph_fonts::Face,
    size_pt: f32,
    width_pt: f32,
    first_pt: f32,
) -> Vec<usize> {
    let font = glyph_fonts::font(face).expect("шрифт вшит");
    let w = |s: &str| -> f32 {
        s.chars()
            .map(|c| font.metrics(c, size_pt).advance_width)
            .sum()
    };
    let space = w(" ");
    let mut lines = Vec::new();
    let (mut n, mut used) = (0usize, 0f32);
    for word in words {
        let ww = w(word);
        let limit = if lines.is_empty() {
            width_pt - first_pt
        } else {
            width_pt
        };
        if n > 0 && used + space + ww > limit {
            lines.push(n);
            (n, used) = (0, 0.0);
        }
        used += if n > 0 { space + ww } else { ww };
        n += 1;
    }
    if n > 0 {
        lines.push(n);
    }
    lines
}

/// Число слов в строках оригинала: новая строка — когда следующее слово
/// начинается левее предыдущего (слова идут в порядке чтения).
pub fn source_breaks(b: &Block) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    let mut last_x: Option<f32> = None;
    for w in &b.words {
        let Some(r) = w.bbox else { continue };
        match last_x {
            Some(x) if r.x > x => *out.last_mut().expect("строка есть") += 1,
            _ => out.push(1),
        }
        last_x = Some(r.x);
    }
    out
}

/// Перенесёт ли Word строки абзаца как в оригинале (лист `g`, кегль `size_pt`).
pub fn breaks_match(b: &Block, g: &Geometry, k: f32, size_pt: f32) -> Option<bool> {
    let face = face_of(&b.style)?;
    let words: Vec<&str> = b.words.iter().map(|w| w.text.as_str()).collect();
    let width = g.width - g.left - g.right - (b.format.left + b.format.right) * k;
    let got = word_breaks(&words, face, size_pt, width, b.format.first_line * k);
    Some(got == source_breaks(b))
}

/// Кегль в пунктах, как он попадёт в Word (до 0.5 пт).
fn size_pt(b: &Block, k: f32) -> Option<f32> {
    Some((b.style.size? * k * 2.0).round() / 2.0)
}

/// Подогнать кегль под переносы оригинала: x-высота на размытой
/// странице или снимке даёт кегль с ошибкой до полупункта, а полпункта
/// меняют переносы. Для каждой группы абзацев одного шрифта и кегля
/// берётся поправка −0.5 / 0 / +0.5 пт, при которой Word разобьёт на
/// строки так же, как в оригинале, больше всего абзацев (при равенстве —
/// без поправки).
pub fn fit_page(page: &mut Page) {
    let Some(g) = geometry(page) else { return };
    let k = page.pt_per_unit.unwrap_or(1.0);
    // (шрифт, жирный, курсив, кегль в полупунктах) → абзацы.
    type Key = (String, bool, bool, i32);
    let mut groups: Vec<(Key, Vec<usize>)> = Vec::new();
    for (i, b) in page.blocks.iter().enumerate() {
        let (Some(font), Some(sz)) = (b.style.font.clone(), size_pt(b, k)) else {
            continue;
        };
        if b.words.len() < 4 {
            continue;
        }
        let key = (font, b.style.bold, b.style.italic, (sz * 2.0) as i32);
        match groups.iter_mut().find(|g| g.0 == key) {
            Some(g) => g.1.push(i),
            None => groups.push((key, vec![i])),
        }
    }
    for ((_, _, _, half), members) in groups {
        let base = half as f32 / 2.0;
        let score = |d: f32| {
            members
                .iter()
                .filter(|&&i| breaks_match(&page.blocks[i], &g, k, base + d) == Some(true))
                .count()
        };
        let mut best = (score(0.0), 0.0);
        for d in [-0.5, 0.5] {
            let s = score(d);
            if s > best.0 {
                best = (s, d);
            }
        }
        if best.1 != 0.0 {
            for &i in &members {
                page.blocks[i].style.size = Some((base + best.1) / k);
            }
        }
    }
}

/// Стандартные листы в пунктах: A4, Letter, Legal, A5, A3.
const PAPER_PT: [(f32, f32); 5] = [
    (595.28, 841.89),
    (612.0, 792.0),
    (612.0, 1008.0),
    (419.53, 595.28),
    (841.89, 1190.55),
];

fn tw(pt: f32) -> i32 {
    (pt * TWIPS).round() as i32
}

/// Абзац Word по блоку: шрифт, кегль, выравнивание, отступы, шаг строк.
fn paragraph(block: &Block, k: f32) -> Paragraph {
    let st = &block.style;
    let mut run = Run::new().add_text(block.text());
    if let Some(font) = &st.font {
        run = run.fonts(
            RunFonts::new()
                .ascii(font)
                .hi_ansi(font)
                .cs(font)
                .east_asia(font),
        );
    }
    if let Some(size) = st.size {
        // Кегль в половинах пункта, округление до 0.5 пт.
        run = run.size(((size * k * 2.0).round() as usize).max(2));
    }
    if st.bold {
        run = run.bold();
    }
    if st.italic {
        run = run.italic();
    }
    let f = &block.format;
    let mut p = Paragraph::new().add_run(run).widow_control(false);
    p = p.align(match f.align {
        Align::Left => AlignmentType::Left,
        Align::Center => AlignmentType::Center,
        Align::Right => AlignmentType::Right,
        Align::Justify => AlignmentType::Both,
    });
    let special = match f.first_line {
        v if v > 0.0 => Some(SpecialIndentType::FirstLine(tw(v * k))),
        v if v < 0.0 => Some(SpecialIndentType::Hanging(tw(-v * k))),
        _ => None,
    };
    if f.left > 0.0 || f.right > 0.0 || special.is_some() {
        p = p.indent(Some(tw(f.left * k)), special, Some(tw(f.right * k)), None);
    }
    let mut spacing = LineSpacing::new()
        .before(tw(f.space_before * k) as u32)
        .after(0);
    if let Some(pitch) = f.line_pitch {
        spacing = spacing
            .line(tw(pitch * k))
            .line_rule(LineSpacingType::Exact);
    }
    p.line_spacing(spacing)
}

/// Вёрстка как в оригинале, где она известна (распознанные страницы):
/// лист, поля, шрифты и абзацы; иначе — потоковая (абзацы, заголовки,
/// таблицы). Каждая страница оригинала начинается с новой страницы.
pub fn to_docx(doc: &Document) -> Docx {
    let mut d = Docx::new();
    if let Some(g) = doc.pages.iter().find_map(geometry) {
        d = d
            .page_size(tw(g.width) as u32, tw(g.height) as u32)
            .page_margin(
                PageMargin::new()
                    .left(tw(g.left))
                    .right(tw(g.right))
                    .top(tw(g.top))
                    .bottom(tw(g.bottom))
                    .header(0)
                    .footer(0),
            );
    }
    for (i, page) in doc.pages.iter().enumerate() {
        let k = page.pt_per_unit.unwrap_or(1.0);
        let left = geometry(page).map_or(0.0, |g| g.left);
        let ctx = Ctx { k, left };
        for (j, child) in children(&page.blocks, &ctx).into_iter().enumerate() {
            let new_page = i > 0 && j == 0;
            d = match child {
                Child::P(p) => d.add_paragraph(p.page_break_before(new_page)),
                Child::T(t) => {
                    if new_page {
                        d = d.add_paragraph(Paragraph::new().page_break_before(true));
                    }
                    d.add_table(*t)
                }
            };
        }
    }
    d
}

/// Точная копия: строки в рамках с координатами листа.
pub fn to_docx_exact(doc: &Document) -> Docx {
    let mut d = Docx::new();
    if let Some(g) = doc.pages.iter().find_map(geometry) {
        d = d
            .page_size(tw(g.width) as u32, tw(g.height) as u32)
            .page_margin(
                PageMargin::new()
                    .left(tw(g.left))
                    .right(tw(g.right))
                    .top(tw(g.top))
                    .bottom(tw(g.bottom))
                    .header(0)
                    .footer(0),
            );
    }
    for (i, page) in doc.pages.iter().enumerate() {
        let k = page.pt_per_unit.unwrap_or(1.0);
        if i > 0 {
            d = d.add_paragraph(Paragraph::new().page_break_before(true));
        }
        for block in page.blocks.iter().flat_map(leaves) {
            match &block.kind {
                BlockKind::Table { rows, cols, rows_y } => {
                    let ctx = Ctx { k, left: 0.0 };
                    let mut t = table(block, rows, cols, &ctx);
                    if let (Some(&x), Some(&y)) = (cols.first(), rows_y.first()) {
                        t = t.position(
                            TablePositionProperty::new()
                                .horizontal_anchor("page")
                                .vertical_anchor("page")
                                .position_x(tw(x * k))
                                .position_y(tw(y * k)),
                        );
                    }
                    d = d.add_table(t);
                }
                BlockKind::Image { image } => {
                    let (Some(img), Some(r)) = (image, block.bbox) else {
                        continue;
                    };
                    let Some(png) = png(img) else { continue };
                    let pic = Pic::new_with_dimensions(png, img.width, img.height)
                        .size((r.w * k * EMU) as u32, (r.h * k * EMU) as u32)
                        .floating()
                        .relative_from_h(RelativeFromHType::Page)
                        .relative_from_v(RelativeFromVType::Page)
                        .position_h(DrawingPosition::Offset((r.x * k * EMU) as i32))
                        .position_v(DrawingPosition::Offset((r.y * k * EMU) as i32));
                    d = d.add_paragraph(Paragraph::new().add_run(Run::new().add_image(pic)));
                }
                BlockKind::Columns { .. } => {}
                _ => {
                    for p in framed_lines(block, k, page.width * k) {
                        d = d.add_paragraph(p);
                    }
                }
            }
        }
    }
    d
}

/// Блоки без колонок: колонки раскрываются в свои блоки.
fn leaves(b: &Block) -> Vec<&Block> {
    match &b.kind {
        BlockKind::Columns { columns } => columns.iter().flatten().flat_map(leaves).collect(),
        _ => vec![b],
    }
}

/// Слова абзаца по строкам оригинала (новая строка — слово левее
/// предыдущего).
pub fn word_lines(b: &Block) -> Vec<Vec<&glyph_core::Word>> {
    let mut out: Vec<Vec<&glyph_core::Word>> = Vec::new();
    let mut last_x: Option<f32> = None;
    for w in &b.words {
        let Some(r) = w.bbox else { continue };
        match (last_x, out.last_mut()) {
            (Some(x), Some(line)) if r.x > x => line.push(w),
            _ => out.push(vec![w]),
        }
        last_x = Some(r.x);
    }
    out
}

/// Межбуквенный интервал (пункты), с которым строка `text` шрифтом
/// `face` кеглем `size` займёт ширину `width` (как в оригинале).
pub fn fit_spacing(text: &str, face: glyph_fonts::Face, size: f32, width: f32) -> f32 {
    let font = glyph_fonts::font(face).expect("шрифт вшит");
    let natural: f32 = text
        .chars()
        .map(|c| font.metrics(c, size).advance_width)
        .sum();
    // Интервал добавляется после каждого знака, кроме последнего.
    let gaps = text.chars().count().saturating_sub(1).max(1) as f32;
    // Не больше пятой части кегля: дальше это уже другой шрифт.
    ((width - natural) / gaps).clamp(-size * 0.2, size * 0.2)
}

/// Высота строки в рамке и смещение базовой линии от верха рамки
/// (доли шага строк, как ставит Word при точном интервале).
const FRAME_BASE: f32 = 0.8;

/// Строки абзаца — абзацы в рамках на своих местах листа.
fn framed_lines(block: &Block, k: f32, page_w: f32) -> Vec<Paragraph> {
    let lines = word_lines(block);
    let size = block.style.size.map(|s| (s * k * 2.0).round() / 2.0);
    let face = face_of(&block.style);
    let pitch = block
        .format
        .line_pitch
        .map(|p| p * k)
        .or(size.map(|s| s * 1.15))
        .unwrap_or(14.0);
    let mut out = Vec::new();
    for (i, ws) in lines.iter().enumerate() {
        let text = ws
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let (Some(first), Some(last)) = (
            ws.first().and_then(|w| w.bbox),
            ws.last().and_then(|w| w.bbox),
        ) else {
            continue;
        };
        let (x, right) = (first.x * k, (last.x + last.w) * k);
        let baseline = match (block.format.baselines.get(i), block.format.first_baseline) {
            (Some(&b), _) if block.format.baselines.len() == lines.len() => b * k,
            (_, Some(fb)) => fb * k + i as f32 * pitch,
            // Нет базовой линии — по низу слова.
            _ => (first.y + first.h) * k,
        };
        let mut run = Run::new().add_text(&text);
        if let Some(font) = &block.style.font {
            run = run.fonts(
                RunFonts::new()
                    .ascii(font)
                    .hi_ansi(font)
                    .cs(font)
                    .east_asia(font),
            );
        }
        if let Some(sz) = size {
            run = run.size(((sz * 2.0).round() as usize).max(2));
            if let Some(face) = face {
                let cs = fit_spacing(&text, face, sz, right - x);
                run = run.character_spacing(tw(cs));
            }
        }
        if block.style.bold {
            run = run.bold();
        }
        if block.style.italic {
            run = run.italic();
        }
        // Рамка до правого края листа: строка не переносится, даже если
        // шрифт Word чуть шире.
        let width = (page_w - x).max(right - x);
        out.push(
            Paragraph::new()
                .add_run(run)
                .widow_control(false)
                .line_spacing(
                    LineSpacing::new()
                        .before(0)
                        .after(0)
                        .line(tw(pitch))
                        .line_rule(LineSpacingType::Exact),
                )
                .h_anchor("page")
                .v_anchor("page")
                .wrap("around")
                .h_rule("exact")
                .frame_x(tw(x))
                .frame_y(tw(baseline - FRAME_BASE * pitch))
                .frame_width(tw(width) as u32)
                .frame_height(tw(pitch) as u32),
        );
    }
    out
}

/// Масштаб страницы и левый край текста (пункты) — для отступов таблиц и
/// картинок.
struct Ctx {
    k: f32,
    left: f32,
}

/// Элемент тела документа Word.
enum Child {
    P(Box<Paragraph>),
    T(Box<Table>),
}

impl Child {
    fn p(p: Paragraph) -> Self {
        Child::P(Box::new(p))
    }
}

/// Пункт — 12700 EMU (единиц размеров картинок Word).
const EMU: f32 = 12700.0;

fn children(blocks: &[Block], ctx: &Ctx) -> Vec<Child> {
    let k = ctx.k;
    let mut out = Vec::new();
    for block in blocks {
        let styled = block.style.font.is_some() || block.format.first_baseline.is_some();
        match &block.kind {
            BlockKind::Table { rows, cols, .. } => {
                out.push(Child::T(Box::new(table(block, rows, cols, ctx))))
            }
            BlockKind::Image { image } => {
                let (Some(img), Some(r)) = (image, block.bbox) else {
                    continue;
                };
                let Some(png) = png(img) else { continue };
                let pic = Pic::new_with_dimensions(png, img.width, img.height)
                    .size((r.w * k * EMU) as u32, (r.h * k * EMU) as u32);
                let indent = (r.x * k - ctx.left).max(0.0);
                out.push(Child::p(
                    Paragraph::new()
                        .indent(Some(tw(indent)), None, None, None)
                        .add_run(Run::new().add_image(pic)),
                ));
            }
            BlockKind::Columns { columns } => {
                out.push(Child::T(Box::new(columns_table(columns, ctx))))
            }
            _ if styled => out.push(Child::p(paragraph(block, k))),
            BlockKind::Title => out.push(Child::p(
                Paragraph::new()
                    .align(AlignmentType::Center)
                    .add_run(Run::new().add_text(block.text()).bold().size(32)),
            )),
            BlockKind::Heading => out.push(Child::p(
                Paragraph::new().add_run(Run::new().add_text(block.text()).bold().size(26)),
            )),
            BlockKind::Paragraph => out.push(Child::p(
                Paragraph::new().add_run(Run::new().add_text(block.text())),
            )),
        }
    }
    out
}

/// Картинка в PNG.
fn png(img: &glyph_core::Image) -> Option<Vec<u8>> {
    let buf = image::RgbImage::from_raw(img.width, img.height, img.rgb.clone())?;
    let mut out = std::io::Cursor::new(Vec::new());
    buf.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

/// Таблица с линейками: ширины столбцов и высоты строк — по сетке.
fn table(block: &Block, rows: &[Vec<String>], cols: &[f32], ctx: &Ctx) -> Table {
    let k = ctx.k;
    let widths: Vec<usize> = cols
        .windows(2)
        .map(|w| tw((w[1] - w[0]) * k).max(1) as usize)
        .collect();
    let heights: Vec<f32> = match &block.kind {
        BlockKind::Table { rows_y, .. } => rows_y.windows(2).map(|w| (w[1] - w[0]) * k).collect(),
        _ => Vec::new(),
    };
    let run = |text: &str| {
        let mut r = Run::new().add_text(text);
        if let Some(font) = &block.style.font {
            r = r.fonts(
                RunFonts::new()
                    .ascii(font)
                    .hi_ansi(font)
                    .cs(font)
                    .east_asia(font),
            );
        }
        if let Some(size) = block.style.size {
            r = r.size(((size * k * 2.0).round() as usize).max(2));
        }
        r
    };
    let trs: Vec<TableRow> = rows
        .iter()
        .enumerate()
        .map(|(ri, r)| {
            let cells = r
                .iter()
                .enumerate()
                .map(|(ci, c)| {
                    let mut cell = TableCell::new()
                        .vertical_align(VAlignType::Center)
                        .add_paragraph(Paragraph::new().add_run(run(c)));
                    if let Some(&w) = widths.get(ci) {
                        cell = cell.width(w, WidthType::Dxa);
                    }
                    cell
                })
                .collect();
            let mut row = TableRow::new(cells);
            if let Some(&h) = heights.get(ri) {
                row = row.row_height(tw(h) as f32).height_rule(HeightRule::Exact);
            }
            row
        })
        .collect();
    let mut t = Table::new(trs)
        .set_grid(widths)
        .layout(TableLayoutType::Fixed);
    if let Some(&x) = cols.first() {
        let indent = x * k - ctx.left;
        if indent.abs() > 1.0 {
            t = t.indent(tw(indent));
        }
    }
    t
}

/// Колонки — таблица без рамок в одну строку: ячейка на колонку шириной
/// от её левого края до левого края следующей.
fn columns_table(columns: &[Vec<Block>], ctx: &Ctx) -> Table {
    let k = ctx.k;
    let lefts: Vec<f32> = columns
        .iter()
        .map(|c| {
            c.iter()
                .filter_map(|b| b.bbox)
                .map(|r| r.x)
                .fold(f32::INFINITY, f32::min)
        })
        .collect();
    let right = columns
        .iter()
        .flatten()
        .filter_map(|b| b.bbox)
        .map(|r| r.x + r.w)
        .fold(0.0, f32::max);
    let mut widths = Vec::new();
    for (i, &l) in lefts.iter().enumerate() {
        let next = lefts.get(i + 1).copied().unwrap_or(right);
        widths.push(tw((next - l) * k).max(1) as usize);
    }
    let cells: Vec<TableCell> = columns
        .iter()
        .zip(&widths)
        .zip(&lefts)
        .map(|((blocks, &w), &l)| {
            let inner = Ctx { k, left: l * k };
            let mut cell = TableCell::new().width(w, WidthType::Dxa);
            let kids = children(blocks, &inner);
            if kids.is_empty() {
                cell = cell.add_paragraph(Paragraph::new());
            }
            for kid in kids {
                cell = match kid {
                    Child::P(p) => cell.add_paragraph(*p),
                    Child::T(t) => cell.add_table(*t),
                };
            }
            cell
        })
        .collect();
    let mut t = Table::without_borders(vec![TableRow::new(cells)])
        .set_grid(widths)
        .layout(TableLayoutType::Fixed)
        .margins(TableCellMargins::new().margin(0, 0, 0, 0));
    if let Some(&x) = lefts.first() {
        let indent = x * k - ctx.left;
        if indent.abs() > 1.0 {
            t = t.indent(tw(indent));
        }
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyph_core::{ParaFormat, Source, TextStyle, Word};

    /// Абзац Times 12 пт на листе A4 в пунктах: слова с рамками по строкам.
    fn para(lines: &[&str], x: f32, y: f32) -> Block {
        let font = glyph_fonts::font(glyph_fonts::Face::new(
            glyph_fonts::Family::Serif,
            false,
            false,
        ))
        .unwrap();
        let wd = |s: &str| -> f32 { s.chars().map(|c| font.metrics(c, 12.0).advance_width).sum() };
        let space = wd(" ");
        let mut words = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            let mut cx = x;
            for w in line.split(' ') {
                words.push(Word {
                    text: w.into(),
                    confidence: 1.0,
                    bbox: Some(Rect {
                        x: cx,
                        y: y + i as f32 * 14.0,
                        w: wd(w),
                        h: 10.0,
                    }),
                });
                cx += wd(w) + space;
            }
        }
        Block {
            kind: BlockKind::Paragraph,
            words,
            bbox: Some(Rect {
                x,
                y,
                w: 400.0,
                h: 14.0 * lines.len() as f32,
            }),
            source: Source::Ocr,
            style: TextStyle {
                font: Some("Times New Roman".into()),
                size: Some(12.0),
                ..Default::default()
            },
            format: ParaFormat {
                line_pitch: Some(14.0),
                first_baseline: Some(y + 10.0),
                ..Default::default()
            },
        }
    }

    #[test]
    fn geometry_breaks_and_size_fit() {
        // Колонка 72..523 пт (поля по 1 дюйму): строки переносятся там,
        // где следующее слово не влезло бы.
        let text = "Lorem ipsum dolor sit amet consectetur adipiscing elit sed do eiusmod tempor incididunt ut labore et dolore magna aliqua Ut enim ad minim veniam quis nostrud exercitation ullamco laboris";
        let face = glyph_fonts::Face::new(glyph_fonts::Family::Serif, false, false);
        let all: Vec<&str> = text.split(' ').collect();
        let breaks = word_breaks(&all, face, 12.0, 451.28, 0.0);
        assert!(breaks.len() >= 2);
        let mut lines = Vec::new();
        let mut i = 0;
        for n in &breaks {
            lines.push(all[i..i + n].join(" "));
            i += n;
        }
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        let mut page = Page {
            width: 595.28,
            height: 841.89,
            blocks: vec![para(&refs, 72.0, 100.0)],
            pt_per_unit: Some(1.0),
            ..Default::default()
        };
        let g = geometry(&page).unwrap();
        assert_eq!((g.width, g.height), (595.28, 841.89));
        assert!((g.left - 72.0).abs() < 0.01);
        assert!(
            (g.right - 72.0).abs() < 0.01,
            "поле справа по переносам: {g:?}"
        );
        assert_eq!(breaks_match(&page.blocks[0], &g, 1.0, 12.0), Some(true));
        // Кегль ошибочно 12.5 — подгонка возвращает 12.
        page.blocks[0].style.size = Some(12.5);
        fit_page(&mut page);
        assert_eq!(page.blocks[0].style.size, Some(12.0));
        // В DOCX — лист A4, поля и шрифт.
        let mut buf = std::io::Cursor::new(Vec::new());
        to_docx(&Document {
            source: None,
            pages: vec![page],
        })
        .build()
        .pack(&mut buf)
        .unwrap();
        let json = docx_rs::read_docx(&buf.into_inner()).unwrap().json();
        assert!(json.contains("Times New Roman"));
        assert!(json.contains("11906") && json.contains("16838"), "лист A4");
        assert!(json.contains("1440"), "поле 1 дюйм = 1440 твипов");
    }

    #[test]
    fn columns_tables_and_pictures_go_to_docx() {
        let mut col = para(&["левая колонка"], 72.0, 100.0);
        col.bbox = Some(Rect {
            x: 72.0,
            y: 100.0,
            w: 200.0,
            h: 14.0,
        });
        let mut col2 = para(&["правая колонка"], 300.0, 100.0);
        col2.bbox = Some(Rect {
            x: 300.0,
            y: 100.0,
            w: 200.0,
            h: 14.0,
        });
        let blank = |kind| Block {
            kind,
            words: Vec::new(),
            bbox: Some(Rect {
                x: 72.0,
                y: 200.0,
                w: 100.0,
                h: 50.0,
            }),
            source: Source::Ocr,
            style: TextStyle::default(),
            format: ParaFormat::default(),
        };
        let pic = glyph_core::Image {
            width: 2,
            height: 2,
            rgb: vec![0, 128, 255, 10, 20, 30, 40, 50, 60, 70, 80, 90],
        };
        let blocks = vec![
            para(&["Заголовок"], 72.0, 60.0),
            blank(BlockKind::Columns {
                columns: vec![vec![col], vec![col2]],
            }),
            blank(BlockKind::Table {
                rows: vec![vec!["a".into(), "b".into()]],
                cols: vec![72.0, 172.0, 272.0],
                rows_y: vec![200.0, 220.0],
            }),
            blank(BlockKind::Image {
                image: Some(std::sync::Arc::new(pic)),
            }),
        ];
        let page = Page {
            width: 595.28,
            height: 841.89,
            blocks,
            pt_per_unit: Some(1.0),
            ..Default::default()
        };
        let mut buf = std::io::Cursor::new(Vec::new());
        to_docx(&Document {
            source: None,
            pages: vec![page],
        })
        .build()
        .pack(&mut buf)
        .unwrap();
        let docx = docx_rs::read_docx(&buf.into_inner()).unwrap();
        let json = docx.json();
        assert!(json.contains("левая колонка") && json.contains("правая колонка"));
        assert!(
            json.contains("2000"),
            "столбец таблицы 100 пт = 2000 твипов"
        );
        assert_eq!(docx.images.len(), 1, "картинка вложена");
    }

    #[test]
    fn exact_copy_puts_lines_in_frames() {
        let face = glyph_fonts::Face::new(glyph_fonts::Family::Serif, false, false);
        // Интервал растягивает строку ровно до нужной ширины.
        let font = glyph_fonts::font(face).unwrap();
        let text = "Строка для подгонки";
        let natural: f32 = text
            .chars()
            .map(|c| font.metrics(c, 12.0).advance_width)
            .sum();
        let cs = fit_spacing(text, face, 12.0, natural + 9.0);
        assert!((cs * (text.chars().count() - 1) as f32 - 9.0).abs() < 1e-3);

        let mut b = para(&["первая строка абзаца", "вторая"], 72.0, 100.0);
        b.format.baselines = vec![110.0, 124.0];
        let page = Page {
            width: 595.28,
            height: 841.89,
            blocks: vec![b],
            pt_per_unit: Some(1.0),
            ..Default::default()
        };
        let mut buf = std::io::Cursor::new(Vec::new());
        to_docx_exact(&Document {
            source: None,
            pages: vec![page],
        })
        .build()
        .pack(&mut buf)
        .unwrap();
        let docx = docx_rs::read_docx(&buf.into_inner()).unwrap();
        let frames: Vec<_> = docx
            .document
            .children
            .iter()
            .filter_map(|c| match c {
                docx_rs::DocumentChild::Paragraph(p) => p.property.frame_property.clone(),
                _ => None,
            })
            .collect();
        assert_eq!(frames.len(), 2, "строка — рамка");
        assert_eq!(frames[0].x, Some(1440), "x = 72 пт");
        // Верх рамки — базовая линия минус 0.8 шага строк (14 пт).
        assert_eq!(frames[0].y, Some(tw(110.0 - 0.8 * 14.0)));
        assert_eq!(frames[1].y, Some(tw(124.0 - 0.8 * 14.0)));
    }
}
