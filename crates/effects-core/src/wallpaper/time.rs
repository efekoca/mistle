//! Whether the wallpaper follows the clock, on desktops where Mistle changes the picture itself.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::schedule::TimeOfDay;
use crate::persistence;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WallpaperTime {
    #[default]
    Auto,
    Day,
    Night,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    mode: WallpaperTime,
}

fn file(settings: &Path) -> PathBuf {
    settings.with_file_name("wallpaper-time.json")
}

impl WallpaperTime {
    /// The time the wallpaper shows at `now`.
    pub fn at(self, now: TimeOfDay) -> TimeOfDay {
        let hour = |hour| TimeOfDay::from_hm(hour, 0).expect("an hour of the day");
        match self {
            Self::Auto => now,
            Self::Day => hour(12),
            Self::Night => hour(22),
        }
    }

    /// What was saved beside `settings`; the clock where nothing can be read.
    pub fn load(settings: &Path) -> Self {
        std::fs::read(file(settings))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Saved>(&bytes).ok())
            .map(|saved| saved.mode)
            .unwrap_or_default()
    }

    pub fn save(self, settings: &Path) -> io::Result<()> {
        persistence::replace(&file(settings), &serde_json::to_vec(&Saved { mode: self })?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_hour_ignores_the_clock_and_outlives_a_run() {
        let dir = std::env::temp_dir().join(format!("mistle-hour-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let settings = dir.join("settings.json");
        assert_eq!(WallpaperTime::load(&settings), WallpaperTime::Auto);
        let now = TimeOfDay::from_hm(3, 20).unwrap();
        for (mode, shown) in [
            (WallpaperTime::Day, "12:00"),
            (WallpaperTime::Night, "22:00"),
            (WallpaperTime::Auto, "03:20"),
        ] {
            mode.save(&settings).unwrap();
            assert_eq!(WallpaperTime::load(&settings), mode);
            assert_eq!(mode.at(now).to_string(), shown);
        }
        std::fs::write(file(&settings), r#"{"mode":"noon"}"#).unwrap();
        assert_eq!(WallpaperTime::load(&settings), WallpaperTime::Auto);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
