//! Общий PDF-слой: текстовый слой и картинки сканов через `lopdf`,
//! рендер страниц через PDFium ([`render`]). Дальше — запись PDF
//! для модулей «Страницы», «Сжатие», «Аннотации».

pub mod render;

use std::path::Path;

pub use render::PdfiumDoc;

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
            image: None,
            // Страница PDF меряется в пунктах.
            pt_per_unit: Some(1.0),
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

/// Картинка скана со страницы: самая большая встроенная картинка.
/// Работает для типичных сканов (JPEG и несжатые/Flate растры).
/// CCITT и JBIG2 пока не поддерживаются — для них понадобится рендер PDFium.
pub fn page_scan(path: &Path, page_number: usize) -> Result<Option<image::DynamicImage>> {
    let pdf = lopdf::Document::load(path).map_err(|e| Error::Read {
        path: path.to_owned(),
        msg: e.to_string(),
    })?;
    let Some(&id) = pdf.get_pages().get(&(page_number as u32)) else {
        return Ok(None);
    };
    let mut images = pdf.get_page_images(id).unwrap_or_default();
    images.sort_by_key(|i| std::cmp::Reverse(i.width * i.height));
    for img in images {
        if let Some(d) = decode(&pdf, &img) {
            return Ok(Some(d));
        }
    }
    Ok(None)
}

fn decode(pdf: &lopdf::Document, img: &lopdf::xobject::PdfImage) -> Option<image::DynamicImage> {
    let filters = img.filters.clone().unwrap_or_default();
    if filters.iter().any(|f| f == "DCTDecode") {
        return image::load_from_memory_with_format(img.content, image::ImageFormat::Jpeg).ok();
    }
    if filters.iter().any(|f| f != "FlateDecode") {
        return None; // CCITTFaxDecode, JBIG2Decode, JPXDecode...
    }
    let stream = pdf.get_object(img.id).ok()?.as_stream().ok()?;
    let raw = if filters.is_empty() {
        stream.content.clone()
    } else {
        stream.decompressed_content().ok()?
    };
    let (w, h) = (img.width as u32, img.height as u32);
    let bpc = img.bits_per_component.unwrap_or(8);
    let px = (w * h) as usize;
    match bpc {
        8 if raw.len() >= px * 3 => {
            image::RgbImage::from_raw(w, h, raw[..px * 3].to_vec()).map(Into::into)
        }
        8 if raw.len() >= px => {
            image::GrayImage::from_raw(w, h, raw[..px].to_vec()).map(Into::into)
        }
        1 => {
            let row = w.div_ceil(8) as usize;
            if raw.len() < row * h as usize {
                return None;
            }
            Some(
                image::GrayImage::from_fn(w, h, |x, y| {
                    let bit = raw[y as usize * row + x as usize / 8] >> (7 - x % 8) & 1;
                    image::Luma([if bit == 1 { 255 } else { 0 }])
                })
                .into(),
            )
        }
        _ => None,
    }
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
