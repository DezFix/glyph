//! Наклон страницы по профилю проекций.
//!
//! Если повернуть систему координат на правильный угол, строки текста
//! ложатся горизонтально: проекция чернил на вертикальную ось даёт
//! острые пики (строки) и провалы (межстрочные промежутки). Ищется угол,
//! при котором сумма квадратов профиля наибольшая: сначала грубо, потом
//! всё точнее вокруг лучшего угла.

use crate::raster::Bitmap;

/// Результат: угол в градусах в соглашении [`crate::raster::rotate`]
/// (положительный — содержимое повёрнуто по часовой). Чтобы выпрямить
/// страницу, её поворачивают на `-angle`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Skew {
    pub angle: f32,
    /// Во сколько раз лучший профиль острее среднего по перебору;
    /// около 1 — текста нет или угол не определяется.
    pub confidence: f32,
}

/// Наибольший наклон, который ищем (градусы).
pub const MAX_SKEW: f32 = 15.0;

pub fn estimate(b: &Bitmap) -> Skew {
    // Точки чернил: каждая строка, но через столбец. Строки брать все
    // обязательно: с шагом 2 при нулевом угле профиль попадает только в
    // чётные ячейки, и 0° ложно выигрывает у настоящего угла.
    let (cx, cy) = (b.width as f32 / 2.0, b.height as f32 / 2.0);
    let mut pts: Vec<(f32, f32)> = Vec::new();
    for y in 0..b.height {
        for x in (0..b.width).step_by(2) {
            if b.get(x, y) {
                pts.push((x as f32 - cx, y as f32 - cy));
            }
        }
    }
    if pts.len() < 50 {
        return Skew {
            angle: 0.0,
            confidence: 0.0,
        };
    }
    let diag = (b.width as f32).hypot(b.height as f32);
    let bins = diag.ceil() as usize + 2;
    let mut hist = vec![0u32; bins];
    let mut score = |deg: f32| -> f64 {
        hist.iter_mut().for_each(|v| *v = 0);
        let t = deg.to_radians().tan();
        for &(x, y) in &pts {
            // Строка, наклонённая на deg, после вычитания x·tg становится ровной.
            let yy = y - x * t + diag / 2.0;
            hist[(yy as usize).min(bins - 1)] += 1;
        }
        hist.iter().map(|&v| (v as f64) * (v as f64)).sum()
    };

    let mut best = (0.0f32, f64::MIN);
    let mut all = Vec::new();
    let mut a = -MAX_SKEW;
    while a <= MAX_SKEW + 1e-3 {
        let s = score(a);
        all.push(s);
        if s > best.1 {
            best = (a, s);
        }
        a += 0.5;
    }
    for (span, step) in [(0.5f32, 0.05f32), (0.05, 0.01)] {
        let center = best.0;
        let mut a = center - span;
        while a <= center + span + 1e-4 {
            let s = score(a);
            if s > best.1 {
                best = (a, s);
            }
            a += step;
        }
    }
    let mean = all.iter().sum::<f64>() / all.len() as f64;
    Skew {
        angle: (best.0 * 100.0).round() / 100.0,
        confidence: (best.1 / mean) as f32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raster::{rotate, Gray};

    /// «Страница»: 12 строк из прямоугольных «слов».
    fn lines_page() -> Gray {
        let (w, h) = (800u32, 900u32);
        let mut g = Gray::white(w, h);
        for line in 0..12 {
            let y0 = 100 + line * 60;
            let mut x = 80;
            let mut k = 0;
            while x < 700 {
                let len = 40 + (k * 37 % 50);
                for y in y0..y0 + 22 {
                    for xx in x..(x + len).min(720) {
                        g.px[(y * w + xx) as usize] = 0;
                    }
                }
                x += len + 18;
                k += 1;
            }
        }
        g
    }

    #[test]
    fn finds_skew_both_ways() {
        let page = lines_page();
        for angle in [-7.3f32, -1.2, 0.0, 0.4, 2.5, 11.0] {
            let tilted = rotate(&page, angle);
            let s = estimate(&Bitmap::threshold(&tilted, 128));
            assert!(
                (s.angle - angle).abs() <= 0.1,
                "наклон {angle}: найдено {}",
                s.angle
            );
            assert!(s.confidence > 1.5);
        }
    }

    #[test]
    fn blank_page_has_no_skew() {
        let s = estimate(&Bitmap::empty(300, 300));
        assert_eq!(s.angle, 0.0);
        assert_eq!(s.confidence, 0.0);
    }
}
