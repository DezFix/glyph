//! Первый модуль пакета: PDF или изображение → DOCX/TXT.
//! Страницы с текстовым слоем берутся как есть, сканы идут в OCR.

use std::path::Path;

use glyph_core::{Document, Error, Page, Progress, Result, Tool};
use glyph_export::Format;
use glyph_ocr::{Image, OcrEngine};

pub struct Convert {
    pub engine: Box<dyn OcrEngine>,
}

impl Default for Convert {
    fn default() -> Self {
        Self {
            engine: Box::new(glyph_ocr::NotInstalled),
        }
    }
}

/// Итог конвертации.
#[derive(Debug, Default, PartialEq)]
pub struct Report {
    pub pages: usize,
    /// Страницы, распознанные через OCR.
    pub ocr_pages: Vec<usize>,
    /// Страницы без текста, которые не удалось распознать
    /// (нет OCR-моделей или формат картинки пока не поддерживается).
    pub skipped_pages: Vec<usize>,
}

const IMAGE_EXT: &[&str] = &["png", "jpg", "jpeg", "tif", "tiff"];

impl Convert {
    fn has_ocr(&self) -> bool {
        self.engine.name() != "none"
    }

    pub fn convert(
        &self,
        input: &Path,
        output: &Path,
        progress: &mut dyn Progress,
    ) -> Result<Report> {
        let format = Format::from_path(output).ok_or_else(|| {
            Error::Unsupported(format!("{} (нужен .docx или .txt)", output.display()))
        })?;
        let ext = input
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let mut report = Report::default();

        let doc = if IMAGE_EXT.contains(&ext.as_str()) {
            if !self.has_ocr() {
                return Err(Error::Other(
                    "для картинок нужны OCR-модели (--models)".into(),
                ));
            }
            let img = Image::load(input)?;
            progress.step(0, 1, "распознавание");
            let blocks = self.engine.recognize(&img)?;
            report.ocr_pages.push(1);
            Document {
                source: Some(input.to_owned()),
                pages: vec![Page {
                    number: 1,
                    width: img.width as f32,
                    height: img.height as f32,
                    blocks,
                }],
            }
        } else if ext == "pdf" {
            let mut doc = glyph_pdf::read(input, progress)?;
            let total = doc.pages.len();
            for (i, page) in doc.pages.iter_mut().enumerate() {
                if page.has_text() {
                    continue;
                }
                if !self.has_ocr() {
                    report.skipped_pages.push(page.number);
                    continue;
                }
                progress.step(i, total, &format!("распознавание стр. {}", page.number));
                match glyph_pdf::page_scan(input, page.number)? {
                    Some(img) => {
                        page.blocks = self.engine.recognize(&Image::from_dynamic(img))?;
                        report.ocr_pages.push(page.number);
                    }
                    None => report.skipped_pages.push(page.number),
                }
            }
            progress.step(total, total, "готово");
            doc
        } else {
            return Err(Error::Unsupported(format!(
                "{} (нужен PDF, PNG, JPG или TIFF)",
                input.display()
            )));
        };

        report.pages = doc.pages.len();
        glyph_export::export(&doc, output, format)?;
        Ok(report)
    }
}

impl Tool for Convert {
    fn id(&self) -> &'static str {
        "convert"
    }
    fn title(&self) -> &'static str {
        "OCR и конвертер"
    }
    fn accepts(&self) -> &'static [&'static str] {
        &["pdf", "png", "jpg", "jpeg", "tif", "tiff"]
    }
    fn run(&self, input: &Path, output: &Path, progress: &mut dyn Progress) -> Result<()> {
        self.convert(input, output, progress).map(|_| ())
    }
}
