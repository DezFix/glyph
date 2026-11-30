//! Шрифты, вшитые в Glyph: Liberation Serif, Sans и Mono (SIL OFL 1.1,
//! файл `assets/fonts/LICENSE-Liberation.txt`). По метрикам они совпадают
//! с Times New Roman, Arial и Courier New, поэтому годятся и для эталонов
//! букв, и для выбора шрифта при сохранении в Word.

use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    Serif,
    Sans,
    Mono,
}

impl Family {
    /// Шрифт Word с теми же метриками.
    pub fn docx_name(self) -> &'static str {
        match self {
            Family::Serif => "Times New Roman",
            Family::Sans => "Arial",
            Family::Mono => "Courier New",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Face {
    pub family: Family,
    pub bold: bool,
    pub italic: bool,
}

impl Face {
    pub const fn new(family: Family, bold: bool, italic: bool) -> Self {
        Self {
            family,
            bold,
            italic,
        }
    }

    pub fn name(self) -> String {
        let style = match (self.bold, self.italic) {
            (false, false) => "Regular",
            (true, false) => "Bold",
            (false, true) => "Italic",
            (true, true) => "BoldItalic",
        };
        format!("Liberation{:?}-{style}", self.family)
    }
}

macro_rules! font {
    ($file:literal) => {
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/fonts/",
            $file
        ))
    };
}

/// Все вшитые начертания и данные TTF.
pub const FACES: &[(Face, &[u8])] = &[
    (
        Face::new(Family::Serif, false, false),
        font!("LiberationSerif-Regular.ttf"),
    ),
    (
        Face::new(Family::Serif, true, false),
        font!("LiberationSerif-Bold.ttf"),
    ),
    (
        Face::new(Family::Serif, false, true),
        font!("LiberationSerif-Italic.ttf"),
    ),
    (
        Face::new(Family::Serif, true, true),
        font!("LiberationSerif-BoldItalic.ttf"),
    ),
    (
        Face::new(Family::Sans, false, false),
        font!("LiberationSans-Regular.ttf"),
    ),
    (
        Face::new(Family::Sans, true, false),
        font!("LiberationSans-Bold.ttf"),
    ),
    (
        Face::new(Family::Sans, false, true),
        font!("LiberationSans-Italic.ttf"),
    ),
    (
        Face::new(Family::Sans, true, true),
        font!("LiberationSans-BoldItalic.ttf"),
    ),
    (
        Face::new(Family::Mono, false, false),
        font!("LiberationMono-Regular.ttf"),
    ),
    (
        Face::new(Family::Mono, true, false),
        font!("LiberationMono-Bold.ttf"),
    ),
];

/// Разобранный шрифт (кэшируется на всё время работы программы).
pub fn font(face: Face) -> Option<&'static fontdue::Font> {
    static CACHE: OnceLock<Vec<(Face, fontdue::Font)>> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            FACES
                .iter()
                .map(|(f, data)| {
                    let font = fontdue::Font::from_bytes(*data, fontdue::FontSettings::default())
                        .expect("вшитый шрифт читается");
                    (*f, font)
                })
                .collect()
        })
        .iter()
        .find(|(f, _)| *f == face)
        .map(|(_, font)| font)
}

/// Символы, которые движок должен знать: русский, украинский и
/// английский алфавиты, цифры и знаки, встречающиеся в документах.
pub fn charset() -> Vec<char> {
    let mut v: Vec<char> = Vec::new();
    v.extend('А'..='я'); // А–Я, а–я
    v.extend("ЁёІіЇїЄєҐґ".chars());
    v.extend('A'..='Z');
    v.extend('a'..='z');
    v.extend('0'..='9');
    v.extend(r#".,:;!?-–—()[]{}«»"'’/\%№#&*+=<>@$€₴§°_|"#.chars());
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_face_has_every_char() {
        let cs = charset();
        assert!(cs.len() > 150);
        for (face, _) in FACES {
            let f = font(*face).unwrap();
            let missing: String = cs.iter().filter(|c| !f.has_glyph(**c)).collect();
            assert!(missing.is_empty(), "{}: нет {missing}", face.name());
        }
    }
}
