//! Порча страницы, как у сканера или телефона. Всё детерминировано:
//! одинаковый `seed` даёт одинаковую картинку.

use crate::Gray;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Degrade {
    /// Наклон листа, градусы (положительный — по часовой стрелке).
    pub skew_deg: f32,
    /// Размытие (сигма гауссова ядра, пиксели).
    pub blur: f32,
    /// Неравномерное освещение: насколько темнеет правый нижний угол (0–1).
    pub shadow: f32,
    /// Шум (стандартное отклонение яркости, 0–255).
    pub noise: f32,
    /// Доля случайных чёрных и белых точек (0–1).
    pub speckle: f32,
    /// Контраст печати: 1 — как есть, 0.3 — бледный тонер (0 считается за 1).
    pub contrast: f32,
    /// Чёрно-белый скан: всё темнее порога становится чёрным.
    pub threshold: Option<u8>,
    /// Снимок листа на столе: поле фона вокруг листа (доля размера листа,
    /// 0 — без фона).
    pub margin: f32,
    /// Яркость фона (стол) при `margin > 0`.
    pub background: u8,
    /// Перспектива: углы листа сдвинуты случайно до этой доли его размера.
    pub perspective: f32,
    pub seed: u64,
}

/// Генератор случайных чисел SplitMix64: маленький и воспроизводимый.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// Равномерно в [0, 1).
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
    /// Нормальное распределение (Бокс — Мюллер).
    fn normal(&mut self) -> f32 {
        let u = self.unit().max(1e-7);
        let v = self.unit();
        (-2.0 * u.ln()).sqrt() * (std::f32::consts::TAU * v).cos()
    }
}

pub fn degrade(src: &Gray, d: &Degrade) -> Gray {
    let mut img = src.clone();
    if d.skew_deg != 0.0 {
        img = glyph_ocr::raster::rotate(&img, d.skew_deg);
    }
    let mut rng = Rng(d.seed);
    if d.margin > 0.0 {
        img = photograph(&img, d, &mut rng);
    }
    if d.blur > 0.0 {
        img = blur(&img, d.blur);
    }
    let (w, h) = (img.width as f32, img.height as f32);
    for y in 0..img.height {
        for x in 0..img.width {
            let i = (y * img.width + x) as usize;
            let mut v = img.px[i] as f32;
            if d.contrast > 0.0 && d.contrast != 1.0 {
                v = 255.0 - (255.0 - v) * d.contrast;
            }
            if d.shadow > 0.0 {
                let k = (x as f32 / w + y as f32 / h) / 2.0;
                v *= 1.0 - d.shadow * k;
            }
            if d.noise > 0.0 {
                v += rng.normal() * d.noise;
            }
            if d.speckle > 0.0 {
                let r = rng.unit();
                if r < d.speckle / 2.0 {
                    v = 0.0;
                } else if r < d.speckle {
                    v = 255.0;
                }
            }
            if let Some(t) = d.threshold {
                v = if v < t as f32 { 0.0 } else { 255.0 };
            }
            img.px[i] = v.round().clamp(0.0, 255.0) as u8;
        }
    }
    img
}

/// Положить лист на стол и снять с перспективой: холст больше листа на
/// `margin` с каждой стороны, углы листа сдвинуты до `perspective`.
fn photograph(page: &Gray, d: &Degrade, rng: &mut Rng) -> Gray {
    use glyph_ocr::page::{homography, warp, Quad};
    let (w, h) = (page.width as f32, page.height as f32);
    let (mx, my) = (w * d.margin, h * d.margin);
    let (cw, ch) = ((w + 2.0 * mx) as u32, (h + 2.0 * my) as u32);
    let mut jitter = |v: f32| (rng.unit() * 2.0 - 1.0) * d.perspective * v;
    let corners: Quad = [
        (mx + jitter(w), my + jitter(h)),
        (mx + w + jitter(w), my + jitter(h)),
        (mx + w + jitter(w), my + h + jitter(h)),
        (mx + jitter(w), my + h + jitter(h)),
    ];
    let rect: Quad = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)];
    let to_page = homography(&corners, &rect).expect("углы листа не вырождены");
    let mut out = warp(page, &to_page, cw, ch, d.background);
    // Фактура стола: крупные пятна, чтобы фон не был ровным.
    for y in 0..ch {
        for x in 0..cw {
            let i = (y * cw + x) as usize;
            let (sx, sy) = glyph_ocr::page::apply(&to_page, x as f64 + 0.5, y as f64 + 0.5);
            let outside = sx < 0.0 || sy < 0.0 || sx > w as f64 || sy > h as f64;
            if outside {
                let t = ((x as f32 / 37.0).sin() * (y as f32 / 23.0).cos() * 12.0) as i32;
                out.px[i] = (d.background as i32 + t).clamp(0, 255) as u8;
            }
        }
    }
    out
}

/// Гауссово размытие: два прохода одномерным ядром.
fn blur(src: &Gray, sigma: f32) -> Gray {
    let r = (sigma * 3.0).ceil() as i64;
    let kernel: Vec<f32> = (-r..=r)
        .map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp())
        .collect();
    let sum: f32 = kernel.iter().sum();
    let kernel: Vec<f32> = kernel.iter().map(|k| k / sum).collect();
    let (w, h) = (src.width as i64, src.height as i64);
    let pass = |img: &Gray, horizontal: bool| -> Gray {
        let mut out = Gray::white(img.width, img.height);
        for y in 0..h {
            for x in 0..w {
                let mut acc = 0.0;
                for (k, wgt) in kernel.iter().enumerate() {
                    let o = k as i64 - r;
                    let (sx, sy) = if horizontal {
                        ((x + o).clamp(0, w - 1), y)
                    } else {
                        (x, (y + o).clamp(0, h - 1))
                    };
                    acc += img.get(sx as u32, sy as u32) as f32 * wgt;
                }
                out.px[(y * w + x) as usize] = acc.round() as u8;
            }
        }
        out
    };
    pass(&pass(src, true), false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar() -> Gray {
        // Белая картинка 100×100 с чёрной горизонтальной полосой посередине.
        let mut g = Gray::white(100, 100);
        for y in 48..52 {
            for x in 10..90 {
                g.px[y * 100 + x] = 0;
            }
        }
        g
    }

    #[test]
    fn deterministic_and_changes_image() {
        let d = Degrade {
            noise: 20.0,
            speckle: 0.01,
            seed: 7,
            ..Default::default()
        };
        let a = degrade(&bar(), &d);
        assert_eq!(a, degrade(&bar(), &d));
        assert_ne!(a, bar());
        assert_ne!(a, degrade(&bar(), &Degrade { seed: 8, ..d }));
    }

    #[test]
    fn skew_tilts_the_bar() {
        let g = degrade(
            &bar(),
            &Degrade {
                skew_deg: 10.0,
                ..Default::default()
            },
        );
        // Левый и правый концы полосы теперь на разной высоте.
        let row_of = |x: u32| (0..100).find(|&y| g.get(x, y) < 128);
        let (l, r) = (row_of(15).unwrap(), row_of(85).unwrap());
        assert!(l.abs_diff(r) >= 8, "{l} {r}");
    }

    #[test]
    fn blur_softens_edges_and_threshold_binarizes() {
        let b = degrade(
            &bar(),
            &Degrade {
                blur: 2.0,
                ..Default::default()
            },
        );
        assert!(b.get(50, 46) > 0 && b.get(50, 46) < 255);
        let t = degrade(
            &b,
            &Degrade {
                threshold: Some(128),
                ..Default::default()
            },
        );
        assert!(t.px.iter().all(|&v| v == 0 || v == 255));
    }
}
