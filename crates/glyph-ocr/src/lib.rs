//! OCR-движки Glyph. Первая реализация — [`PpOcr`]: модели PaddleOCR
//! (поиск строк DBNet + распознавание CRNN/SVTR) через ONNX Runtime.

mod layout;
mod ppocr;

use glyph_core::{Block, Error, Result};

pub use layout::blocks_from_lines;
pub use ppocr::{PpOcr, PpOcrConfig};

/// Растровая страница: RGB, 8 бит на канал, строки подряд.
#[derive(Clone)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

impl Image {
    pub fn from_dynamic(img: image::DynamicImage) -> Self {
        let rgb = img.into_rgb8();
        Self {
            width: rgb.width(),
            height: rgb.height(),
            rgb: rgb.into_raw(),
        }
    }

    pub fn load(path: &std::path::Path) -> Result<Self> {
        let img = image::open(path).map_err(|e| Error::Read {
            path: path.to_owned(),
            msg: e.to_string(),
        })?;
        Ok(Self::from_dynamic(img))
    }

    fn px(&self, x: u32, y: u32) -> [u8; 3] {
        let i = ((y * self.width + x) * 3) as usize;
        [self.rgb[i], self.rgb[i + 1], self.rgb[i + 2]]
    }
}

/// Распознанная строка: текст, уверенность и рамка в пикселях страницы.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub text: String,
    pub confidence: f32,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub trait OcrEngine: Send + Sync {
    fn name(&self) -> &'static str;
    /// Распознать строки страницы (без разбора на абзацы).
    fn lines(&self, page: &Image) -> Result<Vec<Line>>;
    /// Распознать страницу и собрать строки в абзацы.
    fn recognize(&self, page: &Image) -> Result<Vec<Block>> {
        Ok(blocks_from_lines(self.lines(page)?))
    }
}

/// Заглушка, пока модели не установлены: честно сообщает об этом.
pub struct NotInstalled;

impl OcrEngine for NotInstalled {
    fn name(&self) -> &'static str {
        "none"
    }
    fn lines(&self, _: &Image) -> Result<Vec<Line>> {
        Err(Error::Other("OCR-модели не установлены".into()))
    }
}
