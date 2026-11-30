//! Общий PDF-слой. Сейчас: чтение текстового слоя через `lopdf`.
//! Дальше: рендер страниц в картинки (PDFium) для OCR и запись PDF
//! для модулей «Страницы», «Сжатие», «Аннотации».

use std::path::Path;

use glyph_core::{Block, Document, Error, Page, Progress, Result, Source};
use lopdf::Object;

/// Открыть PDF и прочитать текстовый слой каждой страницы.
/// Страницы без текста (сканы) возвращаются пустыми: их заполнит OCR.
pub fn read(path: &Path, progress: &mut dyn Progress) -> Result<Document> {
    let pdf = lopdf::Document::load(path).map_err(|e| Error::Read {
        path: path.to_owned(),
        msg: e.to_string(),
    })?;
    let pages = pdf.get_pages();
    let total = pages.len();
    let mut doc = Document {
        source: Some(path.to_owned()),
        pages: Vec::with_capacity(total),
    };

    for (i, (&number, &id)) in pages.iter().enumerate() {
        progress.step(i, total, "чтение текстового слоя");
        let (width, height) = media_box(&pdf, id).unwrap_or((595.0, 842.0));
        let text = pdf.extract_text(&[number]).unwrap_or_default();
        doc.pages.push(Page {
            number: number as usize,
            width,
            height,
            blocks: paragraphs(&text)
                .into_iter()
                .map(|p| Block::paragraph(&p, Source::TextLayer))
                .collect(),
        });
    }
    progress.step(total, total, "готово");
    Ok(doc)
}

/// Разбить извлечённый текст на абзацы: пустая строка — граница абзаца,
/// перенос слова через дефис склеивается.
pub fn paragraphs(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            continue;
        }
        if cur.ends_with('-') && line.chars().next().is_some_and(char::is_lowercase) {
            cur.pop();
        } else if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(line);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn media_box(pdf: &lopdf::Document, page: lopdf::ObjectId) -> Option<(f32, f32)> {
    let mut dict = pdf.get_dictionary(page).ok()?;
    // MediaBox может наследоваться от родительского узла Pages.
    loop {
        if let Ok(Object::Array(a)) = dict.get(b"MediaBox") {
            let n: Vec<f32> = a.iter().filter_map(|o| o.as_float().ok()).collect();
            if n.len() == 4 {
                return Some((n[2] - n[0], n[3] - n[1]));
            }
        }
        let parent = dict.get(b"Parent").ok()?.as_reference().ok()?;
        dict = pdf.get_dictionary(parent).ok()?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_lines_and_hyphens() {
        let p = paragraphs("Первая стро-\nка абзаца\nи ещё\n\n  Второй  \n");
        assert_eq!(p, vec!["Первая строка абзаца и ещё", "Второй"]);
    }
}
