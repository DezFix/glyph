//! Сборка строк в абзацы. Пока одна колонка: строки по вертикали,
//! новый абзац при большом промежутке или красной строке.

use glyph_core::{Block, BlockKind, Rect, Source, Word};

use crate::Line;

pub fn blocks_from_lines(mut lines: Vec<Line>) -> Vec<Block> {
    lines.retain(|l| !l.text.trim().is_empty());
    if lines.is_empty() {
        return Vec::new();
    }
    // 1. Склеить фрагменты одной строки (детектор иногда режет строку на куски).
    lines.sort_by(|a, b| (a.y + a.h / 2.0).total_cmp(&(b.y + b.h / 2.0)));
    let mut rows: Vec<Vec<Line>> = Vec::new();
    for l in lines {
        let cy = l.y + l.h / 2.0;
        match rows.last_mut() {
            Some(row) if (cy - (row[0].y + row[0].h / 2.0)).abs() < row[0].h.min(l.h) * 0.5 => {
                row.push(l)
            }
            _ => rows.push(vec![l]),
        }
    }
    let rows: Vec<Line> = rows.into_iter().map(merge_row).collect();

    // 2. Абзацы.
    let mut heights: Vec<f32> = rows.iter().map(|r| r.h).collect();
    heights.sort_by(f32::total_cmp);
    let line_h = heights[heights.len() / 2];
    let left = rows.iter().map(|r| r.x).fold(f32::INFINITY, f32::min);

    let mut blocks: Vec<Vec<Line>> = Vec::new();
    for (i, r) in rows.iter().enumerate() {
        let new_par = match i {
            0 => true,
            _ => {
                let prev = &rows[i - 1];
                let gap = r.y - (prev.y + prev.h);
                let indent = r.x - left > line_h * 1.2;
                let short_prev =
                    prev.x + prev.w < rows.iter().map(|q| q.x + q.w).fold(0.0, f32::max) * 0.8;
                gap > line_h * 0.9
                    || (indent && short_prev)
                    || (r.h > line_h * 1.4) != (prev.h > line_h * 1.4)
            }
        };
        if new_par {
            blocks.push(Vec::new());
        }
        blocks.last_mut().unwrap().push(r.clone());
    }

    blocks
        .into_iter()
        .map(|ls| {
            let tall = ls.iter().all(|l| l.h > line_h * 1.4);
            let words: Vec<Word> = ls.iter().flat_map(Line::words).collect();
            // Перенос со знаком дефиса: «стро-» + «ка» → «строка».
            let mut merged: Vec<Word> = Vec::new();
            for w in words {
                if let Some(prev) = merged.last_mut() {
                    if prev.text.ends_with('-')
                        && prev.text.chars().count() > 2
                        && w.text.chars().next().is_some_and(char::is_lowercase)
                    {
                        prev.text.pop();
                        prev.text.push_str(&w.text);
                        prev.confidence = prev.confidence.min(w.confidence);
                        continue;
                    }
                }
                merged.push(w);
            }
            let x0 = ls.iter().map(|l| l.x).fold(f32::INFINITY, f32::min);
            let y0 = ls[0].y;
            let x1 = ls.iter().map(|l| l.x + l.w).fold(0.0, f32::max);
            let y1 = ls.last().map(|l| l.y + l.h).unwrap_or(y0);
            Block {
                kind: if tall && ls.len() <= 2 {
                    BlockKind::Heading
                } else {
                    BlockKind::Paragraph
                },
                words: merged,
                bbox: Some(Rect {
                    x: x0,
                    y: y0,
                    w: x1 - x0,
                    h: y1 - y0,
                }),
                source: Source::Ocr,
            }
        })
        .collect()
}

fn merge_row(mut row: Vec<Line>) -> Line {
    row.sort_by(|a, b| a.x.total_cmp(&b.x));
    let x0 = row.iter().map(|l| l.x).fold(f32::INFINITY, f32::min);
    let y0 = row.iter().map(|l| l.y).fold(f32::INFINITY, f32::min);
    let x1 = row.iter().map(|l| l.x + l.w).fold(0.0, f32::max);
    let y1 = row.iter().map(|l| l.y + l.h).fold(0.0, f32::max);
    let n = row.len() as f32;
    let words = row.iter().flat_map(Line::words).collect();
    Line {
        words,
        text: row
            .iter()
            .map(|l| l.text.trim())
            .collect::<Vec<_>>()
            .join(" "),
        confidence: row.iter().map(|l| l.confidence).sum::<f32>() / n,
        x: x0,
        y: y0,
        w: x1 - x0,
        h: y1 - y0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(t: &str, x: f32, y: f32, w: f32) -> Line {
        Line {
            text: t.into(),
            confidence: 0.9,
            x,
            y,
            w,
            h: 20.0,
            words: vec![],
        }
    }

    #[test]
    fn paragraphs_and_hyphens() {
        let b = blocks_from_lines(vec![
            l("стро-", 120.0, 12.0, 80.0),
            l("Первая", 10.0, 10.0, 100.0),
            l("ка абзаца.", 10.0, 36.0, 150.0),
            l("Новый абзац", 10.0, 90.0, 300.0),
        ]);
        assert_eq!(b.len(), 2);
        assert_eq!(b[0].text(), "Первая строка абзаца.");
        assert_eq!(b[1].text(), "Новый абзац");
        // Рамки слов на месте; у перенесённого слова — рамка первой части.
        let w = &b[0].words;
        assert!(w.iter().all(|w| w.bbox.is_some()));
        assert_eq!(w[1].text, "строка");
        assert_eq!(w[1].bbox.unwrap().x, 120.0);
        assert_eq!(b[1].words[1].bbox.unwrap().y, 90.0);
    }
}
