//! What the page says on Linux where its words are Windows'. Longer phrases come first.

use std::borrow::Cow;
use std::sync::LazyLock;

const WORDS: [(&str, &str); 28] = [
    (
        "No internet access, no telemetry, no screen recording, and no keyboard monitoring.",
        "No telemetry, no screen recording, and no keyboard monitoring.",
    ),
    (
        "Settings and optional crash reports stay in your app data folder on this PC. Nothing leaves it.",
        "Settings and optional crash reports stay in your home folder. Checking for updates sends nothing but Mistle’s version, and you can turn it off.",
    ),
    (
        "You can now uninstall it from Windows Settings, Apps, Installed apps.",
        "You can now remove it with your software manager, or delete its AppImage.",
    ),
    (
        "You can now uninstall it from Windows Settings → Apps → Installed apps.",
        "You can now remove it with your software manager.",
    ),
    (
        "Or right-click Mistle in the Start menu and select Uninstall.",
        "If you use the AppImage, delete the file.",
    ),
    (
        "right-click Mistle in the Start menu → Uninstall, or open Settings → Apps → Installed apps.",
        "remove Mistle with your software manager, or delete its AppImage.",
    ),
    (
        "Check Mistle under Settings → Apps → Startup.",
        "Check Mistle in System Settings → Autostart.",
    ),
    (
        "Turning it off brings a slideshow or Windows Spotlight back as a still picture.",
        "Turning it off brings your own wallpaper back.",
    ),
    (
        "Couldn’t open Windows Startup Apps settings. Open Settings → Apps → Startup manually.",
        "Couldn’t open System Settings. Open Autostart there yourself.",
    ),
    (
        "Windows Startup is disabled or awaiting approval. Turn on Mistle in Settings → Apps → Startup.",
        "Mistle isn’t allowed to start by itself. Turn it on in System Settings → Autostart.",
    ),
    ("Open Startup Apps", "Open Autostart"),
    (
        "Waiting for Windows to confirm",
        "Waiting for the desktop to confirm",
    ),
    (
        "along the top edge of the Windows taskbar and adjusts automatically when the taskbar auto-hides or moves.",
        "along the top edge of the panel and adjusts when the panel moves.",
    ),
    ("the Windows taskbar", "the panel"),
    (
        "The taskbar stays accessible.",
        "The panel stays accessible.",
    ),
    ("the taskbar", "the panel"),
    ("Taskbar Support", "Panel Support"),
    ("Windows & Taskbar", "Windows & Panel"),
    ("Window & taskbar layout", "Window & panel layout"),
    ("Windows tells Mistle", "The desktop tells Mistle"),
    ("the Windows clipboard", "the clipboard"),
    ("Windows Power Saver", "Power Save mode"),
    ("in Power Saver", "in Power Save mode"),
    ("while Power Saver or", "while Power Save mode or"),
    ("when you sign in to Windows", "when you log in"),
    ("in File Explorer", "in the file manager"),
    (
        "while your PC is on battery",
        "while your computer is on battery",
    ),
    ("Mistle Home for Windows", "Mistle Home"),
];

/// The Turkish of what only this page says.
pub const TURKISH: &str = include_str!("tr.json");

/// And in GNOME, which has docks where Plasma has panels, and a top bar in place of the tray.
const IN_GNOME: [(&str, &str); 11] = [
    (
        "the top edge of the panel",
        "the top edge of a dock at the bottom of the screen",
    ),
    ("when the panel moves", "when the dock moves"),
    ("The panel stays", "The dock stays"),
    ("the panel", "the dock"),
    ("Panel Support", "Dock Support"),
    ("Windows & Panel", "Windows & Dock"),
    ("the tray icon", "the icon in the top bar"),
    ("the system tray", "the top bar"),
    ("System Tray", "Top Bar"),
    (
        "If you use the AppImage, delete the file.",
        "If you use the AppImage, delete the file. Without Mistle its GNOME extension does nothing; you can remove it in the Extensions app.",
    ),
    (
        "with your software manager, or delete its AppImage.",
        "with your software manager, or delete its AppImage. You can remove its GNOME extension in the Extensions app.",
    ),
];

pub fn here(text: &str) -> Cow<'_, str> {
    static GNOME: LazyLock<bool> = LazyLock::new(|| {
        let desktops = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        desktops
            .split(':')
            .any(|name| name.eq_ignore_ascii_case("GNOME"))
    });
    told(text, *GNOME)
}

fn told(text: &str, gnome: bool) -> Cow<'_, str> {
    let more = IN_GNOME.iter().filter(|_| gnome);
    let words = WORDS.iter().chain(more);
    words.fold(text.into(), |text: Cow<'_, str>, (there, here)| {
        if text.contains(there) {
            text.replace(there, here).into()
        } else {
            text
        }
    })
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::*;
    use crate::page::sources;

    #[test]
    fn every_phrase_is_still_on_the_page() {
        let words: Vec<_> = WORDS.iter().chain(&IN_GNOME).collect();
        for (i, (there, _)) in words.iter().enumerate() {
            let found = sources().any(|(_, text)| {
                let before = words[..i].iter();
                let text = before.fold(text.to_owned(), |t, (a, b)| t.replace(a, b));
                text.contains(there)
            });
            assert!(found, "the page no longer says: {there}");
        }
    }

    #[test]
    fn gnomes_page_knows_no_panel_and_no_tray() {
        for (name, text) in sources() {
            let shown = told(text, true);
            for word in [
                "the panel",
                "Panel Support",
                " tray",
                " Tray",
                "KWin",
                "Plasma",
            ] {
                assert!(!shown.contains(word), "{name}: {word}");
            }
        }
    }

    #[test]
    fn the_page_is_turkish_here_too() {
        let table = |text| serde_json::from_str::<BTreeMap<String, String>>(text).unwrap();
        let (everywhere, only_here) = (table(effects_core::language::TURKISH), table(TURKISH));
        let mut said = BTreeSet::new();
        for english in everywhere.keys() {
            let quoted = serde_json::to_string(english).unwrap();
            if !sources().any(|(_, text)| text.contains(&quoted)) {
                continue;
            }
            for (gnome, theirs) in [(false, "Dock"), (true, "tepsisi")] {
                let english = told(english, gnome).into_owned();
                let turkish = everywhere.get(&english).or_else(|| only_here.get(&english));
                let turkish = turkish.unwrap_or_else(|| panic!("no Turkish for {english}"));
                for word in ["Windows", "örev çubuğu", "Başlat menüsü", "Gezgini", theirs] {
                    assert!(!turkish.contains(word), "{turkish}");
                }
                if !everywhere.contains_key(&english) {
                    said.insert(english);
                }
            }
        }
        assert_eq!(said, only_here.into_keys().collect());
    }

    /// Words that are Windows' own, in what a line shows; names in the code don't count.
    #[test]
    fn nothing_on_the_page_speaks_of_windows_the_system() {
        const OURS: [&str; 2] = ["Keep Windows Clean", "Windows & Panel"];
        const THEIRS: [&str; 8] = [
            "taskbar",
            "Taskbar",
            "Start menu",
            "Explorer",
            "Startup",
            "Installed apps",
            "Power Saver",
            "Windows",
        ];
        for (name, text) in sources().filter(|(name, _)| name.ends_with(".js")) {
            let text = here(text);
            for line in text.lines().map(str::trim) {
                if ["*", "/*", "//"].iter().any(|mark| line.starts_with(mark)) {
                    continue;
                }
                let quote = |c| matches!(c, '"' | '`');
                let (Some(from), Some(to)) = (line.find(quote), line.rfind(quote)) else {
                    continue;
                };
                let mut said = line[from..to].to_owned();
                for phrase in OURS {
                    said = said.replace(phrase, "");
                }
                let mut words = THEIRS.iter();
                let whole = |word: &&&str| {
                    said.match_indices(**word).any(|(at, found)| {
                        let around = [
                            said[..at].chars().next_back(),
                            said[at + found.len()..].chars().next(),
                        ];
                        let joins = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
                        !around.into_iter().flatten().any(joins)
                    })
                };
                assert_eq!(words.find(whole), None, "{name}: {line}");
            }
        }
    }
}
