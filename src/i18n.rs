//! UI language is scoped to the rendering thread. Workers receive an explicit Lang.
use std::cell::Cell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    PtBr,
    En,
}

impl Lang {
    pub fn from_locale(tag: &str) -> Self {
        if tag
            .trim()
            .get(..2)
            .is_some_and(|s| s.eq_ignore_ascii_case("pt"))
        {
            Self::PtBr
        } else {
            Self::En
        }
    }

    pub fn detect_system() -> Self {
        #[cfg(unix)]
        for key in ["LC_ALL", "LANG"] {
            if let Ok(tag) = std::env::var(key) {
                if !tag.trim().is_empty() {
                    return Self::from_locale(&tag);
                }
            }
        }
        Self::from_locale(&sys_locale::get_locale().unwrap_or_default())
    }

    pub fn resolve(pref: &str) -> Self {
        static SYSTEM: std::sync::OnceLock<Lang> = std::sync::OnceLock::new();
        match pref {
            "pt-BR" => Self::PtBr,
            "en" => Self::En,
            _ => *SYSTEM.get_or_init(Self::detect_system),
        }
    }

    pub fn tr<'a>(self, pt: &'a str, en: &'a str) -> &'a str {
        match self {
            Self::PtBr => pt,
            Self::En => en,
        }
    }
}

thread_local! { static UI: Cell<Lang> = const { Cell::new(Lang::PtBr) }; }

pub fn set_ui(lang: Lang) {
    UI.set(lang);
}

pub fn tr<'a>(pt: &'a str, en: &'a str) -> &'a str {
    UI.get().tr(pt, en)
}

/// Both format strings are checked by the compiler, but only the active one is rendered.
macro_rules! fmt {
    ($pt:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::i18n::ui_language() == $crate::i18n::Lang::PtBr {
            format!($pt $(, $arg)*)
        } else {
            format!($en $(, $arg)*)
        }
    };
}
pub(crate) use fmt;

pub fn ui_language() -> Lang {
    UI.get()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::Settings;

    #[test]
    fn locales() {
        for tag in ["pt_BR.UTF-8", "pt-BR", "PT_pt"] {
            assert_eq!(Lang::from_locale(tag), Lang::PtBr);
        }
        for tag in ["en_US", "en-GB", "fr", ""] {
            assert_eq!(Lang::from_locale(tag), Lang::En);
        }
    }

    #[test]
    fn settings_compatibility() {
        let mut old = serde_json::to_value(Settings::default()).unwrap();
        old.as_object_mut().unwrap().remove("language");
        let mut settings: Settings = serde_json::from_value(old).unwrap();
        assert_eq!(settings.language, "");
        assert_eq!(Lang::resolve(""), Lang::detect_system());
        for (pref, lang) in [("en", Lang::En), ("pt-BR", Lang::PtBr)] {
            settings.language = pref.into();
            assert_eq!(Lang::resolve(&settings.language), lang);
        }
    }

    #[test]
    fn agent_language() {
        let ctx = crate::tools::ToolCtx {
            prefs: Default::default(),
        };
        for (lang, name) in [(Lang::PtBr, "Brazilian Portuguese"), (Lang::En, "English")] {
            assert!(crate::agent::system_prompt(&ctx, lang)
                .contains(&format!("Reply in clear, natural {name}.")));
        }
    }
}
