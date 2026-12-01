//! OCR Glyph: интерфейс движка распознавания и сборка строк в абзацы.
//!
//! Распознавание без нейросетей и обученных моделей: свой движок на
//! эталонах букв, которые программа рисует из шрифтов, и словарях.

pub mod binarize;
pub mod classify;
pub mod components;
pub mod dict;
mod engine;
mod layout;
pub mod page;
pub mod prep;
pub mod raster;
pub mod regions;
pub mod segment;
pub mod skew;

use glyph_core::{Block, Error, Rect, Result, Word};

pub use engine::TemplateEngine;
pub use glyph_core::Image;
pub use layout::blocks_from_lines;

pub fn image_from_dynamic(img: image::DynamicImage) -> Image {
    let rgb = img.into_rgb8();
    Image {
        width: rgb.width(),
        height: rgb.height(),
        rgb: rgb.into_raw(),
    }
}

pub fn load_image(path: &std::path::Path) -> Result<Image> {
    let img = image::open(path).map_err(|e| Error::Read {
        path: path.to_owned(),
        msg: e.to_string(),
    })?;
    Ok(image_from_dynamic(img))
}

/// Как напечатана строка: по этому подбираются шрифт и кегль в Word.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LineStyle {
    /// Высота строчных букв, пиксели (0 — неизвестно).
    pub x_height: f32,
    /// Базовая линия, y в пикселях.
    pub baseline: f32,
    /// Начертание, на эталоны которого больше всего похожи буквы.
    pub face: Option<glyph_fonts::Face>,
    /// Кегль (em) в пикселях по высотам узнанных букв (0 — неизвестно).
    pub size: f32,
}

/// Распознанная строка: текст, уверенность и рамка в пикселях страницы.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Line {
    pub text: String,
    pub confidence: f32,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Слова с рамками и своей уверенностью. Пусто, если движок
    /// не знает положения слов: тогда рамки оцениваются по длине текста.
    pub words: Vec<Word>,
    pub style: LineStyle,
}

/// Таблица с линейками: границы столбцов и строк, пиксели листа.
#[derive(Debug, Clone, PartialEq)]
pub struct TableGrid {
    pub cols: Vec<f32>,
    pub rows: Vec<f32>,
}

/// Картинка на листе: рамка и вырезка.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub rect: Rect,
    pub image: Option<std::sync::Arc<Image>>,
}

/// Всё, что движок нашёл на листе (до сборки в абзацы).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PageRead {
    pub lines: Vec<Line>,
    /// Размер листа в пикселях рамок (у снимка — выпрямленный лист).
    pub width: f32,
    pub height: f32,
    pub tables: Vec<TableGrid>,
    pub pictures: Vec<Picture>,
}

/// Распознанная страница: блоки и размер листа в тех же пикселях, что
/// рамки (у снимка это выпрямленный лист, а не вся картинка).
#[derive(Debug, Clone, PartialEq)]
pub struct OcrPage {
    pub blocks: Vec<Block>,
    pub width: f32,
    pub height: f32,
}

impl Line {
    pub fn rect(&self) -> Rect {
        Rect {
            x: self.x,
            y: self.y,
            w: self.w,
            h: self.h,
        }
    }

    /// Слова строки. Если движок не дал их, текст режется по пробелам,
    /// а ширина строки делится пропорционально числу символов.
    pub fn words(&self) -> Vec<Word> {
        if !self.words.is_empty() {
            return self.words.clone();
        }
        let total = self.text.chars().count().max(1) as f32;
        let mut out = Vec::new();
        let mut pos = 0usize;
        for part in self.text.split(' ') {
            let n = part.chars().count();
            if n > 0 {
                out.push(Word {
                    text: part.to_owned(),
                    confidence: self.confidence,
                    bbox: Some(Rect {
                        x: self.x + self.w * pos as f32 / total,
                        y: self.y,
                        w: self.w * n as f32 / total,
                        h: self.h,
                    }),
                });
            }
            pos += n + 1;
        }
        out
    }
}

pub trait OcrEngine: Send + Sync {
    fn name(&self) -> &'static str;
    /// Распознать строки страницы (без разбора на абзацы). Движок
    /// реализует это или [`OcrEngine::read`] (одно через другое).
    fn lines(&self, page: &Image) -> Result<Vec<Line>> {
        Ok(self.read(page)?.lines)
    }
    /// Строки, таблицы, картинки и размер листа. По умолчанию лист — вся
    /// картинка, таблиц и картинок нет.
    fn read(&self, page: &Image) -> Result<PageRead> {
        Ok(PageRead {
            lines: self.lines(page)?,
            width: page.width as f32,
            height: page.height as f32,
            ..Default::default()
        })
    }
    /// Распознать страницу и собрать строки в абзацы.
    fn recognize(&self, page: &Image) -> Result<Vec<Block>> {
        Ok(self.recognize_page(page)?.blocks)
    }
    /// То же с размером листа.
    fn recognize_page(&self, page: &Image) -> Result<OcrPage> {
        let read = self.read(page)?;
        let (width, height) = (read.width, read.height);
        Ok(OcrPage {
            blocks: layout::blocks_from_page(read),
            width,
            height,
        })
    }
}

/// Движок, которым пользуются CLI, окно и стенд замера.
pub fn default_engine() -> Box<dyn OcrEngine> {
    Box::new(TemplateEngine::default())
}

/// Заглушка, пока движок распознавания не готов: честно сообщает об этом.
pub struct NotInstalled;

impl OcrEngine for NotInstalled {
    fn name(&self) -> &'static str {
        "none"
    }
    fn lines(&self, _: &Image) -> Result<Vec<Line>> {
        Err(Error::Other("движок распознавания ещё не готов".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimated_word_boxes() {
        let l = Line {
            text: "ab cd".into(),
            confidence: 0.9,
            x: 100.0,
            y: 0.0,
            w: 50.0,
            h: 10.0,
            ..Default::default()
        };
        let w = l.words();
        assert_eq!(w.len(), 2);
        let (a, b) = (w[0].bbox.unwrap(), w[1].bbox.unwrap());
        assert_eq!((a.x, a.w), (100.0, 20.0));
        assert_eq!((b.x, b.w), (130.0, 20.0));
    }
}
