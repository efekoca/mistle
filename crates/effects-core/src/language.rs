//! The code is written in English. Every text people read goes through [`tr`], which looks up its
//! Turkish by the English in `tr.json`. Both settings windows read the same file.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Language {
    #[default]
    #[serde(rename = "en")]
    English,
    #[serde(rename = "tr")]
    Turkish,
}

/// Each English text with its Turkish, as JSON.
pub const TURKISH: &str = include_str!("tr.json");

static WORDS: LazyLock<HashMap<String, String>> =
    LazyLock::new(|| serde_json::from_str(TURKISH).expect("tr.json holds pairs of texts"));
static IN_TURKISH: AtomicBool = AtomicBool::new(false);

impl Language {
    /// Speaks this language from now on, everywhere in the program.
    pub fn speak(self) {
        IN_TURKISH.store(self == Self::Turkish, Relaxed);
    }

    pub fn spoken() -> Self {
        if IN_TURKISH.load(Relaxed) {
            Self::Turkish
        } else {
            Self::English
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Turkish => "tr",
        }
    }

    /// `english` in this language, or as it is if nobody translated it.
    pub fn tr(self, english: &str) -> &str {
        match self {
            Self::English => english,
            Self::Turkish => WORDS.get(english).map_or(english, String::as_str),
        }
    }
}

/// Marks an English text that [`tr`] looks up later, where it is shown.
pub const fn word(english: &'static str) -> &'static str {
    english
}

/// `english` in the language the user chose.
pub fn tr(english: &str) -> &str {
    Language::spoken().tr(english)
}

/// [`tr`] with the values that belong where it says `{0}`, `{1}` and so on.
pub fn tr_with(english: &str, values: &[&dyn Display]) -> String {
    fill(tr(english), values)
}

fn fill(text: &str, values: &[&dyn Display]) -> String {
    let mut parts = text.split('{');
    let mut filled = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let (index, rest) = part.split_once('}').expect("a place ends with }");
        let index: usize = index.parse().expect("a place has a number");
        filled += &values[index].to_string();
        filled += rest;
    }
    filled
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_go_where_the_translation_wants_them() {
        assert_eq!(fill("{1} of {0}, {1}", &[&"a{0}", &2]), "2 of a{0}, 2");
        assert_eq!(fill("nothing to fill", &[]), "nothing to fill");
    }

    #[test]
    fn a_text_nobody_translated_stays_english() {
        assert_eq!(Language::Turkish.tr("no such text"), "no such text");
        assert_eq!(Language::English.tr("Cancel"), "Cancel");
    }

    #[test]
    fn a_profile_names_the_language_by_its_code() {
        for language in [Language::English, Language::Turkish] {
            let code = serde_json::to_value(language).unwrap();
            assert_eq!(code, language.code());
        }
    }
}
