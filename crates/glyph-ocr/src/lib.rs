//! Интерфейс OCR-движков. Первая реализация — PP-OCR на ONNX Runtime
//! (следующий шаг MVP); Tesseract и другие подключаются так же.

use glyph_core::{Block, Error, Result};

/// Растровая страница: RGB, 8 бит на канал, строки подряд.
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

pub trait OcrEngine: Send + Sync {
    fn name(&self) -> &'static str;
    /// Коды языков, например `["ru", "en"]`.
    fn languages(&self) -> &[&'static str];
    /// Распознать страницу и вернуть блоки с уверенностью по словам.
    fn recognize(&self, page: &Image) -> Result<Vec<Block>>;
}

/// Заглушка, пока модели не установлены: честно сообщает об этом.
pub struct NotInstalled;

impl OcrEngine for NotInstalled {
    fn name(&self) -> &'static str {
        "none"
    }
    fn languages(&self) -> &[&'static str] {
        &[]
    }
    fn recognize(&self, _: &Image) -> Result<Vec<Block>> {
        Err(Error::Other("OCR-модели не установлены".into()))
    }
}
