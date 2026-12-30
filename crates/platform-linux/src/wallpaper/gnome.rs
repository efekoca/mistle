//! GNOME's desktop: one picture for all screens, and another one while its style is dark.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use std::sync::{Mutex, PoisonError};

#[cfg(target_os = "linux")]
use effects_core::{tr_with, word};

#[cfg(target_os = "linux")]
use super::{Desk, Shell};
use super::{Look, PICTURE};

const SCHEMA: &str = "org.gnome.desktop.background";
const KEYS: [&str; 3] = ["picture-uri", "picture-uri-dark", "picture-options"];
/// GNOME's way to fill the screen and crop what is over.
const FILL: &str = "zoom";

#[derive(Default)]
pub struct Gnome {
    /// The largest screen, for which the picture is chosen.
    screen: Mutex<Option<[f64; 4]>>,
}

impl Gnome {
    pub fn see(&self, screens: impl Iterator<Item = [f64; 4]>) {
        let largest = screens.max_by(|a, b| (a[2] * a[3]).total_cmp(&(b[2] * b[3])));
        *self.screen.lock().unwrap_or_else(PoisonError::into_inner) = largest;
    }
}

/// A text the way `gsettings` tells and takes it.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'"))
}

fn unquoted(told: &str) -> String {
    let told = told.trim();
    let mut inside = told.chars();
    // It takes the other quotes where there is one of these inside.
    if !(told.len() > 1 && told.starts_with(['\'', '"']) && inside.next() == inside.next_back()) {
        return told.into();
    }
    let mut text = String::new();
    while let Some(c) = inside.next() {
        text.extend(if c == '\\' { inside.next() } else { Some(c) });
    }
    text
}

fn look([image, dark, fill]: [String; 3]) -> Look {
    Look {
        plugin: PICTURE.into(),
        dark: Some(dark).filter(|dark| *dark != image),
        image,
        fill,
    }
}

/// What to set for `look`, in the order of `KEYS`.
fn values(look: &Look) -> [&str; 3] {
    let dark = look.dark.as_deref().unwrap_or(&look.image);
    [&look.image, dark, &look.fill]
}

#[cfg(target_os = "linux")]
impl Shell for Gnome {
    fn fill(&self) -> &'static str {
        FILL
    }

    fn settings(&self) -> &'static str {
        word("Settings")
    }

    fn desks(&self) -> Result<Vec<Desk>, String> {
        let mut told = KEYS.map(|key| crate::gnome::gsettings(&["get", SCHEMA, key]));
        if let Some(Err(e)) = told.iter_mut().find(|t| t.is_err()) {
            return Err(tr_with("GNOME didn’t say what the wallpaper is. {0}", &[e]));
        }
        let told = told.map(|told| unquoted(&told.unwrap_or_default()));
        Ok(vec![Desk {
            id: 0,
            look: look(told),
            at: *self.screen.lock().unwrap_or_else(PoisonError::into_inner),
            everywhere: true,
        }])
    }

    fn dress(&self, _id: u32, look: &Look) -> Result<(), String> {
        for (key, value) in KEYS.into_iter().zip(values(look)) {
            crate::gnome::gsettings(&["set", SCHEMA, key, &quoted(value)])
                .map_err(|e| tr_with("GNOME couldn’t change the wallpaper. {0}", &[&e]))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_survives_the_way_through_gsettings() {
        for text in ["file:///a%20b.jpg", "", "it's", "a\\b", "say \"no\""] {
            assert_eq!(unquoted(&quoted(text)), text);
        }
        assert_eq!(unquoted("\"file:///it's.jpg\"\n"), "file:///it's.jpg");
        assert_eq!(unquoted("'"), "'");
    }

    #[test]
    fn the_picture_for_the_dark_style_counts_only_where_it_is_another_one() {
        let told = |dark: &str| ["file:///a", dark, "zoom"].map(str::to_owned);
        for (dark, own) in [("file:///a", None), ("file:///b", Some("file:///b"))] {
            let look = look(told(dark));
            assert_eq!(look.dark.as_deref(), own);
            assert_eq!(values(&look), ["file:///a", dark, "zoom"]);
            let kept: Look = serde_json::from_str(&look.text()).unwrap();
            assert_eq!(kept, look);
        }
    }

    #[test]
    fn the_largest_screen_decides() {
        let gnome = Gnome::default();
        let [small, large] = [[0.0, 0.0, 1280.0, 800.0], [1280.0, 0.0, 1920.0, 1080.0]];
        gnome.see([small, large].into_iter());
        assert_eq!(*gnome.screen.lock().unwrap(), Some(large));
        gnome.see(std::iter::empty());
        assert_eq!(*gnome.screen.lock().unwrap(), None);
    }
}
