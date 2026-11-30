//! Растры движка: полутоновая картинка [`Gray`] и двоичная [`Bitmap`]
//! (1 — чернила, 0 — фон), плюс простые операции над ними.

use glyph_core::Image;

/// Полутоновая картинка: 0 — чёрный, 255 — белый, строки подряд.
#[derive(Clone, PartialEq)]
pub struct Gray {
    pub width: u32,
    pub height: u32,
    pub px: Vec<u8>,
}

impl Gray {
    pub fn white(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            px: vec![255; (width * height) as usize],
        }
    }

    /// Яркость по формуле ITU-R BT.601.
    pub fn from_image(img: &Image) -> Self {
        let px = img
            .rgb
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| ((p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000) as u8)
            .collect();
        Self {
            width: img.width,
            height: img.height,
            px,
        }
    }

    pub fn get(&self, x: u32, y: u32) -> u8 {
        self.px[(y * self.width + x) as usize]
    }

    /// RGB-картинка для движка распознавания.
    pub fn to_image(&self) -> Image {
        Image {
            width: self.width,
            height: self.height,
            rgb: self.px.iter().flat_map(|&v| [v, v, v]).collect(),
        }
    }

    pub fn save_png(&self, path: &std::path::Path) -> std::io::Result<()> {
        image::GrayImage::from_raw(self.width, self.height, self.px.clone())
            .expect("размер совпадает")
            .save(path)
            .map_err(std::io::Error::other)
    }
}

impl std::fmt::Debug for Gray {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Gray({}×{})", self.width, self.height)
    }
}

/// Двоичная картинка: 1 — чернила, 0 — фон.
#[derive(Clone, PartialEq)]
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub px: Vec<u8>,
}

impl Bitmap {
    pub fn empty(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            px: vec![0; (width * height) as usize],
        }
    }

    pub fn get(&self, x: u32, y: u32) -> bool {
        self.px[(y * self.width + x) as usize] != 0
    }

    pub fn ink(&self) -> usize {
        self.px.iter().filter(|&&v| v != 0).count()
    }

    /// Чернила — по порогу яркости (темнее `t` — чернила).
    pub fn threshold(g: &Gray, t: u8) -> Self {
        Self {
            width: g.width,
            height: g.height,
            px: g.px.iter().map(|&v| u8::from(v < t)).collect(),
        }
    }

    /// Для просмотра: чернила чёрные, фон белый.
    pub fn to_gray(&self) -> Gray {
        Gray {
            width: self.width,
            height: self.height,
            px: self
                .px
                .iter()
                .map(|&v| if v != 0 { 0 } else { 255 })
                .collect(),
        }
    }
}

impl std::fmt::Debug for Bitmap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Bitmap({}×{}, чернил {})",
            self.width,
            self.height,
            self.ink()
        )
    }
}

/// Повернуть на `deg` градусов вокруг центра (билинейно, поля белые).
/// Положительный угол поворачивает содержимое по часовой стрелке
/// (ось y направлена вниз). `rotate(rotate(g, a), -a)` ≈ `g`.
pub fn rotate(src: &Gray, deg: f32) -> Gray {
    let (s, c) = deg.to_radians().sin_cos();
    let (cx, cy) = (src.width as f32 / 2.0, src.height as f32 / 2.0);
    let mut out = Gray::white(src.width, src.height);
    for y in 0..src.height {
        let dy = y as f32 + 0.5 - cy;
        for x in 0..src.width {
            // Обратное преобразование: откуда в исходнике взять пиксель.
            let dx = x as f32 + 0.5 - cx;
            let sx = c * dx + s * dy + cx - 0.5;
            let sy = -s * dx + c * dy + cy - 0.5;
            out.px[(y * src.width + x) as usize] = sample(src, sx, sy);
        }
    }
    out
}

fn sample(src: &Gray, x: f32, y: f32) -> u8 {
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let at = |xi: f32, yi: f32| -> f32 {
        if xi < 0.0 || yi < 0.0 || xi >= src.width as f32 || yi >= src.height as f32 {
            255.0
        } else {
            src.get(xi as u32, yi as u32) as f32
        }
    };
    let top = at(x0, y0) * (1.0 - fx) + at(x0 + 1.0, y0) * fx;
    let bot = at(x0, y0 + 1.0) * (1.0 - fx) + at(x0 + 1.0, y0 + 1.0) * fx;
    (top * (1.0 - fy) + bot * fy).round() as u8
}

/// Медианный фильтр 3×3: убирает точечный шум, не размывая края букв.
pub fn median3(src: &Gray) -> Gray {
    let (w, h) = (src.width as i64, src.height as i64);
    let mut out = src.clone();
    let mut win = [0u8; 9];
    for y in 0..h {
        for x in 0..w {
            let mut k = 0;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (sx, sy) = ((x + dx).clamp(0, w - 1), (y + dy).clamp(0, h - 1));
                    win[k] = src.px[(sy * w + sx) as usize];
                    k += 1;
                }
            }
            win.sort_unstable();
            out.px[(y * w + x) as usize] = win[4];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotate_direction_and_roundtrip() {
        // Чёрная точка правее центра; поворот на 90° по часовой опускает её вниз.
        let mut g = Gray::white(21, 21);
        g.px[10 * 21 + 16] = 0;
        let r = rotate(&g, 90.0);
        let (i, _) = r.px.iter().enumerate().min_by_key(|(_, v)| **v).unwrap();
        assert_eq!((i % 21, i / 21), (10, 16));
        let back = rotate(&r, -90.0);
        assert!(back.get(16, 10) < 50);
    }

    #[test]
    fn median_removes_lonely_dots() {
        let mut g = Gray::white(9, 9);
        g.px[4 * 9 + 4] = 0;
        assert_eq!(median3(&g).get(4, 4), 255);
    }

    #[test]
    fn gray_from_rgb() {
        let img = Image {
            width: 2,
            height: 1,
            rgb: vec![255, 255, 255, 255, 0, 0],
        };
        let g = Gray::from_image(&img);
        assert_eq!(g.px, vec![255, 76]);
    }
}
