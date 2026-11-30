//! Снимок листа: найти лист на фоне (стол, руки) и выпрямить перспективу.
//!
//! 1. Картинка уменьшается (длинная сторона ~800 px) и слегка
//!    размывается, порог Оцу отделяет светлую бумагу от фона.
//! 2. Самая большая светлая область — лист. Его углы — крайние точки
//!    по диагоналям (min/max x+y и x−y): так находятся углы и при
//!    наклоне, и при перспективе до ~30°.
//! 3. Если лист занимает почти всю картинку или касается всех краёв,
//!    это скан, а не снимок, — ничего не делается.
//! 4. Гомография переводит четырёхугольник листа в прямоугольник того
//!    же размера, лист перерисовывается билинейно.

use crate::raster::Gray;

/// Четырёхугольник: левый верхний, правый верхний, правый нижний,
/// левый нижний углы (x, y) в пикселях.
pub type Quad = [(f32, f32); 4];

/// Матрица 3×3 проективного преобразования (последний элемент 1).
pub type Homography = [f64; 9];

/// Гомография, переводящая точки `from` в `to` (4 пары). `None`, если
/// точки вырождены (три на одной прямой).
pub fn homography(from: &Quad, to: &Quad) -> Option<Homography> {
    // u = (h0 x + h1 y + h2) / (h6 x + h7 y + 1), v — с h3..h5.
    let mut a = [[0f64; 9]; 8];
    for k in 0..4 {
        let (x, y) = (from[k].0 as f64, from[k].1 as f64);
        let (u, v) = (to[k].0 as f64, to[k].1 as f64);
        a[2 * k] = [x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y, u];
        a[2 * k + 1] = [0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y, v];
    }
    // Гаусс с выбором главного элемента.
    for col in 0..8 {
        let piv = (col..8).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))?;
        if a[piv][col].abs() < 1e-12 {
            return None;
        }
        a.swap(col, piv);
        let pivot_row = a[col];
        for (r, row) in a.iter_mut().enumerate() {
            if r != col {
                let f = row[col] / pivot_row[col];
                for (x, p) in row.iter_mut().zip(&pivot_row).skip(col) {
                    *x -= f * p;
                }
            }
        }
    }
    let mut h = [0f64; 9];
    for (i, row) in a.iter().enumerate() {
        h[i] = row[8] / row[i];
    }
    h[8] = 1.0;
    Some(h)
}

/// Применить гомографию к точке.
pub fn apply(h: &Homography, x: f64, y: f64) -> (f64, f64) {
    let w = h[6] * x + h[7] * y + h[8];
    (
        (h[0] * x + h[1] * y + h[2]) / w,
        (h[3] * x + h[4] * y + h[5]) / w,
    )
}

/// Картинка `w`×`h`, где пиксель (x, y) берётся из `src` в точке
/// `apply(to_src, x, y)` (билинейно); вне `src` — `bg`.
pub fn warp(src: &Gray, to_src: &Homography, w: u32, h: u32, bg: u8) -> Gray {
    let mut out = Gray::white(w, h);
    let (sw, sh) = (src.width as f64, src.height as f64);
    for y in 0..h {
        for x in 0..w {
            let (sx, sy) = apply(to_src, x as f64 + 0.5, y as f64 + 0.5);
            let (sx, sy) = (sx - 0.5, sy - 0.5);
            out.px[(y * w + x) as usize] =
                if sx < -0.5 || sy < -0.5 || sx > sw - 0.5 || sy > sh - 0.5 {
                    bg
                } else {
                    bilinear(src, sx as f32, sy as f32)
                };
        }
    }
    out
}

fn bilinear(src: &Gray, x: f32, y: f32) -> u8 {
    let x = x.clamp(0.0, (src.width - 1) as f32);
    let y = y.clamp(0.0, (src.height - 1) as f32);
    let (x0, y0) = (x.floor() as u32, y.floor() as u32);
    let (x1, y1) = ((x0 + 1).min(src.width - 1), (y0 + 1).min(src.height - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let g = |x, y| src.get(x, y) as f32;
    let top = g(x0, y0) * (1.0 - fx) + g(x1, y0) * fx;
    let bot = g(x0, y1) * (1.0 - fx) + g(x1, y1) * fx;
    (top * (1.0 - fy) + bot * fy).round() as u8
}

/// Длинная сторона уменьшенной копии для поиска листа.
const SMALL: u32 = 800;
/// Радиус фильтра максимума (стирает буквы на уменьшенной копии).
const CLOSE_R: i64 = 3;
/// Бумага должна быть заметно светлее фона (разница средних яркостей):
/// граница тени на скане — плавная и такой разницы не даёт.
const MIN_CONTRAST: f32 = 60.0;
/// Светлая область должна заполнять свой четырёхугольник почти целиком.
const MIN_FILL: f32 = 0.9;

/// Найти лист на снимке. `None` — листа нет или это скан (лист во всю
/// картинку).
pub fn find_page(g: &Gray) -> Option<Quad> {
    // 1. Уменьшить усреднением.
    let k = (g.width.max(g.height)).div_ceil(SMALL).max(1);
    let (w, h) = (g.width / k, g.height / k);
    if w < 50 || h < 50 {
        return None;
    }
    let mut small = Gray::white(w, h);
    for y in 0..h {
        for x in 0..w {
            let mut s = 0u32;
            for dy in 0..k {
                for dx in 0..k {
                    s += g.get(x * k + dx, y * k + dy) as u32;
                }
            }
            small.px[(y * w + x) as usize] = (s / (k * k)) as u8;
        }
    }
    // Буквы на уменьшенной копии — тёмные точки внутри листа; закрытие
    // (максимум в окне) их стирает, края листа почти не двигаются.
    let small = max_filter(&small, CLOSE_R);
    let t = crate::binarize::otsu(&small);
    // 2. Самая большая светлая область (4-связность, заливка).
    let bright = |i: usize| small.px[i] >= t;
    let mut seen = vec![false; (w * h) as usize];
    let mut best: Vec<usize> = Vec::new();
    for start in 0..seen.len() {
        if seen[start] || !bright(start) {
            continue;
        }
        let mut comp = vec![start];
        seen[start] = true;
        let mut i = 0;
        while i < comp.len() {
            let p = comp[i];
            i += 1;
            let (x, y) = ((p as u32 % w) as i64, (p as u32 / w) as i64);
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                    continue;
                }
                let q = (ny as u32 * w + nx as u32) as usize;
                if !seen[q] && bright(q) {
                    seen[q] = true;
                    comp.push(q);
                }
            }
        }
        if comp.len() > best.len() {
            best = comp;
        }
    }
    let area = best.len() as f32 / (w * h) as f32;
    if !(0.15..=0.97).contains(&area) {
        return None;
    }
    let mut inside = vec![false; (w * h) as usize];
    for &p in &best {
        inside[p] = true;
    }
    let (mut sum_in, mut sum_out) = (0f64, 0f64);
    for (i, &v) in small.px.iter().enumerate() {
        if inside[i] {
            sum_in += v as f64;
        } else {
            sum_out += v as f64;
        }
    }
    let n_out = (w * h) as usize - best.len();
    let contrast = sum_in / best.len() as f64 - sum_out / n_out.max(1) as f64;
    if (contrast as f32) < MIN_CONTRAST {
        return None;
    }
    // 3. Скан: лист касается всех четырёх краёв.
    let xy = |p: &usize| ((*p as u32 % w) as f32, (*p as u32 / w) as f32);
    let touches = |f: &dyn Fn(f32, f32) -> bool| {
        best.iter()
            .filter(|p| {
                let (x, y) = xy(p);
                f(x, y)
            })
            .count()
            > (w.min(h) / 10) as usize
    };
    let (wf, hf) = ((w - 1) as f32, (h - 1) as f32);
    let edges = [
        touches(&|x, _| x == 0.0),
        touches(&|x, _| x == wf),
        touches(&|_, y| y == 0.0),
        touches(&|_, y| y == hf),
    ];
    if edges.iter().all(|&e| e) {
        return None;
    }
    // 4. Углы — крайние точки по диагоналям.
    let pick = |score: &dyn Fn(f32, f32) -> f32| {
        best.iter()
            .map(xy)
            .max_by(|a, b| score(a.0, a.1).total_cmp(&score(b.0, b.1)))
            .expect("область не пуста")
    };
    let tl = pick(&|x, y| -(x + y));
    let br = pick(&|x, y| x + y);
    let tr = pick(&|x, y| x - y);
    let bl = pick(&|x, y| y - x);
    // Обратно в полный размер (центр уменьшенного пикселя).
    // Заполнение: площадь области против площади четырёхугольника.
    let quad_area = |q: [(f32, f32); 4]| {
        let mut a = 0.0;
        for i in 0..4 {
            let (p, n) = (q[i], q[(i + 1) % 4]);
            a += p.0 * n.1 - n.0 * p.1;
        }
        (a / 2.0f32).abs()
    };
    let fill = best.len() as f32 / quad_area([tl, tr, br, bl]).max(1.0);
    if fill < MIN_FILL {
        return None;
    }
    // Обратно в полный размер (центр уменьшенного пикселя) и внутрь на
    // запас фильтра максимума, чтобы в лист не попала полоса фона.
    let kf = k as f32;
    let (cx, cy) = (
        (tl.0 + tr.0 + br.0 + bl.0) / 4.0,
        (tl.1 + tr.1 + br.1 + bl.1) / 4.0,
    );
    let inset = (CLOSE_R + 1) as f32 * std::f32::consts::SQRT_2;
    let up = |p: (f32, f32)| {
        let (dx, dy) = (cx - p.0, cy - p.1);
        let len = (dx * dx + dy * dy).sqrt().max(1.0);
        (
            (p.0 + dx / len * inset + 0.5) * kf,
            (p.1 + dy / len * inset + 0.5) * kf,
        )
    };
    let q = [up(tl), up(tr), up(br), up(bl)];
    // Вырожденный четырёхугольник (углы слиплись) — не лист.
    let side = |a: (f32, f32), b: (f32, f32)| ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt();
    let min_side = (g.width.min(g.height) as f32) * 0.2;
    if side(q[0], q[1]) < min_side || side(q[1], q[2]) < min_side {
        return None;
    }
    Some(q)
}

/// Максимум в квадрате (2r+1)×(2r+1).
fn max_filter(src: &Gray, r: i64) -> Gray {
    let (w, h) = (src.width as i64, src.height as i64);
    let pass = |img: &Gray, horizontal: bool| {
        let mut out = img.clone();
        for y in 0..h {
            for x in 0..w {
                let mut m = 0u8;
                for d in -r..=r {
                    let (sx, sy) = if horizontal {
                        ((x + d).clamp(0, w - 1), y)
                    } else {
                        (x, (y + d).clamp(0, h - 1))
                    };
                    m = m.max(img.px[(sy * w + sx) as usize]);
                }
                out.px[(y * w + x) as usize] = m;
            }
        }
        out
    };
    pass(&pass(src, true), false)
}

/// Насколько пропорции снимка могут отличаться от бумаги, чтобы их
/// подтянуть к ней.
const PAPER_SNAP: f32 = 0.06;

/// Поправка высоты выпрямленного листа: перспектива искажает пропорции,
/// и если они близки к стандартной бумаге (A4/A5 — √2, Letter, Legal),
/// верны пропорции бумаги. Картинку для распознавания это не трогает
/// (растяжка мешает узнавать буквы) — поправка применяется к рамкам и
/// размерам на выходе. 1 — поправки нет.
pub fn paper_stretch(width: f32, height: f32) -> f32 {
    let (short, long) = (width.min(height), width.max(height));
    [std::f32::consts::SQRT_2, 11.0 / 8.5, 14.0 / 8.5]
        .into_iter()
        .find(|r| ((long / short) / r - 1.0).abs() < PAPER_SNAP)
        .map_or(1.0, |r| {
            let want = if height >= width {
                width * r
            } else {
                width / r
            };
            want / height
        })
}

/// Выпрямить лист: четырёхугольник становится прямоугольником со
/// сторонами, равными длинным сторонам четырёхугольника.
pub fn rectify(g: &Gray, q: &Quad) -> Option<Gray> {
    let d = |a: (f32, f32), b: (f32, f32)| ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt();
    let w = d(q[0], q[1]).max(d(q[3], q[2])).round() as u32;
    let h = d(q[0], q[3]).max(d(q[1], q[2])).round() as u32;
    let rect: Quad = [
        (0.0, 0.0),
        (w as f32, 0.0),
        (w as f32, h as f32),
        (0.0, h as f32),
    ];
    let to_src = homography(&rect, q)?;
    Some(warp(g, &to_src, w, h, 255))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn homography_maps_corners() {
        let from: Quad = [(0.0, 0.0), (100.0, 0.0), (100.0, 50.0), (0.0, 50.0)];
        let to: Quad = [(10.0, 5.0), (120.0, 12.0), (110.0, 70.0), (3.0, 60.0)];
        let h = homography(&from, &to).unwrap();
        for k in 0..4 {
            let (u, v) = apply(&h, from[k].0 as f64, from[k].1 as f64);
            assert!((u - to[k].0 as f64).abs() < 1e-6 && (v - to[k].1 as f64).abs() < 1e-6);
        }
    }

    #[test]
    fn paper_stretch_restores_a4() {
        // Снимок сплющил A4 по высоте на 4 %: поправка возвращает √2.
        let f = paper_stretch(1000.0, 1000.0 * std::f32::consts::SQRT_2 * 0.96);
        assert!((f - 1.0 / 0.96).abs() < 1e-4, "{f}");
        // Не похоже на бумагу — без поправки.
        assert_eq!(paper_stretch(1000.0, 1000.0), 1.0);
    }

    #[test]
    fn finds_tilted_page_on_dark_table() {
        // Светлый четырёхугольник на тёмном фоне.
        let (w, h) = (600u32, 800u32);
        let q: Quad = [(80.0, 60.0), (530.0, 100.0), (500.0, 740.0), (60.0, 700.0)];
        let page = Gray::white(100, 100);
        let rect: Quad = [(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)];
        let to_page = homography(&q, &rect).unwrap();
        let img = warp(&page, &to_page, w, h, 60);
        let found = find_page(&img).expect("лист найден");
        for k in 0..4 {
            let dist = ((found[k].0 - q[k].0).powi(2) + (found[k].1 - q[k].1).powi(2)).sqrt();
            assert!(dist < 6.0, "угол {k}: {:?} против {:?}", found[k], q[k]);
        }
        // Скан во весь кадр — не трогаем.
        assert!(find_page(&Gray::white(600, 800)).is_none());
    }
}
