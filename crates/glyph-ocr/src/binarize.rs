//! Бинаризация: какие пиксели — чернила.
//!
//! [`sauvola`] — локальный порог: в каждой точке порог считается по
//! среднему и разбросу яркости в окне вокруг неё, поэтому тень, пятна и
//! неровный фон не съедают текст. Среднее и разброс берутся из
//! интегральных изображений за постоянное время на пиксель.
//! Перед Sauvola контраст растягивается ([`stretch`]): у метода
//! постоянная «полного контраста», и бледную печать без растяжки он теряет.
//! [`otsu`] — один порог на всю картинку, для чистых сканов и проверок.

use crate::raster::{Bitmap, Gray};

/// Порог Оцу: делит гистограмму яркостей на два класса с наибольшим
/// межклассовым разбросом.
pub fn otsu(g: &Gray) -> u8 {
    let mut hist = [0u64; 256];
    for &v in &g.px {
        hist[v as usize] += 1;
    }
    let total = g.px.len() as f64;
    let sum_all: f64 = hist
        .iter()
        .enumerate()
        .map(|(i, &c)| i as f64 * c as f64)
        .sum();
    let (mut w0, mut sum0) = (0.0, 0.0);
    let (mut best, mut best_t) = (-1.0, 128u8);
    for (t, &count) in hist.iter().enumerate() {
        w0 += count as f64;
        if w0 == 0.0 {
            continue;
        }
        let w1 = total - w0;
        if w1 == 0.0 {
            break;
        }
        sum0 += t as f64 * count as f64;
        let (m0, m1) = (sum0 / w0, (sum_all - sum0) / w1);
        let between = w0 * w1 * (m0 - m1) * (m0 - m1);
        if between > best {
            best = between;
            best_t = (t + 1).min(255) as u8;
        }
    }
    best_t
}

/// Параметры Sauvola.
#[derive(Debug, Clone, Copy)]
pub struct Sauvola {
    /// Сторона окна в пикселях (нечётная).
    pub window: u32,
    /// Чувствительность: больше — тоньше штрихи и чище фон.
    pub k: f32,
    /// Наибольший разброс яркости (для 8 бит — 128).
    pub r: f32,
}

impl Sauvola {
    /// Подобрано на стенде (`glyph-bench --prep`) после [`stretch`]:
    /// окно — 1/80 короткой стороны (около высоты строки на листе A4
    /// при любом разрешении), k = 0.6.
    pub fn for_size(width: u32, height: u32) -> Self {
        let w = (width.min(height) / 80).max(15) | 1;
        Self {
            window: w,
            k: 0.6,
            r: 128.0,
        }
    }
}

pub fn sauvola(g: &Gray, p: Sauvola) -> Bitmap {
    let (w, h) = (g.width as usize, g.height as usize);
    let (sum, sq) = integrals(g);
    let stride = w + 1;
    let half = (p.window / 2) as usize;
    let mut out = Bitmap::empty(g.width, g.height);
    // Порог в каждой точке — по среднему и разбросу яркости в окне
    // (интегральные изображения); строки независимы, считаются на всех ядрах.
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let rows_per = h.div_ceil(threads).max(1);
    std::thread::scope(|s| {
        for (chunk, rows) in out.px.chunks_mut(rows_per * w).enumerate() {
            let (sum, sq) = (&sum, &sq);
            s.spawn(move || {
                for (ry, row) in rows.chunks_mut(w).enumerate() {
                    let y = chunk * rows_per + ry;
                    let (y0, y1) = (y.saturating_sub(half), (y + half + 1).min(h));
                    for (x, px) in row.iter_mut().enumerate() {
                        let (x0, x1) = (x.saturating_sub(half), (x + half + 1).min(w));
                        let n = ((x1 - x0) * (y1 - y0)) as f64;
                        let box_sum = |t: &[u64]| {
                            (t[y1 * stride + x1] + t[y0 * stride + x0]) as f64
                                - (t[y0 * stride + x1] + t[y1 * stride + x0]) as f64
                        };
                        let m = box_sum(sum) / n;
                        let dev = (box_sum(sq) / n - m * m).max(0.0).sqrt();
                        let t = m * (1.0 + p.k as f64 * (dev / p.r as f64 - 1.0));
                        *px = u8::from((g.px[y * w + x] as f64) < t);
                    }
                }
            });
        }
    });
    out
}

/// Интегральные изображения яркости и её квадрата (с нулевой первой
/// строкой и столбцом).
fn integrals(g: &Gray) -> (Vec<u64>, Vec<u64>) {
    let (w, h) = (g.width as usize, g.height as usize);
    let stride = w + 1;
    let mut sum = vec![0u64; stride * (h + 1)];
    let mut sq = vec![0u64; stride * (h + 1)];
    for y in 0..h {
        let (mut rs, mut rq) = (0u64, 0u64);
        for x in 0..w {
            let v = g.px[y * w + x] as u64;
            rs += v;
            rq += v * v;
            sum[(y + 1) * stride + x + 1] = sum[y * stride + x + 1] + rs;
            sq[(y + 1) * stride + x + 1] = sq[y * stride + x + 1] + rq;
        }
    }
    (sum, sq)
}

/// Растянуть контраст: самый тёмный тон страницы становится чёрным,
/// тон бумаги — белым. Бледная печать после этого бинаризуется как обычная.
pub fn stretch(g: &Gray) -> Gray {
    let mut hist = [0u64; 256];
    for &v in &g.px {
        hist[v as usize] += 1;
    }
    let n = g.px.len() as u64;
    let at = |p: f64| -> u8 {
        let target = (n as f64 * p) as u64;
        let mut acc = 0;
        for (v, &c) in hist.iter().enumerate() {
            acc += c;
            if acc > target {
                return v as u8;
            }
        }
        255
    };
    let (lo, hi) = (at(0.002), at(0.9));
    if hi as i32 <= lo as i32 + 10 {
        return g.clone();
    }
    let scale = 255.0 / (hi - lo) as f32;
    Gray {
        width: g.width,
        height: g.height,
        px: g
            .px
            .iter()
            .map(|&v| ((v.saturating_sub(lo)) as f32 * scale).min(255.0) as u8)
            .collect(),
    }
}

/// Шум фона (стандартное отклонение яркости). Берутся разности соседних
/// светлых пикселей: на ровном фоне они почти ноль, если шума нет.
pub fn noise_level(g: &Gray) -> f32 {
    let w = g.width as usize;
    let mut diffs: Vec<u8> = Vec::new();
    for y in (0..g.height as usize).step_by(3) {
        for x in (0..w.saturating_sub(1)).step_by(3) {
            let (a, b) = (g.px[y * w + x], g.px[y * w + x + 1]);
            if a > 140 && b > 140 {
                diffs.push(a.abs_diff(b));
            }
        }
    }
    if diffs.is_empty() {
        return 0.0;
    }
    let mid = diffs.len() / 2;
    let mad = *diffs.select_nth_unstable(mid).1 as f32;
    // Для нормального шума медиана |a − b| ≈ 0.954·σ.
    mad / 0.954
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stretch_keeps_blank_page() {
        // Белая страница: самый тёмный тон 255 (раньше переполнение u8).
        let g = Gray::white(40, 30);
        assert_eq!(stretch(&g).px, g.px);
    }

    fn page(bg: impl Fn(u32, u32) -> u8) -> Gray {
        // Фон и «штрих» 6×6 в каждом углу сетки. Штрихи букв всегда
        // тоньше окна Sauvola; внутри сплошного пятна шире окна метод
        // видит фон, это его известное свойство.
        let mut g = Gray::white(200, 200);
        for y in 0..200 {
            for x in 0..200 {
                let ink = (x % 100) < 6 && (y % 100) < 6;
                g.px[(y * 200 + x) as usize] = if ink { 20 } else { bg(x, y) };
            }
        }
        g
    }

    #[test]
    fn otsu_splits_ink_and_paper() {
        let t = otsu(&page(|_, _| 240));
        assert!(t > 20 && t <= 240, "{t}");
    }

    #[test]
    fn sauvola_survives_uneven_light() {
        // Фон темнеет слева направо с 250 до 90; правые квадраты темнее фона
        // всего на 70, но всё равно должны найтись, а фон — нет.
        let mut g = page(|x, _| 250 - (x * 160 / 200) as u8);
        for y in 104..110 {
            for x in 104..110 {
                g.px[y * 200 + x] = 60;
            }
        }
        let b = sauvola(&g, Sauvola::for_size(200, 200));
        assert!(b.get(106, 106));
        assert!(b.get(2, 2));
        assert!(!b.get(60, 60) && !b.get(190, 150));
        // Глобальный Оцу на том же листе ошибается: тёмный фон справа —
        // «чернила».
        let o = Bitmap::threshold(&g, otsu(&g));
        assert!(o.get(190, 150));
    }

    #[test]
    fn noise_estimate() {
        let clean = page(|_, _| 230);
        assert!(noise_level(&clean) < 1.0);
        // Псевдошум ±20.
        let noisy = page(|x, y| (230i32 + ((x * 7919 + y * 104729) % 41) as i32 - 20) as u8);
        assert!(noise_level(&noisy) > 5.0);
    }
}
