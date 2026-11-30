//! Ядро Glyph: модель документа и интерфейс модулей.
//!
//! Ядро ничего не знает про OCR, PDF или Word. Модули (OCR, страницы,
//! сжатие, аннотации...) читают и пишут [`Document`], а экспортёры
//! превращают его в файлы.

use std::path::{Path, PathBuf};

/// Прямоугольник в пунктах PDF (1/72 дюйма), начало в левом верхнем углу.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Откуда взялся текст блока.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Source {
    /// Текстовый слой PDF, распознавание не понадобилось.
    #[default]
    TextLayer,
    /// Результат OCR.
    Ocr,
}

/// Слово с уверенностью распознавания (0.0–1.0).
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub text: String,
    pub confidence: f32,
    pub bbox: Option<Rect>,
}

/// Тип блока на странице.
#[derive(Debug, Clone, PartialEq)]
pub enum BlockKind {
    Title,
    Heading,
    Paragraph,
    Table { rows: Vec<Vec<String>> },
    Image,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub kind: BlockKind,
    pub words: Vec<Word>,
    pub bbox: Option<Rect>,
    pub source: Source,
}

impl Block {
    /// Абзац из готового текста (уверенность 1.0).
    pub fn paragraph(text: &str, source: Source) -> Self {
        Self {
            kind: BlockKind::Paragraph,
            words: text
                .split_whitespace()
                .map(|w| Word {
                    text: w.to_owned(),
                    confidence: 1.0,
                    bbox: None,
                })
                .collect(),
            bbox: None,
            source,
        }
    }

    /// Текст блока одной строкой.
    pub fn text(&self) -> String {
        self.words
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Слова с уверенностью ниже порога — их стоит показать на проверку.
    pub fn unsure_words(&self, threshold: f32) -> impl Iterator<Item = &Word> {
        self.words.iter().filter(move |w| w.confidence < threshold)
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Page {
    pub number: usize,
    pub width: f32,
    pub height: f32,
    pub blocks: Vec<Block>,
}

impl Page {
    /// Есть ли на странице текст (иначе это, скорее всего, скан).
    pub fn has_text(&self) -> bool {
        self.blocks.iter().any(|b| !b.words.is_empty())
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Document {
    pub source: Option<PathBuf>,
    pub pages: Vec<Page>,
}

impl Document {
    pub fn plain_text(&self) -> String {
        self.pages
            .iter()
            .map(|p| {
                p.blocks
                    .iter()
                    .map(Block::text)
                    .collect::<Vec<_>>()
                    .join("\n\n")
            })
            .collect::<Vec<_>>()
            .join("\n\n\u{c}\n\n")
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("не удалось прочитать {path}: {msg}")]
    Read { path: PathBuf, msg: String },
    #[error("не удалось записать {path}: {msg}")]
    Write { path: PathBuf, msg: String },
    #[error("неподдерживаемый формат: {0}")]
    Unsupported(String),
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// Отчёт о ходе работы: модули вызывают его, оболочка показывает прогресс.
pub trait Progress: Send {
    fn step(&mut self, done: usize, total: usize, message: &str);
}

/// Пустой отчёт для тестов и CLI без вывода.
pub struct Silent;
impl Progress for Silent {
    fn step(&mut self, _: usize, _: usize, _: &str) {}
}

/// Модуль пакета Glyph (OCR, страницы, сжатие...). Оболочка и CLI
/// находят модули через этот интерфейс.
pub trait Tool {
    /// Короткое имя, оно же подкоманда CLI: `convert`, `pages`...
    fn id(&self) -> &'static str;
    /// Название для интерфейса.
    fn title(&self) -> &'static str;
    /// Какие расширения файлов принимает.
    fn accepts(&self) -> &'static [&'static str];
    /// Выполнить задачу над файлом и записать результат.
    fn run(&self, input: &Path, output: &Path, progress: &mut dyn Progress) -> Result<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraph_roundtrip() {
        let b = Block::paragraph("Договор  аренды\n№ 14", Source::TextLayer);
        assert_eq!(b.text(), "Договор аренды № 14");
        assert_eq!(b.unsure_words(0.9).count(), 0);
    }
}
