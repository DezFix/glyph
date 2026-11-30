//! Первый модуль пакета: PDF (с текстом или скан) → DOCX/TXT.

use std::path::Path;

use glyph_core::{Error, Progress, Result, Tool};
use glyph_export::Format;
use glyph_ocr::OcrEngine;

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

/// Итог конвертации: сколько страниц и какие пришлось бы распознавать.
#[derive(Debug, Default, PartialEq)]
pub struct Report {
    pub pages: usize,
    pub scanned_pages: Vec<usize>,
}

impl Convert {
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
        if ext != "pdf" {
            return Err(Error::Unsupported(format!(
                "{} (пока только PDF)",
                input.display()
            )));
        }

        let doc = glyph_pdf::read(input, progress)?;
        let scanned_pages: Vec<usize> = doc
            .pages
            .iter()
            .filter(|p| !p.has_text())
            .map(|p| p.number)
            .collect();
        // Сканы пойдут в OCR, когда появится рендер страниц и PP-OCR.
        // До тех пор такие страницы остаются пустыми, а отчёт их перечисляет.
        let _ = &self.engine;

        glyph_export::export(&doc, output, format)?;
        Ok(Report {
            pages: doc.pages.len(),
            scanned_pages,
        })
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
        &["pdf"]
    }
    fn run(&self, input: &Path, output: &Path, progress: &mut dyn Progress) -> Result<()> {
        self.convert(input, output, progress).map(|_| ())
    }
}
