//! Подготовка скана к распознаванию: полутон → (снимок: найти лист и
//! выпрямить перспективу) → (медианный фильтр при
//! шуме) → растяжка контраста → бинаризация Sauvola → (увеличение вдвое,
//! если текст мелкий в пикселях) → выравнивание наклона → чистка сора.

use glyph_core::Image;

use crate::binarize::{noise_level, sauvola, stretch, Sauvola};
use crate::components::{despeckle, label, text_height};
use crate::raster::{median3, rotate, upscale2, Bitmap, Gray};
use crate::skew;

/// При каком шуме фона (σ яркости) включать медианный фильтр.
const NOISY: f32 = 6.0;
/// Наклоны меньше этого не исправляются: поворот слегка размывает.
const MIN_SKEW: f32 = 0.05;
/// Текст ниже этой высоты (пиксели) увеличивается вдвое: на 200 dpi
/// и в снимках буквы 15–20 px, хвосты запятых и засечки теряются.
const UPSCALE_BELOW: f32 = 22.0;

#[derive(Debug, Clone)]
pub struct Prepared {
    /// Полутоновая страница после выравнивания.
    pub gray: Gray,
    /// Чернила после выравнивания и чистки.
    pub ink: Bitmap,
    /// Найденный наклон, градусы (страница повёрнута на минус этот угол).
    pub skew: f32,
    /// Лист на снимке (углы в пикселях исходной картинки), если картинка
    /// была снимком и лист выпрямлен; дальше всё в координатах листа.
    pub page: Option<crate::page::Quad>,
    /// Поправка вертикали выпрямленного снимка до пропорций бумаги:
    /// y и высоты на выходе умножаются на неё (см. [`crate::page::paper_stretch`]).
    pub stretch_y: f32,
    /// Во сколько раз страница увеличена (1 или 2): координаты в `gray`
    /// и `ink` делятся на него, чтобы попасть в исходную картинку.
    pub scale: u32,
    /// Шум фона до обработки.
    pub noise: f32,
    /// Сколько пятен сора убрано.
    pub specks: usize,
}

pub fn prepare(img: &Image) -> Prepared {
    let mut gray = Gray::from_image(img);
    let mut page = None;
    let mut stretch_y = 1.0;
    if let Some(q) = crate::page::find_page(&gray) {
        if let Some(flat) = crate::page::rectify(&gray, &q) {
            stretch_y = crate::page::paper_stretch(flat.width as f32, flat.height as f32);
            gray = flat;
            page = Some(q);
        }
    }
    let noise = noise_level(&gray);
    if noise > NOISY {
        gray = median3(&gray);
    }
    gray = stretch(&gray);
    // Наклон и высота текста — в исходном разрешении (дёшево), потом
    // при мелком тексте увеличение, поворот и одна бинаризация.
    let mut ink = sauvola(&gray, Sauvola::for_size(gray.width, gray.height));
    let th = text_height(&label(&ink).comps);
    let found = skew::estimate(&ink);
    let mut changed = false;
    let mut scale = 1;
    if th > 0.0 && th < UPSCALE_BELOW {
        scale = 2;
        gray = upscale2(&gray);
        changed = true;
    }
    // Поворот — после увеличения: так буквы размываются меньше.
    let mut angle = 0.0;
    if found.angle.abs() >= MIN_SKEW && found.confidence > 1.2 {
        angle = found.angle;
        gray = rotate(&gray, -angle);
        changed = true;
    }
    if changed {
        ink = sauvola(&gray, Sauvola::for_size(gray.width, gray.height));
    }
    let specks = despeckle(&mut ink);
    Prepared {
        gray,
        ink,
        skew: angle,
        page,
        stretch_y,
        scale,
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
