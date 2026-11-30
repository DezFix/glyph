//! PP-OCR через ONNX Runtime: поиск строк (DBNet) и распознавание (CTC).
//!
//! Файлы в папке моделей:
//! - `det.onnx` — модель поиска текста;
//! - `rec.onnx` — модель распознавания;
//! - `rec_dict.txt` — словарь символов (если его нет, берётся из
//!   метаданных `character` модели распознавания).

use std::path::Path;
use std::sync::Mutex;

use glyph_core::{Error, Rect, Result, Word};
use ort::session::Session;
use ort::value::Tensor;

use crate::{Image, Line, OcrEngine};

#[derive(Debug, Clone)]
pub struct PpOcrConfig {
    /// Длинная сторона страницы для поиска строк, пикселей. Меньше — быстрее.
    pub det_max_side: u32,
    pub det_thresh: f32,
    pub box_thresh: f32,
    pub unclip_ratio: f32,
    pub threads: usize,
}

impl Default for PpOcrConfig {
    fn default() -> Self {
        Self {
            det_max_side: 1600,
            det_thresh: 0.3,
            box_thresh: 0.5,
            unclip_ratio: 1.6,
            threads: 2,
        }
    }
}

pub struct PpOcr {
    _env: ort::environment::Environment,
    det: Mutex<Session>,
    rec: Mutex<Session>,
    dict: Vec<String>,
    cfg: PpOcrConfig,
}

fn oerr(e: impl std::fmt::Display) -> Error {
    Error::Other(format!("ONNX Runtime: {e}"))
}

impl PpOcr {
    /// `runtime` — путь к библиотеке ONNX Runtime (`onnxruntime.dll`).
    /// Если `None`, берётся `ORT_DYLIB_PATH` или библиотека рядом с программой.
    pub fn load(models: &Path, runtime: Option<&Path>, cfg: PpOcrConfig) -> Result<Self> {
        let env = match runtime {
            Some(p) => ort::init_from(p).map_err(oerr)?.build().map_err(oerr)?,
            None => ort::init().build().map_err(oerr)?,
        };
        let open = |name: &str| -> Result<Session> {
            let path = models.join(name);
            if !path.exists() {
                return Err(Error::Read {
                    path,
                    msg: "файл модели не найден".into(),
                });
            }
            Session::builder(&env)
                .map_err(oerr)?
                .with_intra_threads(cfg.threads)
                .map_err(oerr)?
                .commit_from_file(&path)
                .map_err(oerr)
        };
        let det = open("det.onnx")?;
        let rec = open("rec.onnx")?;

        let dict_path = models.join("rec_dict.txt");
        let dict_text = if dict_path.exists() {
            std::fs::read_to_string(&dict_path).map_err(|e| Error::Read {
                path: dict_path,
                msg: e.to_string(),
            })?
        } else {
            rec.metadata()
                .map_err(oerr)?
                .custom("character")
                .ok_or_else(|| {
                    Error::Other("нет словаря: положите rec_dict.txt рядом с моделью".into())
                })?
        };
        let mut dict: Vec<String> = dict_text
            .lines()
            .map(|s| s.trim_end_matches('\r').to_owned())
            .collect();
        dict.push(" ".into()); // PaddleOCR добавляет пробел последним классом
        Ok(Self {
            _env: env,
            det: Mutex::new(det),
            rec: Mutex::new(rec),
            dict,
            cfg,
        })
    }

    /// Найти рамки строк: (x, y, w, h) в пикселях исходной картинки.
    fn detect(&self, img: &Image) -> Result<Vec<(u32, u32, u32, u32)>> {
        let scale = (self.cfg.det_max_side as f32 / img.width.max(img.height) as f32).min(1.0);
        let round32 = |v: f32| ((v / 32.0).round() as u32).max(1) * 32;
        let (w, h) = (
            round32(img.width as f32 * scale),
            round32(img.height as f32 * scale),
        );
        let (sx, sy) = (img.width as f32 / w as f32, img.height as f32 / h as f32);

        let mean = [0.485f32, 0.456, 0.406];
        let std = [0.229f32, 0.224, 0.225];
        let plane = (w * h) as usize;
        let mut data = vec![0f32; 3 * plane];
        for y in 0..h {
            let oy = ((y as f32 + 0.5) * sy) as u32;
            for x in 0..w {
                let p = img.px(
                    (((x as f32 + 0.5) * sx) as u32).min(img.width - 1),
                    oy.min(img.height - 1),
                );
                let i = (y * w + x) as usize;
                for c in 0..3 {
                    data[c * plane + i] = (p[c] as f32 / 255.0 - mean[c]) / std[c];
                }
            }
        }
        let input =
            Tensor::from_array(([1usize, 3, h as usize, w as usize], data)).map_err(oerr)?;
        let mut det = self.det.lock().unwrap();
        let out = det.run(ort::inputs![input]).map_err(oerr)?;
        let (_, prob) = out[0].try_extract_tensor::<f32>().map_err(oerr)?;

        let boxes = db_boxes(prob, w as usize, h as usize, &self.cfg);
        Ok(boxes
            .into_iter()
            .filter_map(|(x0, y0, x1, y1)| {
                let x0 = (x0 * sx).max(0.0) as u32;
                let y0 = (y0 * sy).max(0.0) as u32;
                let x1 = ((x1 * sx) as u32).min(img.width);
                let y1 = ((y1 * sy) as u32).min(img.height);
                (x1 > x0 + 2 && y1 > y0 + 2).then(|| (x0, y0, x1 - x0, y1 - y0))
            })
            .collect())
    }

    /// Распознать одну вырезанную строку.
    fn read_line(&self, img: &Image, (bx, by, bw, bh): (u32, u32, u32, u32)) -> Result<Decoded> {
        const H: usize = 48;
        let w = ((bw as f32 * H as f32 / bh as f32).ceil() as usize).clamp(16, 3200);
        let plane = H * w;
        let mut data = vec![0f32; 3 * plane];
        let (sx, sy) = (bw as f32 / w as f32, bh as f32 / H as f32);
        for y in 0..H {
            let oy = (by + ((y as f32 + 0.5) * sy) as u32).min(img.height - 1);
            for x in 0..w {
                let ox = (bx + ((x as f32 + 0.5) * sx) as u32).min(img.width - 1);
                let p = img.px(ox, oy);
                // Модель ждёт BGR, нормализация в [-1, 1].
                for (c, v) in [p[2], p[1], p[0]].into_iter().enumerate() {
                    data[c * plane + y * w + x] = v as f32 / 127.5 - 1.0;
                }
            }
        }
        let input = Tensor::from_array(([1usize, 3, H, w], data)).map_err(oerr)?;
        let mut rec = self.rec.lock().unwrap();
        let out = rec.run(ort::inputs![input]).map_err(oerr)?;
        let (shape, probs) = out[0].try_extract_tensor::<f32>().map_err(oerr)?;
        let (steps, classes) = (shape[1] as usize, shape[2] as usize);
        Ok(ctc_decode(probs, steps, classes, &self.dict))
    }
}

impl OcrEngine for PpOcr {
    fn name(&self) -> &'static str {
        "pp-ocr"
    }

    fn lines(&self, page: &Image) -> Result<Vec<Line>> {
        let mut lines = Vec::new();
        for b in self.detect(page)? {
            let d = self.read_line(page, b)?;
            if !d.text.trim().is_empty() {
                let rect = Rect {
                    x: b.0 as f32,
                    y: b.1 as f32,
                    w: b.2 as f32,
                    h: b.3 as f32,
                };
                lines.push(Line {
                    words: d.words(rect),
                    text: d.text,
                    confidence: d.confidence,
                    x: rect.x,
                    y: rect.y,
                    w: rect.w,
                    h: rect.h,
                });
            }
        }
        Ok(lines)
    }
}

/// Результат CTC: текст и для каждого символа шаг модели и вероятность.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Decoded {
    pub text: String,
    pub confidence: f32,
    /// (символ, шаг, вероятность). Шаг — позиция по ширине строки.
    pub chars: Vec<(String, usize, f32)>,
    pub steps: usize,
}

impl Decoded {
    /// Разрезать строку на слова по пробелам. Рамка слова по горизонтали —
    /// от шага первого символа до шага последнего: модель читает строку
    /// слева направо, и шаги равномерно покрывают её ширину. Уверенность
    /// слова — худший из его символов, чтобы одна сомнительная буква
    /// попадала на проверку.
    pub fn words(&self, line: Rect) -> Vec<Word> {
        let step_w = line.w / self.steps.max(1) as f32;
        let mut out = Vec::new();
        let mut cur: Vec<&(String, usize, f32)> = Vec::new();
        let flush = |cur: &mut Vec<&(String, usize, f32)>, out: &mut Vec<Word>| {
            let (Some(first), Some(last)) = (cur.first(), cur.last()) else {
                return;
            };
            let x0 = line.x + first.1 as f32 * step_w;
            let x1 = line.x + (last.1 + 1) as f32 * step_w;
            out.push(Word {
                text: cur.iter().map(|c| c.0.as_str()).collect(),
                confidence: cur.iter().map(|c| c.2).fold(1.0, f32::min),
                bbox: Some(Rect {
                    x: x0,
                    y: line.y,
                    w: x1 - x0,
                    h: line.h,
                }),
            });
            cur.clear();
        };
        for c in &self.chars {
            if c.0.trim().is_empty() {
                flush(&mut cur, &mut out);
            } else {
                cur.push(c);
            }
        }
        flush(&mut cur, &mut out);
        out
    }
}

/// CTC: самый вероятный класс на каждом шаге, повторы и «пусто» (0) схлопываются.
pub(crate) fn ctc_decode(probs: &[f32], steps: usize, classes: usize, dict: &[String]) -> Decoded {
    let mut chars = Vec::new();
    let mut prev = 0usize;
    for t in 0..steps {
        let row = &probs[t * classes..(t + 1) * classes];
        let (idx, p) = row
            .iter()
            .enumerate()
            .fold((0, f32::MIN), |m, (i, &v)| if v > m.1 { (i, v) } else { m });
        if idx != 0 && idx != prev {
            if let Some(ch) = dict.get(idx - 1) {
                chars.push((ch.clone(), t, p));
            }
        }
        prev = idx;
    }
    let confidence = if chars.is_empty() {
        0.0
    } else {
        chars.iter().map(|c| c.2).sum::<f32>() / chars.len() as f32
    };
    Decoded {
        text: chars.iter().map(|c| c.0.as_str()).collect(),
        confidence,
        chars,
        steps,
    }
}

/// Постобработка DBNet: порог → связные области → рамки с «расширением» (unclip).
/// Рамки в координатах карты (w × h).
pub(crate) fn db_boxes(
    prob: &[f32],
    w: usize,
    h: usize,
    cfg: &PpOcrConfig,
) -> Vec<(f32, f32, f32, f32)> {
    let mut seen = vec![false; w * h];
    let mut out = Vec::new();
    let mut stack = Vec::new();
    for start in 0..w * h {
        if seen[start] || prob[start] <= cfg.det_thresh {
            continue;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
        let (mut sum, mut n) = (0f32, 0usize);
        seen[start] = true;
        stack.push(start);
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            x0 = x0.min(x);
            x1 = x1.max(x);
            y0 = y0.min(y);
            y1 = y1.max(y);
            sum += prob[i];
            n += 1;
            let mut push = |j: usize| {
                if !seen[j] && prob[j] > cfg.det_thresh {
                    seen[j] = true;
                    stack.push(j);
                }
            };
            if x > 0 {
                push(i - 1);
            }
            if x + 1 < w {
                push(i + 1);
            }
            if y > 0 {
                push(i - w);
            }
            if y + 1 < h {
                push(i + w);
            }
        }
        let (bw, bh) = ((x1 - x0 + 1) as f32, (y1 - y0 + 1) as f32);
        if bw.min(bh) < 3.0 || sum / (n as f32) < cfg.box_thresh {
            continue;
        }
        let d = bw * bh * cfg.unclip_ratio / (2.0 * (bw + bh));
        out.push((
            x0 as f32 - d,
            y0 as f32 - d,
            x1 as f32 + 1.0 + d,
            y1 as f32 + 1.0 + d,
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctc_collapses_repeats_and_blanks() {
        let dict: Vec<String> = ["a", "b"].iter().map(|s| s.to_string()).collect();
        // шаги: a a _ a b
        let p = [
            0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0,
        ];
        assert_eq!(ctc_decode(&p, 5, 3, &dict).text, "aab");
    }

    #[test]
    fn word_boxes_from_ctc_steps() {
        // 10 шагов на строку шириной 100 px: «ab» на шагах 1–2, пробел на 4, «c» на 7.
        let dict: Vec<String> = ["a", "b", "c", " "].iter().map(|s| s.to_string()).collect();
        let classes = 5;
        let mut p = vec![0f32; 10 * classes];
        let mut set = |t: usize, cls: usize, v: f32| p[t * classes + cls] = v;
        for t in 0..10 {
            set(t, 0, 0.5);
        }
        set(1, 1, 0.9);
        set(2, 2, 0.6);
        set(4, 4, 0.9);
        set(7, 3, 0.95);
        let d = ctc_decode(&p, 10, classes, &dict);
        assert_eq!(d.text, "ab c");
        let line = Rect {
            x: 200.0,
            y: 50.0,
            w: 100.0,
            h: 20.0,
        };
        let w = d.words(line);
        assert_eq!(w.len(), 2);
        assert_eq!(w[0].text, "ab");
        assert_eq!(w[0].confidence, 0.6);
        let r = w[0].bbox.unwrap();
        assert_eq!((r.x, r.w, r.y, r.h), (210.0, 20.0, 50.0, 20.0));
        let r = w[1].bbox.unwrap();
        assert_eq!((r.x, r.w), (270.0, 10.0));
    }

    #[test]
    fn finds_one_box() {
        let (w, h) = (20, 10);
        let mut p = vec![0f32; w * h];
        for y in 3..7 {
            for x in 2..15 {
                p[y * w + x] = 0.9;
            }
        }
        let b = db_boxes(&p, w, h, &PpOcrConfig::default());
        assert_eq!(b.len(), 1);
        assert!(b[0].0 < 2.0 && b[0].2 > 15.0);
    }
}
