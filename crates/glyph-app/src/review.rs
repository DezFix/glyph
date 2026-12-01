//! Проверка распознанного: сомнительные слова, выбор слова, исправление.
//!
//! Слово задаётся страницей, номером блока в порядке обхода (колонки
//! раскрыты) и номером слова в блоке. Таблицы не правятся по словам:
//! их текст хранится по ячейкам.

use glyph_core::{BlockKind, Document, Rect, Word};

/// Уверенность ниже этой — слово показывается на проверку.
pub const UNSURE: f32 = 0.6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct WordId {
    pub page: usize,
    pub block: usize,
    pub word: usize,
}

pub struct Review {
    pub doc: Document,
    pub selected: Option<WordId>,
    /// Текст в поле исправления выбранного слова.
    pub edit: String,
}

impl Review {
    pub fn new(doc: Document) -> Self {
        Self {
            doc,
            selected: None,
            edit: String::new(),
        }
    }

    /// Блоки страницы с текстом по словам (без таблиц и картинок).
    pub fn blocks(&self, page: usize) -> Vec<(usize, &glyph_core::Block)> {
        let Some(p) = self.doc.pages.get(page) else {
            return Vec::new();
        };
        p.blocks
            .iter()
            .flat_map(|b| b.flatten())
            .enumerate()
            .filter(|(_, b)| !matches!(b.kind, BlockKind::Table { .. } | BlockKind::Image { .. }))
            .collect()
    }

    /// Все слова страницы с номерами.
    pub fn words(&self, page: usize) -> Vec<(WordId, &Word)> {
        self.blocks(page)
            .into_iter()
            .flat_map(|(bi, b)| {
                b.words.iter().enumerate().map(move |(wi, w)| {
                    (
                        WordId {
                            page,
                            block: bi,
                            word: wi,
                        },
                        w,
                    )
                })
            })
            .collect()
    }

    /// Сомнительные слова всего документа по порядку.
    pub fn unsure(&self) -> Vec<WordId> {
        (0..self.doc.pages.len())
            .flat_map(|p| self.words(p))
            .filter(|(_, w)| w.confidence < UNSURE)
            .map(|(id, _)| id)
            .collect()
    }

    pub fn word(&self, id: WordId) -> Option<&Word> {
        let p = self.doc.pages.get(id.page)?;
        let b = p.blocks.iter().flat_map(|b| b.flatten()).nth(id.block)?;
        b.words.get(id.word)
    }

    fn word_mut(&mut self, id: WordId) -> Option<&mut Word> {
        let p = self.doc.pages.get_mut(id.page)?;
        let b = p
            .blocks
            .iter_mut()
            .flat_map(|b| b.flatten_mut())
            .nth(id.block)?;
        b.words.get_mut(id.word)
    }

    /// Рамка слова и размер страницы (в единицах страницы).
    pub fn word_rect(&self, id: WordId) -> Option<(Rect, (f32, f32))> {
        let p = self.doc.pages.get(id.page)?;
        Some((self.word(id)?.bbox?, (p.width, p.height)))
    }

    pub fn select(&mut self, id: WordId) {
        self.selected = Some(id);
        self.edit = self.word(id).map(|w| w.text.clone()).unwrap_or_default();
    }

    /// Следующее (`forward`) или предыдущее сомнительное слово после выбранного.
    pub fn step(&self, forward: bool) -> Option<WordId> {
        let list = self.unsure();
        match self.selected {
            None => list.first().copied(),
            Some(cur) if forward => list.iter().find(|&&w| w > cur).or(list.first()).copied(),
            Some(cur) => list
                .iter()
                .rev()
                .find(|&&w| w < cur)
                .or(list.last())
                .copied(),
        }
    }

    /// Принять текст из поля исправления: слово становится проверенным.
    pub fn apply_edit(&mut self) {
        let Some(id) = self.selected else { return };
        let text = self.edit.trim().to_owned();
        if let Some(w) = self.word_mut(id) {
            if !text.is_empty() {
                w.text = text;
            }
            w.confidence = 1.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyph_core::{Block, Page, Source};

    fn doc() -> Document {
        let mut b = Block::paragraph("Договор поставкн № 27", Source::Ocr);
        b.words[1].confidence = 0.4;
        b.words[3].confidence = 0.5;
        let mut b2 = Block::paragraph("второй абзац", Source::Ocr);
        b2.words[0].confidence = 0.3;
        Document {
            source: None,
            pages: vec![
                Page {
                    blocks: vec![b],
                    ..Default::default()
                },
                Page {
                    blocks: vec![b2],
                    ..Default::default()
                },
            ],
        }
    }

    #[test]
    fn unsure_words_navigation_and_fix() {
        let mut r = Review::new(doc());
        let u = r.unsure();
        assert_eq!(u.len(), 3);
        assert_eq!(r.step(true), Some(u[0]));
        r.select(u[0]);
        assert_eq!(r.edit, "поставкн");
        assert_eq!(r.step(true), Some(u[1]));
        assert_eq!(r.step(false), Some(u[2]), "назад с первого — к последнему");
        r.edit = "поставки".into();
        r.apply_edit();
        assert_eq!(r.doc.pages[0].blocks[0].text(), "Договор поставки № 27");
        assert_eq!(
            r.unsure().len(),
            2,
            "исправленное слово больше не сомнительное"
        );
    }
}
