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
    let w = src.width as usize;
    // Строки независимы — на всех ядрах.
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let rows_per = (src.height as usize).div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for (chunk, rows) in out.px.chunks_mut(rows_per * w).enumerate() {
            scope.spawn(move || {
                for (ry, row) in rows.chunks_mut(w).enumerate() {
                    let y = chunk * rows_per + ry;
                    let dy = y as f32 + 0.5 - cy;
                    for (x, px) in row.iter_mut().enumerate() {
                        // Обратное преобразование: откуда в исходнике взять пиксель.
                        let dx = x as f32 + 0.5 - cx;
                        let sx = c * dx + s * dy + cx - 0.5;
                        let sy = -s * dx + c * dy + cy - 0.5;
                        *px = sample(src, sx, sy);
                    }
                }
            });
        }
    });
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

/// Увеличить вдвое (билинейно, целочисленно: веса 3/4 и 1/4). Мелкий
/// текст после увеличения бинаризуется точнее: хвост запятой и засечки
/// не тонут в пикселе.
pub fn upscale2(src: &Gray) -> Gray {
    let (w, h) = (src.width as usize, src.height as usize);
    // По горизонтали: каждый пиксель даёт два, ближе к своему соседу.
    let mut wide = vec![0u16; 2 * w * h];
    for y in 0..h {
        let row = &src.px[y * w..(y + 1) * w];
        let out = &mut wide[y * 2 * w..(y + 1) * 2 * w];
        for x in 0..w {
            let c = row[x] as u16 * 3;
            let l = row[x.saturating_sub(1)] as u16;
            let r = row[(x + 1).min(w - 1)] as u16;
            out[2 * x] = c + l; // ×4
            out[2 * x + 1] = c + r;
        }
    }
    // По вертикали.
    let (ow, oh) = (2 * w, 2 * h);
    let mut out = Gray::white(ow as u32, oh as u32);
    for y in 0..h {
        let (up, down) = (y.saturating_sub(1), (y + 1).min(h - 1));
        let (c, u, d) = (
            &wide[y * ow..(y + 1) * ow],
            &wide[up * ow..(up + 1) * ow],
            &wide[down * ow..(down + 1) * ow],
        );
        for x in 0..ow {
            let cc = c[x] as u32 * 3;
            out.px[2 * y * ow + x] = ((cc + u[x] as u32 + 8) / 16) as u8;
            out.px[(2 * y + 1) * ow + x] = ((cc + d[x] as u32 + 8) / 16) as u8;
        }
    }
    out
}

impl Bitmap {
    /// Уменьшить в `k` раз: пиксель — чернила, если чернил больше
    /// половины в его квадрате `k`×`k` (для сравнения с исходной маской).
    pub fn downscale(&self, k: u32) -> Bitmap {
        let (w, h) = (self.width / k, self.height / k);
        let mut out = Bitmap::empty(w, h);
        for y in 0..h {
            for x in 0..w {
                let mut n = 0;
                for dy in 0..k {
                    for dx in 0..k {
                        n += self.px[((y * k + dy) * self.width + x * k + dx) as usize] as u32;
                    }
                }
                out.px[(y * w + x) as usize] = u8::from(n * 2 > k * k);
            }
        }
        out
    }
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
    fn upscale2_doubles_and_interpolates() {
        let mut g = Gray::white(4, 2);
        g.px[1] = 0; // чёрный пиксель (1, 0)
        let u = upscale2(&g);
        assert_eq!((u.width, u.height), (8, 4));
        // Над чёрным пикселем темнее всего, рядом — светлее, вдали — белое.
        assert!(u.get(2, 0) < 80 && u.get(3, 0) < 80);
        assert!(u.get(1, 0) > u.get(2, 0));
        assert_eq!(u.get(7, 3), 255);
        assert_eq!(Bitmap::threshold(&u, 128).downscale(2).px[1], 1);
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
