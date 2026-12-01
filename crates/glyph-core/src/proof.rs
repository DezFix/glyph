//! Проверка распознанных слов: типичные ошибки OCR на кириллице.
//!
//! Модель распознавания знает и кириллицу, и латиницу, а многие буквы
//! выглядят одинаково (о/o, і/i, Р/P). Поэтому в слове «Петренкo» последняя
//! буква может оказаться латинской: на экране это не видно, но поиск и
//! проверка орфографии ломаются. Здесь такие слова находятся и, если
//! замена однозначна, предлагается исправление.

use crate::{Block, Document, Source};

/// Почему слово стоит показать на проверку.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssueKind {
    /// В одном слове смешаны кириллица и латиница.
    MixedScript,
    /// Буквы внутри числа: «2O26», «l5».
    DigitLetter,
    /// Модель не уверена в слове.
    LowConfidence,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub kind: IssueKind,
    /// Исправленное слово, если замена однозначна.
    pub suggestion: Option<String>,
}

/// Латинская буква и похожая на неё кириллическая.
const LOOKALIKES: &[(char, char)] = &[
    ('a', 'а'),
    ('c', 'с'),
    ('e', 'е'),
    ('i', 'і'),
    ('ï', 'ї'),
    ('o', 'о'),
    ('p', 'р'),
    ('x', 'х'),
    ('y', 'у'),
    ('A', 'А'),
    ('B', 'В'),
    ('C', 'С'),
    ('E', 'Е'),
    ('H', 'Н'),
    ('I', 'І'),
    ('Ï', 'Ї'),
    ('K', 'К'),
    ('M', 'М'),
    ('O', 'О'),
    ('P', 'Р'),
    ('T', 'Т'),
    ('X', 'Х'),
    ('Y', 'У'),
];

fn is_cyrillic(c: char) -> bool {
    matches!(c, '\u{0400}'..='\u{04FF}')
}

fn is_latin(c: char) -> bool {
    c.is_ascii_alphabetic() || matches!(c, 'ï' | 'Ï')
}

fn to_cyrillic(c: char) -> Option<char> {
    LOOKALIKES.iter().find(|p| p.0 == c).map(|p| p.1)
}

fn to_latin(c: char) -> Option<char> {
    LOOKALIKES.iter().find(|p| p.1 == c).map(|p| p.0)
}

/// Есть ли в слове (или в одной из его частей через дефис) и кириллица, и латиница.
/// «Wi-Fi-роутер» не считается смешанным: каждая часть написана одним алфавитом.
pub fn is_mixed_script(word: &str) -> bool {
    word.split('-')
        .any(|part| part.chars().any(is_cyrillic) && part.chars().any(is_latin))
}

/// Привести слово к одному алфавиту. Каждая часть через дефис
/// обрабатывается отдельно: побеждает алфавит, которого больше. `None`,
/// если слово не смешанное или замена неоднозначна (у буквы нет двойника).
pub fn fix_mixed_script(word: &str) -> Option<String> {
    if !is_mixed_script(word) {
        return None;
    }
    let mut parts = Vec::new();
    for part in word.split('-') {
        let cyr = part.chars().filter(|&c| is_cyrillic(c)).count();
        let lat = part.chars().filter(|&c| is_latin(c)).count();
        if cyr == 0 || lat == 0 {
            parts.push(part.to_owned());
            continue;
        }
        let fixed: Option<String> = if cyr >= lat {
            part.chars()
                .map(|c| if is_latin(c) { to_cyrillic(c) } else { Some(c) })
                .collect()
        } else {
            part.chars()
                .map(|c| if is_cyrillic(c) { to_latin(c) } else { Some(c) })
                .collect()
        };
        parts.push(fixed?);
    }
    Some(parts.join("-"))
}

/// Число, в которое попали буквы, похожие на цифры: «2O26» → «2026».
/// Срабатывает, только если в слове есть цифра, а все буквы — O или l/I
/// (латинские или кириллические): «4OO» → «400», но «No1» и «5-го» не трогаются.
pub fn fix_digits(word: &str) -> Option<String> {
    let has_digit = word.chars().any(|c| c.is_ascii_digit());
    let has_letter = word.chars().any(char::is_alphabetic);
    if !has_digit || !has_letter {
        return None;
    }
    word.chars()
        .map(|c| match c {
            'O' | 'o' | 'О' | 'о' => Some('0'),
            'l' | 'I' | 'І' => Some('1'),
            c if c.is_alphabetic() => None,
            c => Some(c),
        })
        .collect()
}

/// Проверить одно слово. Порядок важен: сначала ошибки с готовой заменой.
pub fn check_word(text: &str, confidence: f32, threshold: f32) -> Option<Issue> {
    if is_mixed_script(text) {
        return Some(Issue {
            kind: IssueKind::MixedScript,
            suggestion: fix_mixed_script(text),
        });
    }
    if let Some(s) = fix_digits(text) {
        return Some(Issue {
            kind: IssueKind::DigitLetter,
            suggestion: Some(s),
        });
    }
    (confidence < threshold).then_some(Issue {
        kind: IssueKind::LowConfidence,
        suggestion: None,
    })
}

/// Исправить в распознанном тексте всё, что исправляется однозначно
/// (смешанные алфавиты, буквы в числах). Текстовый слой PDF не трогается.
/// Возвращает число исправленных слов.
pub fn autofix(doc: &mut Document) -> usize {
    let mut n = 0;
    let words = doc
        .pages
        .iter_mut()
        .flat_map(|p| &mut p.blocks)
        .flat_map(Block::flatten_mut)
        .filter(|b| b.source == Source::Ocr)
        .flat_map(|b| &mut b.words);
    for w in words {
        if let Some(s) = fix_mixed_script(&w.text).or_else(|| fix_digits(&w.text)) {
            w.text = s;
            n += 1;
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_script_ru_uk() {
        // последняя «o» латинская
        assert_eq!(fix_mixed_script("Петренкo").as_deref(), Some("Петренко"));
        // украинская «і» распознана как латинская «i»
        assert_eq!(
            fix_mixed_script("вiдповiдь,").as_deref(),
            Some("відповідь,")
        );
        assert_eq!(fix_mixed_script("«Кoваль»").as_deref(), Some("«Коваль»"));
        assert_eq!(fix_mixed_script("приїзд").as_deref(), None);
        assert_eq!(fix_mixed_script("прuїзд").as_deref(), None); // u без двойника
        assert!(is_mixed_script("прuїзд"));
    }

    #[test]
    fn mixed_script_latin_majority() {
        // кириллическая «а» в английском слове
        assert_eq!(fix_mixed_script("Lаndlord").as_deref(), Some("Landlord"));
        assert_eq!(fix_mixed_script("Wi-Fi-роутер"), None);
        assert!(!is_mixed_script("Wi-Fi-роутер"));
        assert_eq!(
            fix_mixed_script("Wi-Fi-poутер").as_deref(),
            Some("Wi-Fi-роутер")
        );
    }

    #[test]
    fn digits() {
        assert_eq!(fix_digits("2O26").as_deref(), Some("2026"));
        assert_eq!(fix_digits("4OO,").as_deref(), Some("400,"));
        assert_eq!(fix_digits("l5").as_deref(), Some("15"));
        assert_eq!(fix_digits("lO5").as_deref(), Some("105"));
        assert_eq!(fix_digits("No1"), None);
        assert_eq!(fix_digits("5-го"), None);
        assert_eq!(fix_digits("No"), None);
        assert_eq!(fix_digits("1st"), None);
    }

    #[test]
    fn check_order() {
        assert_eq!(
            check_word("Петренкo", 0.99, 0.8).unwrap().kind,
            IssueKind::MixedScript
        );
        assert_eq!(
            check_word("аренды", 0.5, 0.8).unwrap().kind,
            IssueKind::LowConfidence
        );
        assert!(check_word("аренды", 0.95, 0.8).is_none());
    }
}
