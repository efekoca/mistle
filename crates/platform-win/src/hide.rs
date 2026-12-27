//! "Hide Everything Else": the app windows, the desktop's icons and the taskbar go out of sight,
//! until Esc, the menu or an app that comes to the front brings them back.

#[cfg(windows)]
mod win;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
#[cfg(windows)]
pub(crate) use win::{active, end, follow, hears_esc, repair, start, taskbar_leaving};

/// What was put away besides the windows, kept in a file until it is back, in case we crash.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Touched {
    taskbar: bool,
    icons: bool,
}

impl Touched {
    fn save(self, marker: &Path) -> io::Result<()> {
        let Self { taskbar, icons } = self;
        effects_core::replace_file(
            marker,
            json!({ "taskbar": taskbar, "icons": icons })
                .to_string()
                .as_bytes(),
        )
    }

    fn load(marker: &Path) -> Option<Self> {
        let saved: Value = serde_json::from_slice(&fs::read(marker).ok()?).ok()?;
        Some(Self {
            taskbar: saved["taskbar"] == true,
            icons: saved["icons"] == true,
        })
    }
}

fn marker(settings: &Path) -> PathBuf {
    settings.with_file_name("hidden-desktop.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_put_away_is_remembered_beside_the_settings() {
        let dir = std::env::temp_dir().join(format!("mistle-hide-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let marker = marker(&dir.join("settings.json"));
        assert_eq!(marker, dir.join("hidden-desktop.json"));
        assert_eq!(Touched::load(&marker), None);
        for (taskbar, icons) in [(true, true), (true, false), (false, true)] {
            let touched = Touched { taskbar, icons };
            touched.save(&marker).unwrap();
            assert_eq!(Touched::load(&marker), Some(touched));
        }
        // A failed second Hide must leave the previous repair instructions intact.
        fs::create_dir(marker.with_extension("partial")).unwrap();
        assert!(Touched::default().save(&marker).is_err());
        assert!(Touched::load(&marker).unwrap().icons);
        fs::write(&marker, "{").unwrap();
        assert_eq!(Touched::load(&marker), None);
        fs::remove_dir_all(&dir).unwrap();
    }
}
