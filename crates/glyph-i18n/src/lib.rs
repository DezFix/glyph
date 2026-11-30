//! Переводы интерфейса Glyph. Тексты лежат в `locales/*.ftl` (формат
//! Project Fluent) и вшиваются в программу при сборке.
//!
//! ```
//! use glyph_i18n::{I18n, Lang};
//! let t = I18n::new(Lang::Uk);
//! assert_eq!(t.tr("menu-file"), "Файл");
//! assert_eq!(t.tr_n("pages-count", 5), "5 сторінок");
//! ```

use fluent_bundle::{FluentArgs, FluentBundle, FluentResource, FluentValue};
use unic_langid::LanguageIdentifier;

/// Язык интерфейса.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lang {
    Ru,
    Uk,
    En,
}

impl Lang {
    pub const ALL: [Lang; 3] = [Lang::Ru, Lang::Uk, Lang::En];

    /// Код для настроек: `ru`, `uk`, `en`.
    pub fn code(self) -> &'static str {
        match self {
            Lang::Ru => "ru",
            Lang::Uk => "uk",
            Lang::En => "en",
        }
    }

    /// Название языка на нём самом, для меню выбора.
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::Ru => "Русский",
            Lang::Uk => "Українська",
            Lang::En => "English",
        }
    }

    /// Разобрать код или тег локали: `uk`, `uk-UA`, `ru_RU.UTF-8`...
    pub fn from_code(code: &str) -> Option<Lang> {
        let primary = code.split(['-', '_', '.']).next()?.to_ascii_lowercase();
        match primary.as_str() {
            "ru" => Some(Lang::Ru),
            "uk" => Some(Lang::Uk),
            "en" => Some(Lang::En),
            _ => None,
        }
    }

    /// Язык системы, если он один из поддерживаемых; иначе английский.
    pub fn detect() -> Lang {
        sys_locale::get_locales()
            .find_map(|l| Lang::from_code(&l))
            .unwrap_or(Lang::En)
    }

    fn source(self) -> &'static str {
        match self {
            Lang::Ru => include_str!("../locales/ru.ftl"),
            Lang::Uk => include_str!("../locales/uk.ftl"),
            Lang::En => include_str!("../locales/en.ftl"),
        }
    }
}

pub struct I18n {
    lang: Lang,
    bundle: FluentBundle<FluentResource>,
}

impl I18n {
    pub fn new(lang: Lang) -> Self {
        let id: LanguageIdentifier = lang.code().parse().expect("код языка");
        let mut bundle = FluentBundle::new(vec![id]);
        // Без невидимых символов изоляции вокруг подстановок: шрифты
        // интерфейса рисуют их квадратиками.
        bundle.set_use_isolating(false);
        let res = FluentResource::try_new(lang.source().to_owned())
            .unwrap_or_else(|(_, e)| panic!("ошибка в {}.ftl: {e:?}", lang.code()));
        bundle
            .add_resource(res)
            .unwrap_or_else(|e| panic!("повтор в {}.ftl: {e:?}", lang.code()));
        Self { lang, bundle }
    }

    pub fn lang(&self) -> Lang {
        self.lang
    }

    /// Текст по ключу. Если ключа нет, возвращается сам ключ, чтобы
    /// пропуск был виден в интерфейсе, а не ронял программу.
    pub fn tr(&self, id: &str) -> String {
        self.format(id, None)
    }

    /// Текст с подстановками: `tr_args("page-of", &[("page", 1.into()), ("total", 3.into())])`.
    pub fn tr_args(&self, id: &str, args: &[(&str, FluentValue<'_>)]) -> String {
        let mut fa = FluentArgs::new();
        for (k, v) in args {
            fa.set(*k, v.clone());
        }
        self.format(id, Some(&fa))
    }

    /// Текст с числом `$count`, с правильным склонением.
    pub fn tr_n(&self, id: &str, count: usize) -> String {
        self.tr_args(id, &[("count", count.into())])
    }

    fn format(&self, id: &str, args: Option<&FluentArgs>) -> String {
        let Some(pattern) = self.bundle.get_message(id).and_then(|m| m.value()) else {
            return id.to_owned();
        };
        let mut errors = Vec::new();
        self.bundle
            .format_pattern(pattern, args, &mut errors)
            .into_owned()
    }

    /// Ключи всех сообщений (для проверки, что переводы полные).
    pub fn ids(&self) -> Vec<String> {
        let res = FluentResource::try_new(self.lang.source().to_owned()).unwrap_or_else(|(r, _)| r);
        res.entries()
            .filter_map(|e| match e {
                fluent_syntax::ast::Entry::Message(m) => Some(m.id.name.to_owned()),
                _ => None,
            })
            .collect()
    }
}

pub use fluent_bundle::FluentValue as Value;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_languages_have_same_keys() {
        let mut base = I18n::new(Lang::Ru).ids();
        base.sort();
        assert!(base.len() > 40);
        for lang in [Lang::Uk, Lang::En] {
            let mut ids = I18n::new(lang).ids();
            ids.sort();
            assert_eq!(ids, base, "ключи {} не совпадают с ru", lang.code());
        }
    }

    #[test]
    fn plurals() {
        let ru = I18n::new(Lang::Ru);
        assert_eq!(ru.tr_n("pages-count", 1), "1 страница");
        assert_eq!(ru.tr_n("pages-count", 3), "3 страницы");
        assert_eq!(ru.tr_n("pages-count", 11), "11 страниц");
        assert_eq!(ru.tr_n("pages-count", 21), "21 страница");
        let uk = I18n::new(Lang::Uk);
        assert_eq!(uk.tr_n("pages-count", 2), "2 сторінки");
        assert_eq!(uk.tr_n("pages-count", 5), "5 сторінок");
        let en = I18n::new(Lang::En);
        assert_eq!(en.tr_n("pages-count", 1), "1 page");
        assert_eq!(en.tr_n("pages-count", 2), "2 pages");
    }

    #[test]
    fn args_and_missing_keys() {
        let t = I18n::new(Lang::En);
        let s = t.tr_args("page-of", &[("page", 2.into()), ("total", 50.into())]);
        assert_eq!(s, "Page 2 of 50");
        assert_eq!(t.tr("no-such-key"), "no-such-key");
    }

    #[test]
    fn lang_codes() {
        assert_eq!(Lang::from_code("uk-UA"), Some(Lang::Uk));
        assert_eq!(Lang::from_code("ru_RU.UTF-8"), Some(Lang::Ru));
        assert_eq!(Lang::from_code("EN"), Some(Lang::En));
        assert_eq!(Lang::from_code("de-DE"), None);
    }
}
