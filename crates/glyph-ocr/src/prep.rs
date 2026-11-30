//! Подготовка скана к распознаванию: полутон → (медианный фильтр при
//! шуме) → растяжка контраста → бинаризация Sauvola → выравнивание
//! наклона → чистка сора.

use glyph_core::Image;

use crate::binarize::{noise_level, sauvola, stretch, Sauvola};
use crate::components::despeckle;
use crate::raster::{median3, rotate, Bitmap, Gray};
use crate::skew;

/// При каком шуме фона (σ яркости) включать медианный фильтр.
const NOISY: f32 = 6.0;
/// Наклоны меньше этого не исправляются: поворот слегка размывает.
const MIN_SKEW: f32 = 0.05;

#[derive(Debug, Clone)]
pub struct Prepared {
    /// Полутоновая страница после выравнивания.
    pub gray: Gray,
    /// Чернила после выравнивания и чистки.
    pub ink: Bitmap,
    /// Найденный наклон, градусы (страница повёрнута на минус этот угол).
    pub skew: f32,
    /// Шум фона до обработки.
    pub noise: f32,
    /// Сколько пятен сора убрано.
    pub specks: usize,
}

pub fn prepare(img: &Image) -> Prepared {
    let mut gray = Gray::from_image(img);
    let noise = noise_level(&gray);
    if noise > NOISY {
        gray = median3(&gray);
    }
    gray = stretch(&gray);
    let params = Sauvola::for_size(gray.width, gray.height);
    let mut ink = sauvola(&gray, params);
    let found = skew::estimate(&ink);
    let mut angle = 0.0;
    if found.angle.abs() >= MIN_SKEW && found.confidence > 1.2 {
        angle = found.angle;
        gray = rotate(&gray, -angle);
        ink = sauvola(&gray, params);
    }
    let specks = despeckle(&mut ink);
    Prepared {
        gray,
        ink,
        skew: angle,
        noise,
        specks,
    }
}

/// Сравнение двух масок чернил (F-мера, как в конкурсах DIBCO):
/// 1.0 — совпадают, 0 — ничего общего.
pub fn f_measure(got: &Bitmap, truth: &Bitmap) -> f64 {
    let (mut tp, mut fp, mut fneg) = (0u64, 0u64, 0u64);
    for (&g, &t) in got.px.iter().zip(&truth.px) {
        match (g != 0, t != 0) {
            (true, true) => tp += 1,
            (true, false) => fp += 1,
            (false, true) => fneg += 1,
            _ => {}
        }
    }
    if tp == 0 {
        return 0.0;
    }
    let precision = tp as f64 / (tp + fp) as f64;
    let recall = tp as f64 / (tp + fneg) as f64;
    2.0 * precision * recall / (precision + recall)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_measure_basics() {
        let mut a = Bitmap::empty(4, 1);
        a.px = vec![1, 1, 0, 0];
        assert_eq!(f_measure(&a, &a), 1.0);
        let mut b = Bitmap::empty(4, 1);
        b.px = vec![1, 0, 1, 0];
        assert!((f_measure(&a, &b) - 0.5).abs() < 1e-9);
        assert_eq!(f_measure(&Bitmap::empty(4, 1), &a), 0.0);
    }
}
