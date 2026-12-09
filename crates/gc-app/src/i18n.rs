//! Переклади інтерфейсу (Fluent): українська й англійська, перемикання без перезапуску.
//! Назви алгоритмів не перекладаються.
use fluent_bundle::{FluentArgs, FluentBundle, FluentResource, FluentValue};
use unic_langid::langid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Lang {
    Uk,
    #[default]
    En,
}

impl Lang {
    pub const ALL: [Lang; 2] = [Lang::En, Lang::Uk];

    /// Код для файлу налаштувань.
    pub fn code(self) -> &'static str {
        match self {
            Lang::Uk => "uk",
            Lang::En => "en",
        }
    }

    pub fn from_code(c: &str) -> Option<Lang> {
        Lang::ALL.into_iter().find(|l| l.code() == c)
    }

    /// Назва мови її ж мовою (для списку в налаштуваннях).
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::Uk => "Українська",
            Lang::En => "English",
        }
    }
}

pub const UK_FTL: &str = include_str!("../locales/uk.ftl");
pub const EN_FTL: &str = include_str!("../locales/en.ftl");

pub struct I18n {
    lang: Lang,
    bundle: FluentBundle<FluentResource>,
}

impl I18n {
    pub fn new(lang: Lang) -> Self {
        let (id, src) = match lang {
            Lang::Uk => (langid!("uk"), UK_FTL),
            Lang::En => (langid!("en"), EN_FTL),
        };
        let res = FluentResource::try_new(src.to_string()).expect("valid built-in .ftl");
        let mut bundle = FluentBundle::new(vec![id]);
        bundle.set_use_isolating(false);
        bundle.add_resource(res).expect("no duplicate keys");
        Self { lang, bundle }
    }

    pub fn lang(&self) -> Lang {
        self.lang
    }

    /// Переклад; відсутній ключ повертається як є (щоб помилка була видна в UI, а не падала).
    pub fn tr(&self, key: &str) -> String {
        self.tr_args(key, &[])
    }

    pub fn tr_args(&self, key: &str, args: &[(&str, FluentValue)]) -> String {
        let Some(msg) = self.bundle.get_message(key).and_then(|m| m.value()) else {
            return key.to_string();
        };
        let mut fa = FluentArgs::new();
        for (k, v) in args {
            fa.set(*k, v.clone());
        }
        let mut errs = Vec::new();
        self.bundle
            .format_pattern(
                msg,
                if args.is_empty() { None } else { Some(&fa) },
                &mut errs,
            )
            .into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn keys(src: &str) -> BTreeSet<String> {
        src.lines()
            .filter_map(|l| l.split_once(" = ").map(|(k, _)| k.trim().to_string()))
            .filter(|k| !k.starts_with('#') && !k.is_empty() && !k.starts_with(' '))
            .collect()
    }

    #[test]
    fn locales_have_the_same_keys() {
        let (uk, en) = (keys(UK_FTL), keys(EN_FTL));
        assert!(uk.len() > 10);
        let only_uk: Vec<_> = uk.difference(&en).collect();
        let only_en: Vec<_> = en.difference(&uk).collect();
        assert!(
            only_uk.is_empty() && only_en.is_empty(),
            "uk-only {only_uk:?}, en-only {only_en:?}"
        );
    }

    #[test]
    fn translate_and_fallback() {
        let uk = I18n::new(Lang::Uk);
        let en = I18n::new(Lang::En);
        assert_eq!(uk.tr("menu-file"), "Файл");
        assert_eq!(en.tr("menu-file"), "File");
        assert_eq!(en.tr("no-such-key"), "no-such-key");
        assert_eq!(en.tr_args("status-layers", &[("n", 3.into())]), "3 layers");
    }
}
