//! Тексты для замера: деловые документы на трёх языках. Написаны для
//! Glyph, все имена, адреса и номера вымышлены.

pub const RU: &str = include_str!("../corpus/ru.txt");
pub const UK: &str = include_str!("../corpus/uk.txt");
pub const EN: &str = include_str!("../corpus/en.txt");

/// (код языка, текст)
pub const ALL: [(&str, &str); 3] = [("ru", RU), ("uk", UK), ("en", EN)];

#[cfg(test)]
mod tests {
    #[test]
    fn corpus_uses_only_known_chars() {
        let cs = glyph_fonts::charset();
        for (lang, text) in super::ALL {
            let unknown: String = text
                .chars()
                .filter(|c| !c.is_whitespace() && !cs.contains(c))
                .collect();
            assert!(unknown.is_empty(), "{lang}: {unknown}");
        }
    }
}
