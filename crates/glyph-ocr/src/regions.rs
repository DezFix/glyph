//! Нетекстовые области страницы: таблицы с линейками и картинки.
//!
//! **Таблица** — графическая область (линейки сетки связаны в одну
//! область), в которой есть хотя бы по две горизонтальные и вертикальные
//! линейки почти во всю её ширину и высоту. Границы столбцов и строк —
//! середины линеек.
//!
//! **Картинка** (фото, печать, логотип) — там, где много полутонов:
//! у печатного текста после растяжки контраста пиксели почти только
//! белые и чёрные, у фото — серые. Страница делится на клетки, клетки с
//! большой долей серого сливаются в прямоугольники.

use crate::raster::Gray;
use crate::segment::{Bbox, Segmentation};

/// Сетка таблицы: границы столбцов (x) и строк (y), пиксели.
#[derive(Debug, Clone, PartialEq)]
pub struct Grid {
    pub cols: Vec<f32>,
    pub rows: Vec<f32>,
}

impl Grid {
    pub fn bbox(&self) -> Bbox {
        Bbox {
            x0: self.cols[0] as u32,
            y0: self.rows[0] as u32,
            x1: *self.cols.last().expect("столбцы есть") as u32,
            y1: *self.rows.last().expect("строки есть") as u32,
        }
    }
}

/// Линейка — ряд, где чернил области не меньше этой доли её длины.
const RULE_FILL: f32 = 0.8;

/// Таблицы среди графических областей.
pub fn find_tables(seg: &Segmentation) -> Vec<Grid> {
    let l = &seg.labels;
    let mut out = Vec::new();
    for &ci in &seg.graphics {
        let c = &l.comps[ci];
        let (w, h) = (c.width(), c.height());
        if (w as f32) < 4.0 * seg.text_height || (h as f32) < 2.0 * seg.text_height {
            continue;
        }
        let id = ci as u32 + 1;
        let mut row = vec![0u32; h as usize];
        let mut col = vec![0u32; w as usize];
        for y in c.y0..=c.y1 {
            for x in c.x0..=c.x1 {
                if l.labels[(y * l.width + x) as usize] == id {
                    row[(y - c.y0) as usize] += 1;
                    col[(x - c.x0) as usize] += 1;
                }
            }
        }
        let rules = |proj: &[u32], len: u32, start: u32| -> Vec<f32> {
            let mut out = Vec::new();
            let mut run: Option<(usize, usize)> = None;
            for (i, &v) in proj.iter().enumerate() {
                if v as f32 >= RULE_FILL * len as f32 {
                    run = Some(run.map_or((i, i), |(s, _)| (s, i)));
                } else if let Some((s, e)) = run.take() {
                    out.push(start as f32 + (s + e) as f32 / 2.0);
                }
            }
            if let Some((s, e)) = run {
                out.push(start as f32 + (s + e) as f32 / 2.0);
            }
            out
        };
        let rows = rules(&row, w, c.y0);
        let cols = rules(&col, h, c.x0);
        if rows.len() >= 2 && cols.len() >= 2 {
            out.push(Grid { cols, rows });
        }
    }
    out
}

/// Сторона клетки поиска картинок, доли высоты текста.
const CELL_TH: f32 = 1.0;
/// Клетка картинки — если полутонов (не фон и не чернила) больше этой доли.
const GRAY_SHARE: f32 = 0.35;
/// Полутон — между этими долями яркости фона клетки.
const MID_LO: f32 = 0.3;
const MID_HI: f32 = 0.82;

/// Клетка темнее освещения бумаги на столько — картинка.
const DARKER_THAN_PAPER: f32 = 35.0;

/// Гладкая поверхность (многочлен 2-й степени от x, y) по значениям
/// клеток; выбросы вниз (картинки, плотный текст) отбрасываются за
/// несколько проходов. Значение поверхности в каждой клетке.
fn fit_surface(v: &[f32], cw: u32, ch: u32) -> Vec<f32> {
    let terms = |i: usize| {
        let (x, y) = (
            (i as u32 % cw) as f64 / cw as f64,
            (i as u32 / cw) as f64 / ch as f64,
        );
        [1.0, x, y, x * x, y * y, x * y]
    };
    let mut keep = vec![true; v.len()];
    let mut coef = [
        v.iter().sum::<f32>() as f64 / v.len() as f64,
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
    ];
    for _ in 0..4 {
        let mut a = [[0f64; 7]; 6];
        for (i, &val) in v.iter().enumerate() {
            if !keep[i] {
                continue;
            }
            let t = terms(i);
            for r in 0..6 {
                for c in 0..6 {
                    a[r][c] += t[r] * t[c];
                }
                a[r][6] += t[r] * val as f64;
            }
        }
        if let Some(sol) = solve6(a) {
            coef = sol;
        }
        let at = |i: usize| terms(i).iter().zip(&coef).map(|(t, c)| t * c).sum::<f64>() as f32;
        for (i, k) in keep.iter_mut().enumerate() {
            *k = at(i) - v[i] < DARKER_THAN_PAPER / 2.0;
        }
    }
    (0..v.len())
        .map(|i| terms(i).iter().zip(&coef).map(|(t, c)| t * c).sum::<f64>() as f32)
        .collect()
}

/// Решить систему 6×6 (расширенная матрица), Гаусс с выбором главного.
fn solve6(mut a: [[f64; 7]; 6]) -> Option<[f64; 6]> {
    for col in 0..6 {
        let piv = (col..6).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))?;
        if a[piv][col].abs() < 1e-9 {
            return None;
        }
        a.swap(col, piv);
        let p = a[col];
        for (r, row) in a.iter_mut().enumerate() {
            if r != col {
                let f = row[col] / p[col];
                for (x, q) in row.iter_mut().zip(&p).skip(col) {
                    *x -= f * q;
                }
            }
        }
    }
    let mut out = [0f64; 6];
    for (i, row) in a.iter().enumerate() {
        out[i] = row[6] / row[i];
    }
    Some(out)
}

/// Картинки на полутоновой странице (после растяжки контраста).
/// `th` — высота текста, пиксели. Прямоугольники не меньше 3×3 высот
/// текста; рядом стоящие клетки сливаются.
pub fn find_pictures(g: &Gray, th: f32) -> Vec<Bbox> {
    let cell = (th * CELL_TH).max(8.0) as u32;
    let (cw, ch) = (g.width / cell, g.height / cell);
    if cw == 0 || ch == 0 {
        return Vec::new();
    }
    let mut pic = vec![false; (cw * ch) as usize];
    let mut bgs = vec![0f32; (cw * ch) as usize];
    for cy in 0..ch {
        for cx in 0..cw {
            // Полутона — относительно фона клетки (90-й процентиль её
            // яркости): тень на скане ровно темнит фон, а у фото тона
            // разбросаны между фоном и чернилами.
            let mut hist = [0u32; 256];
            for y in cy * cell..(cy + 1) * cell {
                for x in cx * cell..(cx + 1) * cell {
                    hist[g.px[(y * g.width + x) as usize] as usize] += 1;
                }
            }
            let n = cell * cell;
            let mut acc = 0;
            let bg = (0..256)
                .find(|&v| {
                    acc += hist[v];
                    acc as f32 >= 0.9 * n as f32
                })
                .unwrap_or(255) as f32;
            let (lo, hi) = ((MID_LO * bg) as usize, (MID_HI * bg) as usize);
            let mid: u32 = hist[lo..=hi.min(255)].iter().sum();
            pic[(cy * cw + cx) as usize] = bg > 40.0 && mid as f32 > GRAY_SHARE * n as f32;
            bgs[(cy * cw + cx) as usize] = bg;
        }
    }
    // Плавные участки фото: клетка заметно темнее освещения бумаги —
    // гладкой поверхности, подогнанной по фону клеток (тень в неё
    // укладывается, картинка — нет).
    let paper = fit_surface(&bgs, cw, ch);
    for (i, p) in pic.iter_mut().enumerate() {
        if paper[i] - bgs[i] > DARKER_THAN_PAPER {
            *p = true;
        }
    }
    // Связные группы клеток (8-связность) → рамки.
    let mut seen = vec![false; pic.len()];
    let mut out = Vec::new();
    for start in 0..pic.len() {
        if !pic[start] || seen[start] {
            continue;
        }
        seen[start] = true;
        let mut stack = vec![start];
        let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
        let mut n = 0;
        while let Some(p) = stack.pop() {
            n += 1;
            let (x, y) = (p as u32 % cw, p as u32 / cw);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            for dy in -1i64..=1 {
                for dx in -1i64..=1 {
                    let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                    if nx < 0 || ny < 0 || nx >= cw as i64 || ny >= ch as i64 {
                        continue;
                    }
                    let q = (ny as u32 * cw + nx as u32) as usize;
                    if pic[q] && !seen[q] {
                        seen[q] = true;
                        stack.push(q);
                    }
                }
            }
        }
        let (bw, bh) = (x1 - x0 + 1, y1 - y0 + 1);
        // Маленькие группы — пятна, а не картинки; редкие клетки в
        // большой рамке — тоже (тень, грязь).
        if bw < 3 || bh < 3 || (n as f32) < 0.4 * (bw * bh) as f32 {
            continue;
        }
        out.push(Bbox {
            x0: x0 * cell,
            y0: y0 * cell,
            x1: ((x1 + 1) * cell - 1).min(g.width - 1),
            y1: ((y1 + 1) * cell - 1).min(g.height - 1),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raster::Bitmap;

    #[test]
    fn grid_from_ruled_table() {
        // Таблица 3×2 клетки по 60×30 px, линейки по 2 px; текст ~20 px.
        let mut b = Bitmap::empty(300, 200);
        let mut rect = |x0: u32, y0: u32, w: u32, h: u32| {
            for y in y0..y0 + h {
                for x in x0..x0 + w {
                    b.px[(y * 300 + x) as usize] = 1;
                }
            }
        };
        for r in 0..3 {
            rect(20, 20 + r * 30, 182, 2);
        }
        for c in 0..4 {
            rect(20 + c * 60, 20, 2, 62);
        }
        // Немного «текста», чтобы была высота текста.
        for k in 0..6 {
            rect(30 + k * 25, 150, 12, 20);
        }
        let seg = crate::segment::segment(&b, Default::default());
        let t = find_tables(&seg);
        assert_eq!(t.len(), 1, "{:?}", seg.graphics);
        assert_eq!(t[0].cols.len(), 4);
        assert_eq!(t[0].rows.len(), 3);
        assert!((t[0].cols[1] - 80.5).abs() < 1.0, "{:?}", t[0].cols);
    }

    #[test]
    fn picture_is_gray_area() {
        let mut g = Gray::white(400, 300);
        for y in 50..200 {
            for x in 100..300 {
                g.px[y * 400 + x] = (80 + (x + y) % 100) as u8;
            }
        }
        let p = find_pictures(&g, 20.0);
        assert_eq!(p.len(), 1);
        let b = p[0];
        assert!(
            b.x0 <= 100 && b.x0 >= 80 && b.x1 >= 280 && b.y0 <= 60 && b.y1 >= 180,
            "{b:?}"
        );
    }
}
