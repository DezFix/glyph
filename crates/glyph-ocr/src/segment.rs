//! Разрезание страницы на строки, слова и буквы.
//!
//! 1. Связные области делятся на «тела» (буквы высотой с типичную),
//!    «знаки» (точки, запятые, дефисы, кавычки, точки над «і») и графику
//!    (линии, рамки, крупные картинки).
//! 2. Строки: каждое тело связывается с ближайшим соседом справа, если
//!    он рядом по горизонтали и перекрывается по вертикали. Цепочки —
//!    куски строк; колонки и большие отступы цепочку обрывают.
//! 3. Знаки прикрепляются к строке, в чью полосу они попадают.
//! 4. Буквы: области одной строки, стоящие друг над другом (і, ї, й, ё,
//!    «;», «%»), склеиваются в одну букву.
//! 5. Слова: промежуток между буквами больше порога — граница слова.

use crate::components::{label, text_height, Comp, Labels};
use crate::raster::Bitmap;

/// Пороги (в долях типичной высоты буквы `th` или x-высоты строки).
#[derive(Debug, Clone, Copy)]
pub struct Params {
    /// Тело — область не ниже этой доли `th`.
    pub body_min_h: f32,
    /// Наибольший промежуток между соседями в строке (доля `th`).
    pub chain_gap: f32,
    /// Граница слова: промежуток больше этой доли x-высоты строки.
    pub word_gap: f32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            body_min_h: 0.6,
            chain_gap: 2.5,
            word_gap: 0.3,
        }
    }
}

/// Прямоугольник в пикселях, границы включительно.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bbox {
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
}

impl Bbox {
    fn of(c: &Comp) -> Self {
        Self {
            x0: c.x0,
            y0: c.y0,
            x1: c.x1,
            y1: c.y1,
        }
    }
    pub fn union(self, o: Bbox) -> Self {
        Self {
            x0: self.x0.min(o.x0),
            y0: self.y0.min(o.y0),
            x1: self.x1.max(o.x1),
            y1: self.y1.max(o.y1),
        }
    }
    pub fn width(&self) -> u32 {
        self.x1 - self.x0 + 1
    }
    pub fn height(&self) -> u32 {
        self.y1 - self.y0 + 1
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x0 as f32
            && x <= self.x1 as f32 + 1.0
            && y >= self.y0 as f32
            && y <= self.y1 as f32 + 1.0
    }
}

/// Буква-кандидат: одна или несколько областей.
#[derive(Debug, Clone)]
pub struct Glyph {
    pub bbox: Bbox,
    /// Номера областей в [`Segmentation::labels`] (индексы `comps`).
    pub comps: Vec<usize>,
    /// Где можно разрезать, если это слипшиеся буквы: x столбцов с
    /// наименьшим количеством чернил, от самого вероятного. Решает,
    /// резать ли, распознавание: «ш» и «м» тоже широкие.
    pub cuts: Vec<u32>,
}

#[derive(Debug, Clone)]
pub struct Word {
    pub bbox: Bbox,
    pub glyphs: Vec<Glyph>,
}

#[derive(Debug, Clone)]
pub struct TextLine {
    pub bbox: Bbox,
    /// Базовая линия (низ букв без выносных элементов), y в пикселях.
    pub baseline: f32,
    /// Высота строчных букв (x-высота), пиксели.
    pub x_height: f32,
    pub words: Vec<Word>,
}

#[derive(Debug)]
pub struct Segmentation {
    pub labels: Labels,
    /// Типичная высота буквы на странице.
    pub text_height: f32,
    /// Строки в порядке чтения (сверху вниз, слева направо).
    pub lines: Vec<TextLine>,
    /// Области-графика: линии, рамки, картинки.
    pub graphics: Vec<usize>,
    /// Знаки, не попавшие ни в одну строку.
    pub stray: Vec<usize>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Body,
    Mark,
    Graphic,
}

fn find(p: &mut [usize], mut a: usize) -> usize {
    while p[a] != a {
        p[a] = p[p[a]];
        a = p[a];
    }
    a
}

fn v_overlap(a: &Comp, b: &Comp) -> i64 {
    a.y1.min(b.y1) as i64 - a.y0.max(b.y0) as i64 + 1
}

fn median(v: &mut [f32]) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let mid = v.len() / 2;
    *v.select_nth_unstable_by(mid, f32::total_cmp).1
}

/// Во сколько раз заглавная выше строчной (Times/Arial — 1.3–1.45).
const CAP_TO_X: f32 = 1.38;

/// x-высота по высотам букв строки: мода, при малой выборке — медиана.
fn x_height_of(hs: &[u32]) -> Option<f32> {
    if hs.is_empty() {
        return None;
    }
    if hs.len() < 8 {
        let mut v: Vec<f32> = hs.iter().map(|&h| h as f32).collect();
        return Some(median(&mut v));
    }
    let max = *hs.iter().max().expect("не пусто") as usize;
    let mut count = vec![0u32; max + 1];
    for &h in hs {
        count[h as usize] += 1;
    }
    // При равенстве — меньшая высота.
    let (h, _) = count
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(&a.0)))
        .expect("не пусто");
    Some(h as f32)
}

pub fn segment(ink: &Bitmap, p: Params) -> Segmentation {
    let labels = label(ink);
    let comps = &labels.comps;
    let th = text_height(comps).max(1.0);

    // 1. Виды областей.
    let kinds: Vec<Kind> = comps
        .iter()
        .map(|c| {
            let (w, h) = (c.width() as f32, c.height() as f32);
            // Крупная и разреженная (рамка, сетка таблицы) — тоже графика:
            // у букв чернила занимают треть рамки и больше.
            let sparse = w > 3.0 * th && h > 1.5 * th && (c.area as f32) < 0.15 * w * h;
            if h > 4.0 * th || w > 15.0 * th || sparse {
                Kind::Graphic
            } else if h >= p.body_min_h * th {
                Kind::Body
            } else {
                Kind::Mark
            }
        })
        .collect();

    // 2. Цепочки тел: связь с ближайшим соседом справа.
    let mut body: Vec<usize> = (0..comps.len())
        .filter(|&i| kinds[i] == Kind::Body)
        .collect();
    body.sort_by_key(|&i| comps[i].x0);
    let mut parent: Vec<usize> = (0..comps.len()).collect();
    let max_gap = p.chain_gap * th;
    for (k, &a) in body.iter().enumerate() {
        let ca = &comps[a];
        let mut best: Option<(f32, usize)> = None;
        for &b in &body[k + 1..] {
            let cb = &comps[b];
            if cb.x0 as f32 > ca.x1 as f32 + max_gap {
                break;
            }
            let gap = cb.x0 as f32 - ca.x1 as f32;
            if gap < -0.5 * th {
                continue; // это не сосед справа, а наложение
            }
            let ov = v_overlap(ca, cb);
            if (ov as f32) < 0.5 * ca.height().min(cb.height()) as f32 {
                continue;
            }
            let dy = ((ca.y0 + ca.y1) as f32 - (cb.y0 + cb.y1) as f32).abs() / 2.0;
            let score = gap.max(0.0) + dy;
            if best.is_none_or(|(s, _)| score < s) {
                best = Some((score, b));
            }
        }
        if let Some((_, b)) = best {
            let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
            if ra != rb {
                parent[ra] = rb;
            }
        }
    }
    let mut groups: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
    for &i in &body {
        let r = find(&mut parent, i);
        groups.entry(r).or_default().push(i);
    }

    // Строки-заготовки: рамка, базовая линия, x-высота.
    struct Proto {
        bbox: Bbox,
        baseline: f32,
        x_height: f32,
        /// Высота, от которой считается промежуток между словами: у строк
        /// из заглавных — высота заглавной (буквы там и стоят шире).
        gap_height: f32,
        members: Vec<usize>,
    }
    let mut protos: Vec<Proto> = groups
        .into_values()
        .map(|members| {
            let bbox = members
                .iter()
                .map(|&i| Bbox::of(&comps[i]))
                .reduce(Bbox::union)
                .expect("в цепочке есть области");
            let mut bottoms: Vec<f32> = members.iter().map(|&i| comps[i].y1 as f32 + 1.0).collect();
            let baseline = median(&mut bottoms);
            // x-высота: самая частая высота букв, стоящих на базовой линии.
            // Строчные — самый многочисленный класс; медиана сдвигается
            // вверх заглавными, «l», «d» и выносами круглых «о», «с».
            let hs: Vec<u32> = members
                .iter()
                .map(|&i| &comps[i])
                .filter(|c| ((c.y1 as f32 + 1.0) - baseline).abs() <= 0.12 * th)
                .map(|c| c.height())
                .collect();
            let x_height = x_height_of(&hs).unwrap_or(th);
            Proto {
                bbox,
                baseline,
                x_height,
                gap_height: x_height,
                members,
            }
        })
        .collect();

    // Одинокое низкое «тело» без соседей — скорее знак (хвост запятой,
    // низ «;» на размытой странице): сначала пробуем прикрепить его к
    // строке как знак, своей строкой оставляем, только если не вышло.
    let (lone, kept): (Vec<Proto>, Vec<Proto>) = protos
        .into_iter()
        .partition(|l| l.members.len() == 1 && (comps[l.members[0]].height() as f32) < 0.8 * th);
    protos = kept;
    let mut kinds = kinds;
    for l in &lone {
        kinds[l.members[0]] = Kind::Mark;
    }

    // 3. Знаки — в строку, в чью полосу попадает их центр.
    let mut stray = Vec::new();
    let mut restored = Vec::new();
    for (i, c) in comps.iter().enumerate() {
        if kinds[i] != Kind::Mark {
            continue;
        }
        let (cx, cy) = ((c.x0 + c.x1) as f32 / 2.0, (c.y0 + c.y1) as f32 / 2.0);
        let mut best: Option<(f32, usize)> = None;
        for (li, l) in protos.iter().enumerate() {
            let top = l.baseline - 1.9 * l.x_height;
            let bottom = l.baseline + 0.7 * l.x_height;
            // По горизонтали — как цепочка: тире между словами отстоит от
            // соседних букв на пробел и сам длинный.
            let reach = p.chain_gap * th;
            let (left, right) = (l.bbox.x0 as f32 - reach, l.bbox.x1 as f32 + reach);
            if cx < left || cx > right || cy < top || cy > bottom {
                continue;
            }
            let mid = l.baseline - l.x_height / 2.0;
            let dx = (l.bbox.x0 as f32 - cx).max(cx - l.bbox.x1 as f32).max(0.0);
            let d = (cy - mid).abs() + dx;
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, li));
            }
        }
        match best {
            Some((_, li)) => {
                protos[li].members.push(i);
                protos[li].bbox = protos[li].bbox.union(Bbox::of(c));
            }
            None => match lone.iter().position(|l| l.members[0] == i) {
                Some(k) => restored.push(k),
                None => stray.push(i),
            },
        }
    }
    for (k, l) in lone.into_iter().enumerate() {
        if restored.contains(&k) {
            kinds[l.members[0]] = Kind::Body;
            protos.push(l);
        }
    }

    // Куски одной строки, разорванные длинным знаком (тире), — склеить,
    // если теперь между ними промежуток не больше, чем в цепочке.
    protos.sort_by_key(|l| l.bbox.x0);
    let mut merged: Vec<Proto> = Vec::new();
    for pr in protos {
        let target = merged.iter().position(|m| {
            let band = |l: &Proto| (l.baseline - l.x_height, l.baseline);
            let ((a0, a1), (b0, b1)) = (band(m), band(&pr));
            let ov = a1.min(b1) - a0.max(b0);
            let gap = pr.bbox.x0 as f32 - m.bbox.x1 as f32;
            ov >= 0.5 * m.x_height.min(pr.x_height) && gap <= p.chain_gap * th
        });
        match target {
            Some(k) => {
                let m = &mut merged[k];
                m.bbox = m.bbox.union(pr.bbox);
                m.members.extend(pr.members);
            }
            None => merged.push(pr),
        }
    }
    let mut protos = merged;

    // Строки из одних заглавных («ДОГОВОР ПОСТАВКИ»): самая частая высота
    // в них — высота заглавной, и по ней все буквы выглядели бы
    // строчными. Признак: x-высота заметно больше, чем у страницы, и
    // выше неё в строке почти ничего нет (в обычной строке над строчными
    // поднимаются заглавные, «б», «l», цифры).
    let on_base = |l: &Proto| -> Vec<u32> {
        l.members
            .iter()
            .filter(|&&i| kinds[i] == Kind::Body)
            .map(|&i| &comps[i])
            .filter(|c| ((c.y1 as f32 + 1.0) - l.baseline).abs() <= 0.12 * th)
            .map(|c| c.height())
            .collect()
    };
    let mut weighted: Vec<(f32, usize)> = protos
        .iter()
        .map(|l| (l.x_height, on_base(l).len()))
        .filter(|&(_, n)| n >= 8)
        .collect();
    weighted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total: usize = weighted.iter().map(|w| w.1).sum();
    let mut acc = 0;
    let page_xh = weighted.iter().find_map(|&(xh, n)| {
        acc += n;
        (acc * 2 >= total).then_some(xh)
    });
    if let Some(page_xh) = page_xh {
        for l in &mut protos {
            let hs = on_base(l);
            // Строка из пары знаков («3» в ячейке таблицы): своя оценка
            // x-высоты — высота этих знаков, цифра выглядела бы строчной.
            // Если кегль похож на страничный — x-высота страницы.
            if hs.len() < 5 {
                if (0.8 * page_xh..=1.6 * page_xh).contains(&l.x_height) {
                    l.x_height = page_xh;
                }
                continue;
            }
            if l.x_height < 1.25 * page_xh {
                continue;
            }
            let tall = hs.iter().filter(|&&h| h as f32 > 1.2 * l.x_height).count();
            if (tall as f32) < 0.05 * hs.len() as f32 {
                l.x_height /= CAP_TO_X;
            }
        }
    }

    // 4–5. Буквы и слова в каждой строке.
    let mut lines: Vec<TextLine> = protos
        .into_iter()
        .map(|pr| {
            let mut ms = pr.members;
            ms.sort_by_key(|&i| comps[i].x0);
            let mut glyphs: Vec<Glyph> = Vec::new();
            for i in ms {
                let c = &comps[i];
                let bb = Bbox::of(c);
                // Склеить с уже собранной буквой, если стоят друг над другом.
                let target = glyphs.iter().rposition(|g| {
                    let ov = g.bbox.x1.min(bb.x1) as i64 - g.bbox.x0.max(bb.x0) as i64 + 1;
                    let narrow = g.bbox.width().min(bb.width()) as i64;
                    ov > 0 && ov * 2 >= narrow
                });
                match target {
                    Some(gi) => {
                        let g = &mut glyphs[gi];
                        g.bbox = g.bbox.union(bb);
                        g.comps.push(i);
                    }
                    None => glyphs.push(Glyph {
                        bbox: bb,
                        comps: vec![i],
                        cuts: Vec::new(),
                    }),
                }
            }
            glyphs.sort_by_key(|g| g.bbox.x0);
            // Пара мелких знаков вплотную — один знак: «"», «„», «"», «»».
            // Мелкий — по размеру относительно x-высоты строки, а не по
            // виду области: на размытой странице половинки «» бывают
            // высотой с тело.
            let xh = pr.x_height;
            let mut paired: Vec<Glyph> = Vec::new();
            for g in glyphs {
                // Высокий знак, стоящий на базовой линии, — буква
                // («er» в строке из заглавных и цифр, где x-высота завышена).
                let small = |g: &Glyph| {
                    let (h, w) = (g.bbox.height() as f32, g.bbox.width() as f32);
                    let on_base = (g.bbox.y1 as f32 + 1.0 - pr.baseline).abs() <= 0.08 * xh;
                    h <= 0.85 * xh && w <= 0.6 * xh && !(on_base && h >= 0.6 * xh)
                };
                if let Some(prev) = paired.last_mut() {
                    let gap = g.bbox.x0 as f32 - prev.bbox.x1 as f32;
                    let ov =
                        g.bbox.y1.min(prev.bbox.y1) as f32 - g.bbox.y0.max(prev.bbox.y0) as f32;
                    let (h1, h2) = (prev.bbox.height() as f32, g.bbox.height() as f32);
                    if small(prev)
                        && small(&g)
                        && gap <= 0.35 * pr.x_height
                        && ov >= 0.5 * h1.min(h2)
                        && h1.max(h2) <= 1.6 * h1.min(h2)
                    {
                        prev.bbox = prev.bbox.union(g.bbox);
                        prev.comps.extend(g.comps);
                        continue;
                    }
                }
                paired.push(g);
            }
            let mut glyphs = paired;
            for g in &mut glyphs {
                g.cuts = cut_candidates(&labels, g, pr.x_height);
            }
            let gap_limit = p.word_gap * pr.gap_height;
            let mut words: Vec<Word> = Vec::new();
            let mut right_edge = 0u32;
            for g in glyphs {
                let gap = g.bbox.x0 as f32 - right_edge as f32 - 1.0;
                match words.last_mut() {
                    Some(w) if gap <= gap_limit => {
                        w.bbox = w.bbox.union(g.bbox);
                        w.glyphs.push(g);
                    }
                    _ => words.push(Word {
                        bbox: g.bbox,
                        glyphs: vec![g],
                    }),
                }
                right_edge = right_edge.max(words.last().expect("слово есть").bbox.x1);
            }
            TextLine {
                bbox: pr.bbox,
                baseline: pr.baseline,
                x_height: pr.x_height,
                words,
            }
        })
        .collect();

    // Порядок чтения: куски строк, перекрывающиеся по вертикали, — один ряд.
    lines.sort_by(|a, b| a.baseline.total_cmp(&b.baseline));
    let mut row = 0usize;
    let mut rows = vec![0usize; lines.len()];
    for i in 1..lines.len() {
        let (a, b) = (&lines[i - 1], &lines[i]);
        if b.baseline - a.baseline > 0.5 * a.x_height.max(b.x_height) {
            row += 1;
        }
        rows[i] = row;
    }
    let mut order: Vec<usize> = (0..lines.len()).collect();
    order.sort_by_key(|&i| (rows[i], lines[i].bbox.x0));
    let lines = order.into_iter().map(|i| lines[i].clone()).collect();

    let graphics = (0..comps.len())
        .filter(|&i| kinds[i] == Kind::Graphic)
        .collect();
    Segmentation {
        labels,
        text_height: th,
        lines,
        graphics,
        stray,
    }
}

/// Места возможного разреза широкого кандидата: провалы вертикальной
/// проекции его чернил (только его областей), не ближе четверти
/// x-высоты к краям. Узкие кандидаты не режутся.
fn cut_candidates(labels: &Labels, g: &Glyph, x_height: f32) -> Vec<u32> {
    let b = g.bbox;
    if (b.width() as f32) < 0.7 * x_height {
        return Vec::new();
    }
    let ids: Vec<u32> = g.comps.iter().map(|&c| c as u32 + 1).collect();
    let proj: Vec<u32> = (b.x0..=b.x1)
        .map(|x| {
            (b.y0..=b.y1)
                .filter(|&y| ids.contains(&labels.labels[(y * labels.width + x) as usize]))
                .count() as u32
        })
        .collect();
    let margin = (0.25 * x_height).ceil() as usize;
    if proj.len() <= 2 * margin {
        return Vec::new();
    }
    let limit = (0.2 * b.height() as f32).max(2.0) as u32;
    // Отрезки столбцов ниже порога; в каждом — самый пустой столбец.
    let mut cuts: Vec<(u32, u32)> = Vec::new();
    let mut run: Option<(usize, usize)> = None;
    for i in margin..proj.len() - margin {
        if proj[i] <= limit {
            run = Some(match run {
                Some((s, _)) => (s, i),
                None => (i, i),
            });
        } else if let Some((s, e)) = run.take() {
            let k = (s..=e).min_by_key(|&k| proj[k]).expect("отрезок не пуст");
            cuts.push((proj[k], b.x0 + k as u32));
        }
    }
    if let Some((s, e)) = run {
        let k = (s..=e).min_by_key(|&k| proj[k]).expect("отрезок не пуст");
        cuts.push((proj[k], b.x0 + k as u32));
    }
    cuts.sort();
    cuts.into_iter().take(4).map(|(_, x)| x).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Нарисовать прямоугольник чернил.
    fn rect(b: &mut Bitmap, x0: u32, y0: u32, w: u32, h: u32) {
        for y in y0..y0 + h {
            for x in x0..x0 + w {
                b.px[(y * b.width + x) as usize] = 1;
            }
        }
    }

    #[test]
    fn two_lines_words_and_dotted_i() {
        // Строка 1: «буквы» 12×20, слова по 3 буквы, промежуток 3 px
        // внутри слова и 14 px между словами. Последняя буква — «і» с точкой.
        // Строка 2 ниже, с запятой.
        let mut b = Bitmap::empty(300, 120);
        let mut x = 10;
        for w in 0..3 {
            for k in 0..3 {
                rect(&mut b, x, 20, 12, 20);
                if w == 2 && k == 2 {
                    rect(&mut b, x + 4, 12, 4, 4); // точка над «і»
                }
                x += 15;
            }
            x += 11;
        }
        rect(&mut b, 10, 70, 12, 20);
        rect(&mut b, 25, 70, 12, 20);
        rect(&mut b, 39, 88, 3, 6); // запятая
        let s = segment(&b, Params::default());
        assert_eq!(s.lines.len(), 2);
        let l1 = &s.lines[0];
        assert_eq!(l1.words.len(), 3);
        assert!(l1.words.iter().all(|w| w.glyphs.len() == 3));
        assert_eq!(
            l1.words[2].glyphs[2].comps.len(),
            2,
            "точка склеена с основой"
        );
        assert!((l1.baseline - 40.0).abs() < 0.6);
        let l2 = &s.lines[1];
        let glyphs: usize = l2.words.iter().map(|w| w.glyphs.len()).sum();
        assert_eq!(glyphs, 3, "запятая — отдельная буква в строке");
        assert!(s.stray.is_empty());
    }

    #[test]
    fn touching_pair_gets_a_cut_and_dash_joins_line() {
        let mut b = Bitmap::empty(300, 60);
        // Две «буквы» 14×20, касаются перемычкой высотой 2 px внизу.
        rect(&mut b, 10, 20, 14, 20);
        rect(&mut b, 26, 20, 14, 20);
        rect(&mut b, 24, 38, 2, 2);
        // Дальше: пробел, тире 40×3 посередине строки, пробел, слово.
        rect(&mut b, 52, 29, 40, 3);
        rect(&mut b, 104, 20, 14, 20);
        rect(&mut b, 120, 20, 14, 20);
        let s = segment(&b, Params::default());
        assert_eq!(s.lines.len(), 1, "тире не рвёт строку");
        let l = &s.lines[0];
        let first = &l.words[0].glyphs[0];
        assert_eq!(first.bbox.width(), 30, "пара слиплась в одного кандидата");
        assert!(
            first.cuts.iter().any(|&x| (24..=25).contains(&x)),
            "{:?}",
            first.cuts
        );
        assert_eq!(l.words.len(), 3);
        assert_eq!(l.words[1].glyphs.len(), 1, "тире — отдельное слово");
    }

    #[test]
    fn columns_do_not_merge_and_rules_are_graphics() {
        let mut b = Bitmap::empty(600, 100);
        for k in 0..4 {
            rect(&mut b, 10 + k * 15, 20, 12, 20);
            rect(&mut b, 400 + k * 15, 20, 12, 20);
        }
        rect(&mut b, 10, 60, 580, 2); // линия во всю ширину
        let s = segment(&b, Params::default());
        assert_eq!(s.lines.len(), 2);
        assert!(s.lines[0].bbox.x1 < 100 && s.lines[1].bbox.x0 >= 400);
        assert_eq!(s.graphics.len(), 1);
    }
}
