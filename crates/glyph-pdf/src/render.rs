//! Рендер страниц PDF через PDFium (библиотека из Chromium).
//!
//! PDFium подключается во время работы, а не при сборке: `pdfium.dll`
//! (`libpdfium.so`) ищется по порядку:
//! 1. путь из переменной `GLYPH_PDFIUM` (файл или папка);
//! 2. папка программы;
//! 3. текущая папка;
//! 4. при отладочной сборке — `dist/` в корне репозитория;
//! 5. системные библиотеки.
//!
//! Если PDFium не найден, [`pdfium`] возвращает ошибку, а остальной
//! `glyph-pdf` (текстовый слой через lopdf) продолжает работать.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use glyph_core::{Error, Result};
use pdfium_render::prelude::*;

static PDFIUM: OnceLock<std::result::Result<Pdfium, String>> = OnceLock::new();

/// Имя файла библиотеки на этой системе: `pdfium.dll` или `libpdfium.so`.
pub fn library_name() -> String {
    Pdfium::pdfium_platform_library_name()
        .to_string_lossy()
        .into_owned()
}

/// Общий экземпляр PDFium. Библиотека загружается при первом вызове.
pub fn pdfium() -> Result<&'static Pdfium> {
    PDFIUM
        .get_or_init(bind)
        .as_ref()
        .map_err(|e| Error::Other(e.clone()))
}

/// Есть ли PDFium (без сообщения об ошибке).
pub fn available() -> bool {
    pdfium().is_ok()
}

fn candidates() -> Vec<PathBuf> {
    let at = |dir: &Path| Pdfium::pdfium_platform_library_name_at_path(dir);
    let mut out = Vec::new();
    if let Some(p) = std::env::var_os("GLYPH_PDFIUM") {
        let p = PathBuf::from(p);
        out.push(if p.is_dir() { at(&p) } else { p });
    }
    if let Some(dir) = std::env::current_exe()
        .ok()
        .as_deref()
        .and_then(Path::parent)
    {
        out.push(at(dir));
    }
    out.push(at(Path::new(".")));
    if cfg!(debug_assertions) {
        out.push(at(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../dist")));
    }
    out
}

fn bind() -> std::result::Result<Pdfium, String> {
    let mut last = None;
    for path in candidates().into_iter().filter(|p| p.is_file()) {
        match Pdfium::bind_to_library(&path) {
            Ok(b) => return Ok(Pdfium::new(b)),
            // Привязка глобальная: если её уже сделал кто-то другой, берём её.
            Err(PdfiumError::PdfiumLibraryBindingsAlreadyInitialized) => {
                return Ok(Pdfium::default())
            }
            Err(e) => last = Some(format!("{}: {e}", path.display())),
        }
    }
    match Pdfium::bind_to_system_library() {
        Ok(b) => Ok(Pdfium::new(b)),
        Err(PdfiumError::PdfiumLibraryBindingsAlreadyInitialized) => Ok(Pdfium::default()),
        Err(_) => Err(last.unwrap_or_else(|| format!("{} не найден", library_name()))),
    }
}

/// Открытый для показа документ.
pub struct PdfiumDoc {
    path: PathBuf,
    doc: PdfDocument<'static>,
}

impl PdfiumDoc {
    pub fn open(path: &Path) -> Result<Self> {
        let doc = pdfium()?
            .load_pdf_from_file(path, None)
            .map_err(|e| Error::Read {
                path: path.to_owned(),
                msg: e.to_string(),
            })?;
        Ok(Self {
            path: path.to_owned(),
            doc,
        })
    }

    fn err(&self, e: PdfiumError) -> Error {
        Error::Read {
            path: self.path.clone(),
            msg: e.to_string(),
        }
    }

    pub fn page_count(&self) -> usize {
        self.doc.pages().len() as usize
    }

    /// Размеры страниц в пунктах (ширина, высота) с учётом поворота.
    pub fn page_sizes(&self) -> Vec<(f32, f32)> {
        (0..self.page_count())
            .map(|i| {
                self.doc
                    .pages()
                    .get(i as PdfPageIndex)
                    .map(|p| (p.width().value, p.height().value))
                    .unwrap_or((595.0, 842.0))
            })
            .collect()
    }

    fn page(&self, index: usize) -> Result<PdfPage<'static>> {
        self.doc
            .pages()
            .get(index as PdfPageIndex)
            .map_err(|e| self.err(e))
    }

    /// Нарисовать страницу (с нуля) шириной `width` пикселей.
    pub fn render(&self, index: usize, width: u32) -> Result<image::RgbaImage> {
        let cfg = PdfRenderConfig::new()
            .set_target_width(width.max(1) as Pixels)
            .render_form_data(true);
        let img = self
            .page(index)?
            .render_with_config(&cfg)
            .and_then(|b| b.as_image())
            .map_err(|e| self.err(e))?;
        Ok(img.into_rgba8())
    }

    /// Нарисовать страницу с разрешением `dpi` (для OCR).
    pub fn render_dpi(&self, index: usize, dpi: f32) -> Result<image::DynamicImage> {
        let page = self.page(index)?;
        let width = (page.width().value / 72.0 * dpi).round() as u32;
        Ok(image::DynamicImage::ImageRgba8(self.render(index, width)?)
            .into_rgb8()
            .into())
    }

    /// Текстовый слой страницы (пусто у сканов). PDFium отдаёт пробелы
    /// между словами как неразрывные (U+00A0); здесь они становятся
    /// обычными, иначе текст нельзя переносить по словам.
    pub fn text(&self, index: usize) -> Result<String> {
        let page = self.page(index)?;
        let text = page.text().map_err(|e| self.err(e))?;
        Ok(text.all().replace('\u{a0}', " "))
    }
}

/// Скан страницы для OCR через рендер PDFium. `Ok(None)`, если PDFium
/// не установлен. Нужен для сканов, картинки которых `lopdf` не читает
/// (CCITT, JBIG2, JPEG 2000). `page_number` начинается с 1.
pub fn render_for_ocr(
    path: &Path,
    page_number: usize,
    dpi: f32,
) -> Result<Option<image::DynamicImage>> {
    if !available() {
        return Ok(None);
    }
    let doc = PdfiumDoc::open(path)?;
    if page_number == 0 || page_number > doc.page_count() {
        return Ok(None);
    }
    doc.render_dpi(page_number - 1, dpi).map(Some)
}
