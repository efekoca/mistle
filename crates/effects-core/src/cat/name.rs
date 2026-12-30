use unicode_segmentation::UnicodeSegmentation;

use crate::{tr, tr_with};

pub const DEFAULT_CAT_NAME: &str = "Kiri";
pub const CAT_NAME_LIMIT: usize = 24;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "String")]
pub struct CatName(String);

impl CatName {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for CatName {
    type Error = String;

    fn try_from(value: String) -> Result<Self, String> {
        if value
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
        {
            return Err(tr("Use a single line without control characters.").into());
        }
        let name = value.trim();
        // A single grapheme can fill the entire state message with combining marks.
        if name.len() > 4096 || name.graphemes(true).nth(CAT_NAME_LIMIT).is_some() {
            return Err(tr_with("Use up to {0} characters.", &[&CAT_NAME_LIMIT]));
        }
        Ok(Self(
            if name.is_empty() {
                DEFAULT_CAT_NAME
            } else {
                name
            }
            .into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Settings, ipc::Command};

    #[test]
    fn counts_graphemes_after_trimming_unicode_spaces() {
        for unit in ["A", "ş", "e\u{301}", "🇹🇷", "🐈‍⬛", "👩🏽‍🚀", "👨‍👩‍👧‍👦"]
        {
            let full = unit.repeat(CAT_NAME_LIMIT);
            let padded = format!("\u{2003}{full}\u{a0}");
            assert_eq!(CatName::try_from(padded).unwrap().as_str(), full);
            assert!(CatName::try_from(full + unit).is_err());
        }
        for input in ["", "  ", "\u{3000}"] {
            assert_eq!(
                CatName::try_from(input.to_owned()).unwrap().as_str(),
                DEFAULT_CAT_NAME
            );
        }
    }

    #[test]
    fn malformed_names_are_rejected_over_ipc_and_ignored_on_disk() {
        for name in [
            "A\0B",
            "\tcat",
            "cat\n",
            "a\rb",
            "a\u{85}",
            "a\u{2028}",
            "\u{2029}",
            &"🐈".repeat(25),
            &format!("a{}", "\u{301}".repeat(32_700)),
        ] {
            let cmd = serde_json::json!({"type":"set_cat_name","name":name});
            assert!(Command::parse(&cmd.to_string()).is_err());
            let profile = serde_json::json!({"cat_name": name, "fps": 20});
            let settings: Settings = serde_json::from_value(profile).unwrap();
            assert_eq!(settings.cat_name(), DEFAULT_CAT_NAME);
            assert_eq!(settings.fps, Some(20));
        }
    }
}
