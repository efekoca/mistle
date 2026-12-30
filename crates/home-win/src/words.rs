//! The language of the window and of its page.

use std::fs;
use std::path::Path;

use effects_core::Language;
use serde::Deserialize;

use crate::client::ClientState;

#[derive(Default, Deserialize)]
struct Saved {
    #[serde(default)]
    language: Language,
}

/// Speaks the language in the agent's settings, until the agent itself is heard.
pub fn speak_saved(folder: &Path) {
    let saved = fs::read(folder.join("settings.json"));
    let saved = saved
        .ok()
        .and_then(|text| serde_json::from_slice(&text).ok());
    let Saved { language } = saved.unwrap_or_default();
    language.speak();
}

/// Speaks the language the agent speaks now.
pub fn speak_as(agent: &ClientState) {
    if let Some(language) = agent.last_state().and_then(|state| state.language) {
        language.speak();
    }
}

/// What `js/words.js` finds: the language to start in, and the Turkish texts as an object.
pub fn script(turkish: &str) -> String {
    let language = Language::spoken().code();
    format!("globalThis.mistleWords = {{ language: \"{language}\", turkish: {turkish} }};\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_language_comes_from_the_settings_beside_everything_else_in_them() {
        let saved = |text: &str| serde_json::from_str::<Saved>(text).unwrap().language;
        assert_eq!(
            saved(r#"{"paused":true,"language":"tr"}"#),
            Language::Turkish
        );
        assert_eq!(saved(r#"{"paused":true}"#), Language::English);
    }
}
