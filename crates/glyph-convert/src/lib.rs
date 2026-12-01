//! Первый модуль пакета: PDF или изображение → DOCX/TXT.
//! Страницы с текстовым слоем берутся как есть, сканы идут в OCR.
//!
//! Работа делится на два шага: [`Convert::recognize`] строит [`Document`]
//! (оболочка показывает его и даёт править), [`glyph_export::export`]
//! сохраняет его в файл. [`Convert::convert`] делает оба шага сразу.

use std::path::Path;
use std::sync::Arc;

use glyph_core::{Document, Error, Page, Progress, Result, Tool};
use glyph_export::Format;
use glyph_ocr::{Image, OcrEngine};

pub struct Convert {
    pub engine: Box<dyn OcrEngine>,
    /// Сохранять в документе картинки распознанных страниц. Оболочке они
    /// нужны для показа скана; CLI их не держит, чтобы не тратить память.
    pub keep_images: bool,
    /// Сразу исправлять однозначные ошибки OCR: смешанные алфавиты
    /// («Петренкo» → «Петренко») и буквы в числах («2O26» → «2026»).
    pub autofix: bool,
    /// Word — точная копия (строки в рамках на своих местах), а не
    /// обычный редактируемый документ.
    pub exact: bool,
}

impl Default for Convert {
    fn default() -> Self {
        Self::new(glyph_ocr::default_engine())
    }
}

/// Итог распознавания.
#[derive(Debug, Default, PartialEq)]
pub struct Report {
    pub pages: usize,
    /// Страницы, распознанные через OCR.
    pub ocr_pages: Vec<usize>,
    /// Страницы без текста, которые не удалось распознать
    /// (нет OCR-моделей или формат картинки пока не поддерживается).
    pub skipped_pages: Vec<usize>,
    /// Слова, исправленные автоматически (см. [`Convert::autofix`]).
    pub fixed_words: usize,
}

/// Разрешение скана по пропорциям листа: если они как у A4, Letter,
/// Legal или A5 (в любой ориентации), лист считается этим форматом;
/// иначе — 300 dpi. Нужно, чтобы кегль и поля в Word были в пунктах.
pub fn paper_dpi(width_px: f32, height_px: f32) -> f32 {
    const PAPER_IN: [(f32, f32); 4] = [
        (8.27, 11.69), // A4
        (8.5, 11.0),   // Letter
        (8.5, 14.0),   // Legal
        (5.83, 8.27),  // A5
    ];
    let (short, long) = (width_px.min(height_px), width_px.max(height_px));
    PAPER_IN
        .iter()
        .find(|(w, h)| ((long / short) / (h / w) - 1.0).abs() < 0.015)
        .map_or(300.0, |(w, _)| short / w)
}

const IMAGE_EXT: &[&str] = &["png", "jpg", "jpeg", "tif", "tiff"];

impl Convert {
    pub fn new(engine: Box<dyn OcrEngine>) -> Self {
        Self {
            engine,
            keep_images: false,
            autofix: true,
            exact: false,
        }
    }

    fn has_ocr(&self) -> bool {
        self.engine.name() != "none"
    }

    /// Распознать скан страницы. Рамки переводятся из пикселей листа в
    /// единицы страницы: пункты PDF, а для картинки — пиксели выпрямленного
    /// листа (у снимка он меньше всей картинки).
    fn ocr_page(&self, page: &mut Page, img: Image, is_image: bool) -> Result<()> {
        let ocr = self.engine.recognize_page(&img)?;
        page.blocks = ocr.blocks;
        if is_image {
            page.width = ocr.width;
            page.height = ocr.height;
            page.pt_per_unit = Some(72.0 / paper_dpi(ocr.width, ocr.height));
        } else {
            page.scale_boxes(page.width / ocr.width, page.height / ocr.height);
        }
        // Кегль — под переносы оригинала (для Word 1:1).
        glyph_export::fit_page(page);
        if self.keep_images {
            page.image = Some(Arc::new(img));
        }
        Ok(())
    }

    /// Прочитать файл и распознать страницы без текста. Между страницами
    /// проверяется отмена: тогда возвращается [`Error::Cancelled`].
    pub fn recognize(
        &self,
        input: &Path,
        progress: &mut dyn Progress,
    ) -> Result<(Document, Report)> {
        let ext = input
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let mut report = Report::default();

        let mut doc = if IMAGE_EXT.contains(&ext.as_str()) {
            if !self.has_ocr() {
                return Err(Error::Other(
                    "для картинок нужен движок распознавания, он ещё не готов".into(),
                ));
            }
            let img = glyph_ocr::load_image(input)?;
            progress.check()?;
            progress.step(0, 1, "распознавание");
            let mut page = Page {
                number: 1,
                width: img.width as f32,
                height: img.height as f32,
                ..Page::default()
            };
            self.ocr_page(&mut page, img, true)?;
            report.ocr_pages.push(1);
            progress.step(1, 1, "готово");
            Document {
                source: Some(input.to_owned()),
                pages: vec![page],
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
                progress.check()?;
                progress.step(i, total, &format!("распознавание стр. {}", page.number));
                // Сначала картинка как есть (родное разрешение), а если lopdf
                // её не прочитал (CCITT, JBIG2...) — рендер PDFium в 300 dpi.
                let scan = match glyph_pdf::page_scan(input, page.number)? {
                    Some(img) => Some(img),
                    None => glyph_pdf::render::render_for_ocr(input, page.number, 300.0)?,
                };
                match scan {
                    Some(img) => {
                        self.ocr_page(page, glyph_ocr::image_from_dynamic(img), false)?;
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

        if self.autofix {
            report.fixed_words = glyph_core::proof::autofix(&mut doc);
        }
        report.pages = doc.pages.len();
        Ok((doc, report))
    }

    /// Распознать и сразу сохранить в `output` (.docx или .txt).
    pub fn convert(
        &self,
        input: &Path,
        output: &Path,
        progress: &mut dyn Progress,
    ) -> Result<Report> {
        let format = Format::from_path(output).ok_or_else(|| {
            Error::Unsupported(format!("{} (нужен .docx или .txt)", output.display()))
        })?;
        let (doc, report) = self.recognize(input, progress)?;
        let mode = if self.exact {
            glyph_export::Mode::Exact
        } else {
            glyph_export::Mode::Editable
        };
        glyph_export::export_with(&doc, output, format, mode)?;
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
