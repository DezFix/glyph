//! Узнавание буквы по эталонам, нарисованным из вшитых шрифтов.
//!
//! Каждая буква набора рисуется всеми начертаниями в двух размерах и
//! с разной толщиной (порог покрытия), как её дал бы сканер. Признаки
//! кандидата и эталона одинаковые:
//! - растр 16×16 по рамке чернил (без сохранения пропорций);
//! - пропорции рамки;
//! - верх и низ относительно базовой линии в долях x-высоты — отличают
//!   «о» от «О», запятую от апострофа, дефис от подчёркивания.
//!
//! Ответ — несколько лучших разных символов с расстояниями: окончательный
//! выбор делает разбор слова (письменность, позже словарь).

use std::sync::OnceLock;

use glyph_fonts::{charset, font, FACES};

use crate::components::Labels;
use crate::segment::Bbox;

/// Сторона растра признаков.
pub const N: usize = 16;
/// Сторона грубого растра.
const C: usize = 4;

/// Признаки буквы.
#[derive(Debug, Clone)]
pub struct Features {
    /// Доля чернил в каждой клетке, 0..1.
    pub raster: [f32; N * N],
    /// Средние растра по блокам 4×4 (для быстрого отсева).
    pub coarse: [f32; C * C],
    /// ln(ширина / высота).
    pub aspect: f32,
    /// Верх над базовой линией, доли x-высоты.
    pub top: f32,
    /// Низ над базовой линией (отрицательный у «р», «у», запятой).
    pub bottom: f32,
}

/// Вес отличий пропорций и положения против растра.
const W_ASPECT: f32 = 0.08;
const W_POS: f32 = 0.6;
/// Насколько (доли x-высоты) кандидат должен уйти ниже знака, стоящего
/// на строке, чтобы им не быть.
const SITS_BELOW: f32 = 0.06;

impl Features {
    /// Признаки из маски `ink(x, y)` размером `w`×`h`, где (0, 0) —
    /// левый верхний угол рамки, `top_px`/`bottom_px` — верх и низ рамки
    /// над базовой линией в пикселях.
    fn from_mask(
        w: u32,
        h: u32,
        ink: impl Fn(u32, u32) -> bool,
        top_px: f32,
        bottom_px: f32,
        x_height: f32,
    ) -> Self {
        // Каждая клетка — среднее по 4×4 точкам внутри неё: работает и при
        // уменьшении, и при увеличении (узкие «і», «|», «.»).
        const S: usize = 4;
        let mut raster = [0f32; N * N];
        for cy in 0..N {
            for cx in 0..N {
                let mut sum = 0u32;
                for sy in 0..S {
                    let fy = (cy as f32 + (sy as f32 + 0.5) / S as f32) / N as f32;
                    let y = ((fy * h as f32) as u32).min(h - 1);
                    for sx in 0..S {
                        let fx = (cx as f32 + (sx as f32 + 0.5) / S as f32) / N as f32;
                        let x = ((fx * w as f32) as u32).min(w - 1);
                        sum += ink(x, y) as u32;
                    }
                }
                raster[cy * N + cx] = sum as f32 / (S * S) as f32;
            }
        }
        let mut coarse = [0f32; C * C];
        let k = N / C;
        for (i, v) in raster.iter().enumerate() {
            coarse[(i / N / k) * C + (i % N) / k] += v / (k * k) as f32;
        }
        Self {
            raster,
            coarse,
            aspect: (w as f32 / h as f32).ln(),
            top: top_px / x_height,
            bottom: bottom_px / x_height,
        }
    }

    /// Признаки кандидата со страницы: только чернила его областей.
    pub fn of_glyph(
        labels: &Labels,
        comps: &[usize],
        b: Bbox,
        baseline: f32,
        x_height: f32,
    ) -> Self {
        Self::of_region(labels, &[(comps, b)], baseline, x_height).expect("у буквы есть чернила")
    }

    /// Признаки куска страницы из нескольких частей: в каждой части
    /// чернила только перечисленных областей и только внутри её рамки
    /// (так задаются половинки разрезанной буквы и склейки соседних).
    /// `None`, если чернил нет.
    pub fn of_region(
        labels: &Labels,
        parts: &[(&[usize], Bbox)],
        baseline: f32,
        x_height: f32,
    ) -> Option<Self> {
        let parts: Vec<(Vec<u32>, Bbox)> = parts
            .iter()
            .map(|(cs, b)| (cs.iter().map(|&c| c as u32 + 1).collect(), *b))
            .collect();
        let at = |x: u32, y: u32| labels.labels[(y * labels.width + x) as usize];
        // Точная рамка чернил.
        let mut tight: Option<Bbox> = None;
        for (ids, b) in &parts {
            for y in b.y0..=b.y1 {
                for x in b.x0..=b.x1 {
                    if ids.contains(&at(x, y)) {
                        let p = Bbox {
                            x0: x,
                            y0: y,
                            x1: x,
                            y1: y,
                        };
                        tight = Some(tight.map_or(p, |t| t.union(p)));
                    }
                }
            }
        }
        let t = tight?;
        let ink = |x: u32, y: u32| {
            let (x, y) = (t.x0 + x, t.y0 + y);
            parts.iter().any(|(ids, b)| {
                x >= b.x0 && x <= b.x1 && y >= b.y0 && y <= b.y1 && ids.contains(&at(x, y))
            })
        };
        Some(Self::from_mask(
            t.width(),
            t.height(),
            ink,
            baseline - t.y0 as f32,
            baseline - (t.y1 as f32 + 1.0),
            x_height.max(1.0),
        ))
    }

    /// Часть геометрии в расстоянии: считается быстро, по ней отсекаются
    /// заведомо далёкие эталоны.
    fn geo(&self, o: &Features) -> f32 {
        let da = self.aspect - o.aspect;
        let (dt, db) = (self.top - o.top, self.bottom - o.bottom);
        W_ASPECT * da * da + W_POS * (dt * dt + db * db)
    }

    fn coarse_dist(&self, o: &Features) -> f32 {
        let mut s = 0f32;
        for (a, b) in self.coarse.iter().zip(&o.coarse) {
            let d = a - b;
            s += d * d;
        }
        s / (C * C) as f32
    }

    fn raster_dist(&self, o: &Features) -> f32 {
        let mut s = 0f32;
        for (a, b) in self.raster.iter().zip(&o.raster) {
            let d = a - b;
            s += d * d;
        }
        s / (N * N) as f32
    }
}

struct Template {
    /// Номер символа в [`Templates::chars`].
    ch: u16,
    /// Номер начертания в [`FACES`].
    face: u8,
    /// Знак, стоящий на строке («.», «:», «!»): не спускается под неё.
    /// (Запятая, «;» и скобки спускаются и сюда не входят.)
    sits: bool,
    feat: Features,
}

/// Эталоны всех символов набора.
pub struct Templates {
    pub chars: Vec<char>,
    items: Vec<Template>,
}

/// Кандидат ответа: символ и расстояние (меньше — лучше).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Choice {
    pub ch: char,
    pub dist: f32,
    /// Начертание ближайшего эталона (индекс в [`FACES`]).
    pub face: u8,
}

/// x-высоты эталонов в пикселях и пороги покрытия (толщина штриха).
const SIZES: [f32; 2] = [14.0, 26.0];
const THRESHOLDS: [u8; 2] = [128, 70];

impl Templates {
    /// Эталоны из вшитых шрифтов (рисуются один раз за запуск).
    pub fn get() -> &'static Templates {
        static T: OnceLock<Templates> = OnceLock::new();
        T.get_or_init(Templates::build)
    }

    fn build() -> Self {
        let chars = charset();
        let mut items = Vec::new();
        for (fi, &(face, _)) in FACES.iter().enumerate() {
            let f = font(face).expect("шрифт вшит");
            // x-высота шрифта на 100 px.
            let xh100 = f.metrics('x', 100.0).height as f32;
            for target in SIZES {
                let px = target / xh100 * 100.0;
                for t in THRESHOLDS {
                    // Базовая линия и x-высота — так же, как их оценивает
                    // разрезание страницы (с выносами круглых букв).
                    let (base, xh) = line_metrics(f, px, t);
                    for (ci, &c) in chars.iter().enumerate() {
                        let (m, cov) = f.rasterize(c, px);
                        let Some((x0, y0, x1, y1)) = ink_box(&cov, m.width, t) else {
                            continue;
                        };
                        let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
                        // Верх растра fontdue — ymin + height над базовой линией.
                        let top_raster = (m.ymin + m.height as i32) as f32 - base;
                        let feat = Features::from_mask(
                            w as u32,
                            h as u32,
                            |x, y| cov[(y0 + y as usize) * m.width + x0 + x as usize] >= t,
                            top_raster - y0 as f32,
                            top_raster - (y1 + 1) as f32,
                            xh,
                        );
                        items.push(Template {
                            ch: ci as u16,
                            face: fi as u8,
                            sits: !c.is_alphanumeric() && feat.bottom > -0.1,
                            feat,
                        });
                    }
                }
            }
        }
        Self { chars, items }
    }

    /// Несколько лучших разных символов, от ближайшего. `page` —
    /// эталоны, собранные с самой страницы (второй проход).
    pub fn classify(&self, f: &Features, top_n: usize, page: Option<&PageSet>) -> Vec<Choice> {
        // Нижняя граница расстояния по грубому растру (для блока 4×4
        // квадрат разности средних не больше среднего квадрата разности):
        // эталоны перебираются от самых многообещающих, перебор
        // останавливается, когда граница превысила N-й лучший ответ.
        let mut order: Vec<(f32, u32)> = self
            .items
            .iter()
            .enumerate()
            // Размытая запятая похожа на точку растром, но спускается под
            // строку; знак, стоящий на строке, так не может.
            .filter(|(_, t)| !(t.sits && f.bottom < t.feat.bottom - SITS_BELOW))
            .map(|(i, t)| (f.geo(&t.feat) + f.coarse_dist(&t.feat), i as u32))
            .collect();
        order.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let mut best = vec![(f32::INFINITY, 0u8); self.chars.len()];
        let mut seen: Vec<usize> = Vec::new();
        let mut limit = f32::INFINITY;
        for (lb, i) in order {
            if lb >= limit {
                break;
            }
            let t = &self.items[i as usize];
            let ch = t.ch as usize;
            if lb >= best[ch].0 {
                continue;
            }
            let d = f.geo(&t.feat) + f.raster_dist(&t.feat);
            if d < best[ch].0 {
                if best[ch].0.is_infinite() {
                    seen.push(ch);
                }
                best[ch] = (d, t.face);
                if seen.len() >= top_n {
                    let mut v: Vec<f32> = seen.iter().map(|&c| best[c].0).collect();
                    limit = *v.select_nth_unstable_by(top_n - 1, f32::total_cmp).1;
                }
            }
        }
        // Эталоны страницы: тот же шрифт, та же печать и то же размытие —
        // им доверия больше, чем рисованным из шрифта.
        for (ch, pf) in page.map_or(&[][..], |p| &p.items[..]) {
            let ch = *ch as usize;
            let d = (f.geo(pf) + f.raster_dist(pf)) * PAGE_WEIGHT;
            if d < best[ch].0 {
                if best[ch].0.is_infinite() {
                    seen.push(ch);
                }
                best[ch].0 = d;
            }
        }
        let mut out: Vec<Choice> = seen
            .into_iter()
            .map(|c| Choice {
                ch: self.chars[c],
                dist: best[c].0,
                face: best[c].1,
            })
            .collect();
        out.sort_by(|a, b| a.dist.total_cmp(&b.dist));
        out.truncate(top_n);
        out
    }
}

/// Эталоны, собранные с самой страницы: буквы слов, подтверждённых
/// словарём и узнанных уверенно.
#[derive(Default)]
pub struct PageSet {
    items: Vec<(u16, Features)>,
}

/// Образцов одного символа не больше этого.
const PAGE_PER_CHAR: usize = 20;
/// Расстояние до эталона страницы умножается на это.
const PAGE_WEIGHT: f32 = 0.8;

impl PageSet {
    /// Добавить образец символа `c`; `false`, если символа нет в наборе
    /// или образцов уже достаточно.
    pub fn add(&mut self, t: &Templates, c: char, f: Features) -> bool {
        let Some(ci) = t.chars.iter().position(|&x| x == c) else {
            return false;
        };
        let ci = ci as u16;
        if self.items.iter().filter(|(x, _)| *x == ci).count() >= PAGE_PER_CHAR {
            return false;
        }
        self.items.push((ci, f));
        true
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

/// Высота чернил символа в долях em (порог 128), `None` — пустой символ.
pub fn char_height_em(face: glyph_fonts::Face, c: char) -> Option<f32> {
    type Table = Vec<(glyph_fonts::Face, Vec<(char, f32)>)>;
    static T: OnceLock<Table> = OnceLock::new();
    let t = T.get_or_init(|| {
        FACES
            .iter()
            .map(|&(f, _)| {
                let font = font(f).expect("шрифт вшит");
                let hs = charset()
                    .into_iter()
                    .filter_map(|c| {
                        let (m, cov) = font.rasterize(c, 100.0);
                        let (_, y0, _, y1) = ink_box(&cov, m.width, 128)?;
                        Some((c, (y1 - y0 + 1) as f32 / 100.0))
                    })
                    .collect();
                (f, hs)
            })
            .collect()
    });
    let hs = &t.iter().find(|(f, _)| *f == face)?.1;
    hs.iter().find(|(ch, _)| *ch == c).map(|(_, h)| *h)
}

/// Кегль (размер шрифта, em) в пикселях по x-высоте строки, оценённой
/// разрезанием: x-высота начертания меряется тем же способом.
pub fn font_size_px(face: glyph_fonts::Face, x_height: f32) -> f32 {
    static RATIO: OnceLock<Vec<(glyph_fonts::Face, f32)>> = OnceLock::new();
    let ratios = RATIO.get_or_init(|| {
        FACES
            .iter()
            .map(|&(f, _)| {
                let font = font(f).expect("шрифт вшит");
                (f, line_metrics(font, 100.0, 128).1 / 100.0)
            })
            .collect()
    });
    let r = ratios
        .iter()
        .find(|(f, _)| *f == face)
        .map_or(0.46, |(_, r)| *r);
    x_height / r
}

/// Строчные без выносных элементов: по ним оценивается строка.
const X_LETTERS: &str = "оеаинтсрвкмпoeanrsucmxvwz";

/// Базовая линия (над настоящей, пиксели; обычно чуть ниже нуля из-за
/// выносов «о», «с») и x-высота шрифта, оценённые как в
/// [`crate::segment`]: медиана низов и медиана высот стоящих на ней букв.
fn line_metrics(f: &fontdue::Font, px: f32, t: u8) -> (f32, f32) {
    let mut boxes: Vec<(f32, f32)> = Vec::new(); // (низ, верх) над базовой
    for c in X_LETTERS.chars() {
        let (m, cov) = f.rasterize(c, px);
        if let Some((_, y0, _, y1)) = ink_box(&cov, m.width, t) {
            let top = (m.ymin + m.height as i32) as f32;
            boxes.push((top - (y1 + 1) as f32, top - y0 as f32));
        }
    }
    let mid = |mut v: Vec<f32>| {
        v.sort_by(f32::total_cmp);
        v[v.len() / 2]
    };
    let base = mid(boxes.iter().map(|b| b.0).collect());
    let rough = mid(boxes.iter().map(|b| b.1 - b.0).collect());
    let hs: Vec<f32> = boxes
        .iter()
        .filter(|b| (b.0 - base).abs() <= 0.12 * rough)
        .map(|b| b.1 - b.0)
        .collect();
    (base, mid(hs))
}

/// Рамка пикселей с покрытием не меньше `t`.
fn ink_box(cov: &[u8], w: usize, t: u8) -> Option<(usize, usize, usize, usize)> {
    if w == 0 {
        return None;
    }
    let mut b: Option<(usize, usize, usize, usize)> = None;
    for (i, &v) in cov.iter().enumerate() {
        if v >= t {
            let (x, y) = (i % w, i / w);
            b = Some(match b {
                None => (x, y, x, y),
                Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
            });
        }
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyph_fonts::{Face, Family};

    /// Нарисовать букву шрифтом, разметить и узнать.
    fn recognize(face: Face, c: char, px: f32) -> Vec<Choice> {
        let f = font(face).unwrap();
        let (m, cov) = f.rasterize(c, px);
        let (w, h) = (m.width as u32 + 8, m.height as u32 + 8);
        let mut b = crate::raster::Bitmap::empty(w, h);
        for y in 0..m.height {
            for x in 0..m.width {
                if cov[y * m.width + x] >= 128 {
                    b.px[((y as u32 + 4) * w + x as u32 + 4) as usize] = 1;
                }
            }
        }
        let labels = crate::components::label(&b);
        let comps: Vec<usize> = (0..labels.comps.len()).collect();
        let bbox = comps
            .iter()
            .map(|&i| {
                let c = &labels.comps[i];
                Bbox {
                    x0: c.x0,
                    y0: c.y0,
                    x1: c.x1,
                    y1: c.y1,
                }
            })
            .reduce(|a, b| Bbox {
                x0: a.x0.min(b.x0),
                y0: a.y0.min(b.y0),
                x1: a.x1.max(b.x1),
                y1: a.y1.max(b.y1),
            })
            .unwrap();
        let baseline = 4.0 + (m.ymin + m.height as i32) as f32;
        let xh = f.metrics('x', px).height as f32;
        let feat = Features::of_glyph(&labels, &comps, bbox, baseline, xh);
        Templates::get().classify(&feat, 5, None)
    }

    #[test]
    fn page_samples_win_over_font_templates() {
        // Образец страницы «ж» с признаками «ж» — ближе любого шрифтового.
        let face = Face::new(Family::Sans, true, false);
        let got = recognize(face, 'ж', 40.0);
        assert_eq!(got[0].ch, 'ж');
        let t = Templates::get();
        let f = {
            let fnt = font(face).unwrap();
            let (m, cov) = fnt.rasterize('ж', 40.0);
            Features::from_mask(
                m.width as u32,
                m.height as u32,
                |x, y| cov[y as usize * m.width + x as usize] >= 128,
                20.0,
                0.0,
                20.0,
            )
        };
        let mut set = PageSet::default();
        assert!(set.add(t, 'ж', f.clone()));
        let with = t.classify(&f, 3, Some(&set));
        assert_eq!(with[0].ch, 'ж');
        assert!(with[0].dist < 1e-6, "тот же образец — расстояние 0");
        assert!(!set.add(t, '☃', f), "символа нет в наборе");
    }

    #[test]
    fn knows_letters_of_its_own_fonts() {
        let face = Face::new(Family::Serif, false, false);
        for c in "жЖдДщЩз5S№%ґЇ".chars() {
            let got = recognize(face, c, 40.0);
            assert_eq!(got[0].ch, c, "{c}: {got:?}");
        }
        // Регистр по высоте: «о» и «О» одной формы.
        let small = recognize(face, 'о', 40.0);
        assert!(['о', 'o'].contains(&small[0].ch), "{small:?}");
        let big = recognize(face, 'О', 40.0);
        assert!(['О', 'O', '0'].contains(&big[0].ch), "{big:?}");
        // Запятая и апостроф — по положению.
        assert_eq!(recognize(face, ',', 40.0)[0].ch, ',');
        assert!(matches!(recognize(face, '\'', 40.0)[0].ch, '\'' | '’'));
    }
}
