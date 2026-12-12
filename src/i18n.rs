//! Sprachumschaltung Deutsch/Englisch.
//!
//! Die aktive Sprache ist prozessweit gespeichert, damit auch der Mail-Thread
//! seine Statusmeldungen in der richtigen Sprache erzeugt.

use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    De,
    En,
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::De => "de",
            Lang::En => "en",
        }
    }

    pub fn from_code(code: &str) -> Option<Lang> {
        match code.trim().to_ascii_lowercase().as_str() {
            "de" => Some(Lang::De),
            "en" => Some(Lang::En),
            _ => None,
        }
    }

    /// Name der Sprache in ihr selbst – so findet jeder seine Sprache.
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::De => "Deutsch",
            Lang::En => "English",
        }
    }
}

pub fn set(lang: Lang) {
    CURRENT.store(lang as u8, Ordering::Relaxed);
}

pub fn get() -> Lang {
    if CURRENT.load(Ordering::Relaxed) == Lang::En as u8 {
        Lang::En
    } else {
        Lang::De
    }
}

pub fn is_en() -> bool {
    get() == Lang::En
}

/// Fester Text: `tr!("Deutsch", "English")` → `&'static str`.
#[macro_export]
macro_rules! tr {
    ($de:literal, $en:literal $(,)?) => {
        if $crate::i18n::is_en() {
            $en
        } else {
            $de
        }
    };
}

/// Formatierter Text: `trf!("Konto {name}", "Account {name}")` → `String`.
#[macro_export]
macro_rules! trf {
    ($de:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::i18n::is_en() {
            format!($en $(, $arg)*)
        } else {
            format!($de $(, $arg)*)
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch_and_format() {
        set(Lang::En);
        let n = 3;
        assert_eq!(tr!("Hallo", "Hello"), "Hello");
        assert_eq!(trf!("{n} neu", "{n} new"), "3 new");
        set(Lang::De);
        assert_eq!(trf!("{} neu", "{} new", n), "3 neu");
        assert_eq!(Lang::from_code(" EN "), Some(Lang::En));
        assert_eq!(Lang::from_code("fr"), None);
    }
}
