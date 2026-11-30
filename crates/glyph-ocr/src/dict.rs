//! Словари Hunspell: русский, украинский, английский.
//!
//! Словари лежат отдельными файлами (`ru_RU`, `uk_UA`, `en_US` — `.aff` и
//! `.dic`, лицензии в README рядом) и читаются при первом обращении.
//! Папка ищется по порядку:
//! 1. переменная `GLYPH_DICT`;
//! 2. `dict/` рядом с программой;
//! 3. `assets/dict/` в текущей папке;
//! 4. `assets/dict/` в репозитории (при сборке из исходников).
//!
//! Без словарей распознавание работает, только хуже выбирает между
//! похожими буквами («З»/«3», «l»/«I»).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use spellbook::Dictionary;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Ru,
    Uk,
    En,
}

impl Lang {
    pub const ALL: [Lang; 3] = [Lang::Ru, Lang::Uk, Lang::En];

    fn file_stem(self) -> &'static str {
        match self {
            Lang::Ru => "ru_RU",
            Lang::Uk => "uk_UA",
            Lang::En => "en_US",
        }
    }

    /// Кириллический ли язык.
    pub fn cyrillic(self) -> bool {
        matches!(self, Lang::Ru | Lang::Uk)
    }
}

/// Загруженные словари.
pub struct Lexicon {
    dicts: Vec<(Lang, Dictionary)>,
}

fn candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(p) = std::env::var_os("GLYPH_DICT") {
        out.push(PathBuf::from(p));
    }
    if let Some(dir) = std::env::current_exe()
        .ok()
        .as_deref()
        .and_then(Path::parent)
    {
        out.push(dir.join("dict"));
    }
    out.push(PathBuf::from("assets/dict"));
    out.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/dict"));
    out
}

impl Lexicon {
    /// Общий экземпляр; `None`, если словарей нет ни в одной папке.
    pub fn get() -> Option<&'static Lexicon> {
        static L: OnceLock<Option<Lexicon>> = OnceLock::new();
        L.get_or_init(|| {
            candidates()
                .into_iter()
                .find(|d| d.join("ru_RU.dic").is_file() || d.join("en_US.dic").is_file())
                .map(|d| Lexicon::load(&d))
                .filter(|l| !l.dicts.is_empty())
        })
        .as_ref()
    }

    /// Прочитать словари из папки (каждый в своём потоке: украинский
    /// большой). Нечитаемые пропускаются.
    pub fn load(dir: &Path) -> Lexicon {
        let dicts = std::thread::scope(|s| {
            let jobs: Vec<_> = Lang::ALL
                .iter()
                .map(|&lang| {
                    s.spawn(move || {
                        let read = |ext: &str| {
                            std::fs::read_to_string(dir.join(format!("{}.{ext}", lang.file_stem())))
                                .ok()
                        };
                        let d = Dictionary::new(&read("aff")?, &read("dic")?).ok()?;
                        Some((lang, d))
                    })
                })
                .collect();
            jobs.into_iter()
                .filter_map(|j| j.join().ok().flatten())
                .collect()
        });
        Lexicon { dicts }
    }

    /// Какие языки загружены.
    pub fn langs(&self) -> impl Iterator<Item = Lang> + '_ {
        self.dicts.iter().map(|(l, _)| *l)
    }

    /// Есть ли слово в словаре языка.
    pub fn check(&self, lang: Lang, word: &str) -> bool {
        self.dicts.iter().any(|(l, d)| *l == lang && d.check(word))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_words_of_three_languages() {
        let Some(lex) = Lexicon::get() else {
            panic!("словари не найдены в {:?}", candidates());
        };
        assert_eq!(lex.langs().count(), 3);
        for (lang, good, bad) in [
            (
                Lang::Ru,
                ["договор", "Поставщик", "ДОГОВОР", "обязуется"],
                "3еленый",
            ),
            (
                Lang::Uk,
                ["довідка", "їжак", "Зелений", "п’ятдесят"],
                "3елений",
            ),
            (
                Lang::En,
                ["agreement", "will", "Contractor", "SERVICE"],
                "wIll",
            ),
        ] {
            for w in good {
                assert!(lex.check(lang, w), "{lang:?}: нет «{w}»");
            }
            assert!(!lex.check(lang, bad), "{lang:?}: «{bad}» не слово");
        }
    }
}
