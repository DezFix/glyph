//! Ядро Glyph: модель документа и интерфейс модулей.
//!
//! Ядро ничего не знает про OCR, PDF или Word. Модули (OCR, страницы,
//! сжатие, аннотации...) читают и пишут [`Document`], а экспортёры
//! превращают его в файлы.

mod progress;
pub mod proof;

use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use progress::{CancelToken, ChannelProgress, Event};

/// Прямоугольник в единицах страницы, начало в левом верхнем углу.
/// Для PDF это пункты (1/72 дюйма), для картинки — пиксели.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    /// Наименьший прямоугольник, содержащий оба.
    pub fn union(self, o: Rect) -> Rect {
        let x = self.x.min(o.x);
        let y = self.y.min(o.y);
        Rect {
            x,
            y,
            w: (self.x + self.w).max(o.x + o.w) - x,
            h: (self.y + self.h).max(o.y + o.h) - y,
        }
    }

    pub fn scale(self, sx: f32, sy: f32) -> Rect {
        Rect {
            x: self.x * sx,
            y: self.y * sy,
            w: self.w * sx,
            h: self.h * sy,
        }
    }
}

/// Растровая страница: RGB, 8 бит на канал, строки подряд.
#[derive(Clone, PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

impl Image {
    pub fn px(&self, x: u32, y: u32) -> [u8; 3] {
        let i = ((y * self.width + x) * 3) as usize;
        [self.rgb[i], self.rgb[i + 1], self.rgb[i + 2]]
    }
}

impl std::fmt::Debug for Image {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Image({}×{})", self.width, self.height)
    }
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
    /// Рамка слова на странице. Для слова, перенесённого через дефис,
    /// это рамка первой части.
    pub bbox: Option<Rect>,
}

/// Тип блока на странице.
#[derive(Debug, Clone, PartialEq)]
pub enum BlockKind {
    Title,
    Heading,
    Paragraph,
    /// Таблица: строки ячеек. `cols` — границы столбцов по x, `rows_y` —
    /// границы строк по y (единицы страницы, по n+1 штук; пусто —
    /// неизвестно).
    Table {
        rows: Vec<Vec<String>>,
        cols: Vec<f32>,
        rows_y: Vec<f32>,
    },
    /// Картинка (фото, печать, логотип) — вырезка со страницы.
    Image {
        image: Option<Arc<Image>>,
    },
    /// Колонки рядом: блоки каждой колонки сверху вниз.
    Columns {
        columns: Vec<Vec<Block>>,
    },
}

/// Как выглядит текст блока. Размер — в единицах страницы (как рамки),
/// в пункты его переводит [`Page::pt_per_unit`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TextStyle {
    /// Шрифт для Word («Times New Roman», «Arial»...).
    pub font: Option<String>,
    /// Кегль (размер шрифта) в единицах страницы.
    pub size: Option<f32>,
    pub bold: bool,
    pub italic: bool,
}

/// Выравнивание строк абзаца.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
    Justify,
}

/// Расположение абзаца. Всё в единицах страницы; отступы — от краёв
/// колонки текста (полей страницы).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ParaFormat {
    pub align: Align,
    /// Отступ слева от поля.
    pub left: f32,
    /// Отступ справа от поля.
    pub right: f32,
    /// Отступ первой строки относительно остальных (отрицательный —
    /// выступ).
    pub first_line: f32,
    /// Промежуток перед абзацем сверх обычного шага строк.
    pub space_before: f32,
    /// Шаг строк (от базовой линии до базовой линии), если известен.
    pub line_pitch: Option<f32>,
    /// Базовая линия первой строки от верха страницы (для полей).
    pub first_baseline: Option<f32>,
    /// Базовые линии всех строк абзаца (для точной копии); пусто —
    /// неизвестно.
    pub baselines: Vec<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub kind: BlockKind,
    pub words: Vec<Word>,
    pub bbox: Option<Rect>,
    pub source: Source,
    pub style: TextStyle,
    pub format: ParaFormat,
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
            style: TextStyle::default(),
            format: ParaFormat::default(),
        }
    }

    /// Текст блока одной строкой (у таблицы — строки ячеек, у колонок —
    /// колонки по очереди, через перевод строки).
    pub fn text(&self) -> String {
        match &self.kind {
            BlockKind::Table { rows, .. } => {
                rows.iter().map(|r| r.join(" ")).collect::<Vec<_>>().join(
                    "
",
                )
            }
            BlockKind::Columns { columns } => columns
                .iter()
                .flatten()
                .map(Block::text)
                .collect::<Vec<_>>()
                .join(
                    "
",
                ),
            _ => self
                .words
                .iter()
                .map(|w| w.text.as_str())
                .collect::<Vec<_>>()
                .join(" "),
        }
    }

    /// Этот блок и все вложенные (в колонках), по порядку.
    pub fn flatten(&self) -> Vec<&Block> {
        match &self.kind {
            BlockKind::Columns { columns } => {
                columns.iter().flatten().flat_map(Block::flatten).collect()
            }
            _ => vec![self],
        }
    }

    /// Этот блок и все вложенные (в колонках), для обхода слов.
    pub fn flatten_mut(&mut self) -> Vec<&mut Block> {
        if !matches!(self.kind, BlockKind::Columns { .. }) {
            return vec![self];
        }
        let BlockKind::Columns { columns } = &mut self.kind else {
            unreachable!("проверено выше")
        };
        columns
            .iter_mut()
            .flatten()
            .flat_map(Block::flatten_mut)
            .collect()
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
    /// Картинка страницы, если её распознавали. Нужна оболочке, чтобы
    /// показать скан рядом с текстом и перераспознать отдельную зону.
    pub image: Option<Arc<Image>>,
    /// Сколько пунктов (1/72 дюйма) в единице страницы: у PDF — 1,
    /// у картинки — 72 / dpi. `None` — неизвестно, считается 1.
    pub pt_per_unit: Option<f32>,
}

impl Page {
    /// Есть ли на странице текст (иначе это, скорее всего, скан).
    pub fn has_text(&self) -> bool {
        self.blocks.iter().any(|b| !b.words.is_empty())
    }

    /// Умножить все рамки на странице (блоки и слова) на коэффициенты.
    /// OCR выдаёт пиксели картинки, а страница PDF меряется в пунктах.
    pub fn scale_boxes(&mut self, sx: f32, sy: f32) {
        for b in self.blocks.iter_mut().flat_map(Block::flatten_mut) {
            if let BlockKind::Table { cols, rows_y, .. } = &mut b.kind {
                cols.iter_mut().for_each(|x| *x *= sx);
                rows_y.iter_mut().for_each(|y| *y *= sy);
            }
            if let Some(r) = &mut b.bbox {
                *r = r.scale(sx, sy);
            }
            // Размеры текста и отступы — по своей оси.
            b.style.size = b.style.size.map(|v| v * sy);
            let f = &mut b.format;
            f.left *= sx;
            f.right *= sx;
            f.first_line *= sx;
            f.space_before *= sy;
            f.line_pitch = f.line_pitch.map(|v| v * sy);
            f.first_baseline = f.first_baseline.map(|v| v * sy);
            f.baselines.iter_mut().for_each(|v| *v *= sy);
            for w in &mut b.words {
                if let Some(r) = &mut w.bbox {
                    *r = r.scale(sx, sy);
                }
            }
        }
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
    #[error("отменено")]
    Cancelled,
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// Отчёт о ходе работы: модули вызывают его, оболочка показывает прогресс
/// и может попросить остановиться.
pub trait Progress: Send {
    fn step(&mut self, done: usize, total: usize, message: &str);

    /// Пользователь нажал «Отмена». Модули проверяют это между шагами.
    fn cancelled(&self) -> bool {
        false
    }

    /// `Err(Cancelled)`, если работу пора прекратить.
    fn check(&self) -> Result<()> {
        if self.cancelled() {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }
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

    #[test]
    fn rect_union_and_scale() {
        let a = Rect {
            x: 0.0,
            y: 10.0,
            w: 5.0,
            h: 5.0,
        };
        let b = Rect {
            x: 20.0,
            y: 0.0,
            w: 10.0,
            h: 5.0,
        };
        let u = a.union(b);
        assert_eq!((u.x, u.y, u.w, u.h), (0.0, 0.0, 30.0, 15.0));
        let s = u.scale(0.5, 2.0);
        assert_eq!((s.w, s.h), (15.0, 30.0));
    }
}
