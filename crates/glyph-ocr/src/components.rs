//! Связные области чернил (8-связность): каждая буква, точка над «і»
//! или пятнышко сора — отдельная область. На них держится и чистка
//! мусора, и дальше разрезание на строки и буквы.

use crate::raster::Bitmap;

/// Область: рамка (включительно) и число пикселей.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Comp {
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
    pub area: u32,
}

impl Comp {
    pub fn width(&self) -> u32 {
        self.x1 - self.x0 + 1
    }
    pub fn height(&self) -> u32 {
        self.y1 - self.y0 + 1
    }
}

/// Разметка: номер области у каждого пикселя (0 — фон, иначе индекс + 1).
pub struct Labels {
    pub width: u32,
    pub labels: Vec<u32>,
    pub comps: Vec<Comp>,
}

impl std::fmt::Debug for Labels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Labels({} областей)", self.comps.len())
    }
}

fn find(parent: &mut [u32], mut a: u32) -> u32 {
    while parent[a as usize] != a {
        parent[a as usize] = parent[parent[a as usize] as usize];
        a = parent[a as usize];
    }
    a
}

/// Двухпроходная разметка с объединением классов эквивалентности.
pub fn label(b: &Bitmap) -> Labels {
    let (w, h) = (b.width as usize, b.height as usize);
    let mut lab = vec![0u32; w * h];
    let mut parent: Vec<u32> = vec![0];
    for y in 0..h {
        for x in 0..w {
            if b.px[y * w + x] == 0 {
                continue;
            }
            // Уже размеченные соседи: слева, и три сверху.
            let mut best = 0u32;
            let mut neigh = [0u32; 4];
            if x > 0 {
                neigh[0] = lab[y * w + x - 1];
            }
            if y > 0 {
                let up = (y - 1) * w;
                if x > 0 {
                    neigh[1] = lab[up + x - 1];
                }
                neigh[2] = lab[up + x];
                if x + 1 < w {
                    neigh[3] = lab[up + x + 1];
                }
            }
            for &n in &neigh {
                if n != 0 {
                    let r = find(&mut parent, n);
                    if best == 0 {
                        best = r;
                    } else if r != best {
                        let (lo, hi) = (best.min(r), best.max(r));
                        parent[hi as usize] = lo;
                        best = lo;
                    }
                }
            }
            if best == 0 {
                best = parent.len() as u32;
                parent.push(best);
            }
            lab[y * w + x] = best;
        }
    }
    // Второй проход: корни → плотные номера, рамки и площади.
    let mut dense = vec![0u32; parent.len()];
    let mut comps: Vec<Comp> = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let l = lab[y * w + x];
            if l == 0 {
                continue;
            }
            let r = find(&mut parent, l) as usize;
            if dense[r] == 0 {
                comps.push(Comp {
                    x0: x as u32,
                    y0: y as u32,
                    x1: x as u32,
                    y1: y as u32,
                    area: 0,
                });
                dense[r] = comps.len() as u32;
            }
            let id = dense[r];
            lab[y * w + x] = id;
            let c = &mut comps[id as usize - 1];
            c.x0 = c.x0.min(x as u32);
            c.x1 = c.x1.max(x as u32);
            c.y1 = c.y1.max(y as u32);
            c.area += 1;
        }
    }
    Labels {
        width: b.width,
        labels: lab,
        comps,
    }
}

/// Типичная высота буквы: медиана высот областей среднего размера.
/// Сор и линии таблиц в медиану почти не влияют.
pub fn text_height(comps: &[Comp]) -> f32 {
    let mut hs: Vec<u32> = comps
        .iter()
        .filter(|c| c.area >= 8 && c.height() >= 4 && c.width() < 40 * c.height())
        .map(Comp::height)
        .collect();
    if hs.is_empty() {
        return 0.0;
    }
    let mid = hs.len() / 2;
    *hs.select_nth_unstable(mid).1 as f32
}

/// Убрать сор: совсем мелкие пятна всегда, чуть крупнее — если рядом
/// нет других чернил (точка в конце фразы и точка над «і» стоят рядом
/// с буквой и остаются). Возвращает число убранных областей.
pub fn despeckle(b: &mut Bitmap) -> usize {
    let l = label(b);
    let th = text_height(&l.comps);
    if th == 0.0 {
        return 0;
    }
    let tiny = ((th * 0.1).powi(2)).max(2.0) as u32;
    let small = tiny * 4;
    let reach = (th * 0.6).ceil() as i64;
    let (w, h) = (b.width as i64, b.height as i64);
    let mut removed = 0;
    for (i, c) in l.comps.iter().enumerate() {
        let id = i as u32 + 1;
        let drop = if c.area < tiny {
            true
        } else if c.area < small {
            // Есть ли чужие чернила поблизости?
            let (x0, y0) = ((c.x0 as i64 - reach).max(0), (c.y0 as i64 - reach).max(0));
            let (x1, y1) = (
                (c.x1 as i64 + reach).min(w - 1),
                (c.y1 as i64 + reach).min(h - 1),
            );
            let mut lonely = true;
            'scan: for y in y0..=y1 {
                for x in x0..=x1 {
                    let v = l.labels[(y * w + x) as usize];
                    if v != 0 && v != id && l.comps[v as usize - 1].area >= small {
                        lonely = false;
                        break 'scan;
                    }
                }
            }
            lonely
        } else {
            false
        };
        if drop {
            removed += 1;
            for y in c.y0..=c.y1 {
                for x in c.x0..=c.x1 {
                    let k = (y * b.width + x) as usize;
                    if l.labels[k] == id {
                        b.px[k] = 0;
                    }
                }
            }
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bitmap(rows: &[&str]) -> Bitmap {
        let w = rows[0].len() as u32;
        let mut b = Bitmap::empty(w, rows.len() as u32);
        for (y, r) in rows.iter().enumerate() {
            for (x, ch) in r.bytes().enumerate() {
                b.px[y * w as usize + x] = u8::from(ch == b'#');
            }
        }
        b
    }

    #[test]
    fn labels_with_diagonal_and_u_shape() {
        let b = bitmap(&[
            "#...#..#", //
            ".#..#...", //
            "..#.#...", //
            "....###.", //
        ]);
        let l = label(&b);
        // Диагональ слева, «U» — одна область (сливается снизу), точка справа.
        assert_eq!(l.comps.len(), 3);
        let areas: Vec<u32> = l.comps.iter().map(|c| c.area).collect();
        assert_eq!(areas, vec![3, 6, 1]);
        assert_eq!(
            l.comps[1],
            Comp {
                x0: 4,
                y0: 0,
                x1: 6,
                y1: 3,
                area: 6
            }
        );
    }

    #[test]
    fn despeckle_keeps_dots_near_letters() {
        // Буквы 12 px высотой: столбики; точка 1×1 рядом с буквой остаётся
        // (она не мельче порога), одиночная пылинка вдали — убирается.
        let mut b = Bitmap::empty(120, 40);
        for k in 0..6 {
            for y in 10..22 {
                for x in (10 + k * 8)..(13 + k * 8) {
                    b.px[y * 120 + x] = 1;
                }
            }
        }
        // точка после «слова»: 2×2 вплотную
        for (x, y) in [(60, 20), (61, 20), (60, 21), (61, 21)] {
            b.px[y * 120 + x] = 1;
        }
        // пылинка 2×2 далеко
        for (x, y) in [(110, 35), (111, 35), (110, 36), (111, 36)] {
            b.px[y * 120 + x] = 1;
        }
        let removed = despeckle(&mut b);
        assert_eq!(removed, 1);
        assert!(b.get(60, 20));
        assert!(!b.get(110, 35));
    }
}
