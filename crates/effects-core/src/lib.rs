//! Platform-independent state, object logic, IPC protocol and licensing.

pub mod ipc;
pub mod objects;
pub mod screens;
pub mod wallpaper;

/// A rectangle in points, origin top-left, y down.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn intersects(&self, other: &Rect) -> bool {
        self.x < other.x + other.width
            && other.x < self.x + self.width
            && self.y < other.y + other.height
            && other.y < self.y + self.height
    }

    /// The same rectangle in coordinates whose origin is `origin`'s top-left corner.
    pub fn relative_to(&self, origin: &Rect) -> Rect {
        Rect::new(
            self.x - origin.x,
            self.y - origin.y,
            self.width,
            self.height,
        )
    }
}

/// How much snow falls: the flake count, and the share and opacity of the large, soft foreground
/// flakes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Density {
    pub flakes: u32,
    pub front_share: f32,
    pub front_alpha: f32,
}

/// Presets offered in the menu, lightest first.
pub const DENSITIES: [(&str, Density); 5] = [
    ("Very light", Density::new(700, 0.015, 0.12)),
    ("Light", Density::new(1500, 0.02, 0.14)),
    ("Moderate", Density::new(3000, 0.03, 0.18)),
    ("Heavy", Density::new(6000, 0.04, 0.20)),
    ("Very heavy", Density::new(12000, 0.05, 0.22)),
];

/// Index of "Light" in `DENSITIES`.
pub const DEFAULT_DENSITY: usize = 1;

impl Density {
    const fn new(flakes: u32, front_share: f32, front_alpha: f32) -> Self {
        Self {
            flakes,
            front_share,
            front_alpha,
        }
    }
}

/// How the wind blows: the strength of its swirl, and its steady drift to the right in points per
/// second at the height of a gust.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wind {
    pub swirl: f32,
    pub drift: f32,
}

/// Presets offered in the menu, calmest first; the last is a blizzard.
pub const WINDS: [(&str, Wind); 4] = [
    ("Calm", Wind::new(0.5, 2.0)),
    ("Breeze", Wind::new(1.5, 9.0)),
    ("Windy", Wind::new(3.0, 30.0)),
    ("Blizzard", Wind::new(5.0, 80.0)),
];

/// Index of "Breeze" in `WINDS`.
pub const DEFAULT_WIND: usize = 1;

impl Wind {
    const fn new(swirl: f32, drift: f32) -> Self {
        Self { swirl, drift }
    }
}

/// What the agent keeps between launches. Presets are stored by name, so reordering them keeps the
/// choice.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Settings {
    pub density: Option<String>,
    pub wind: Option<String>,
    /// Paused from the menu.
    pub paused: bool,
    /// Dock support through Accessibility.
    pub dock_support: bool,
    /// Windows catch no snow.
    pub keep_windows_clean: bool,
    /// Keys of the screens without snow.
    pub screens_off: Vec<String>,
    /// The first-run tour was shown.
    pub toured: bool,
    /// Our winter wallpaper is on, and what each screen showed before it.
    pub wallpaper: bool,
    pub wallpaper_before: wallpaper::Previous,
}

fn preset<T>(name: Option<&str>, presets: &[(&str, T)], default: usize) -> usize {
    name.and_then(|name| presets.iter().position(|(n, _)| *n == name))
        .unwrap_or(default)
}

impl Settings {
    /// Missing or unreadable settings fall back to the defaults.
    pub fn load(path: &std::path::Path) -> Self {
        load_json(path).unwrap_or_default()
    }

    pub fn save(&self, path: &std::path::Path) -> std::io::Result<()> {
        save_json(path, self)
    }

    /// Index into `DENSITIES`.
    pub fn density(&self) -> usize {
        preset(self.density.as_deref(), &DENSITIES, DEFAULT_DENSITY)
    }

    pub fn set_density(&mut self, index: usize) {
        self.density = Some(DENSITIES[index].0.to_owned());
    }

    /// Index into `WINDS`.
    pub fn wind(&self) -> usize {
        preset(self.wind.as_deref(), &WINDS, DEFAULT_WIND)
    }

    pub fn set_wind(&mut self, index: usize) {
        self.wind = Some(WINDS[index].0.to_owned());
    }
}

fn load_json<T: serde::de::DeserializeOwned>(path: &std::path::Path) -> Option<T> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// Writes beside the file and renames over it, so a crash never leaves it half written.
fn save_json(path: &std::path::Path, value: &impl serde::Serialize) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let partial = path.with_extension("partial");
    std::fs::write(&partial, serde_json::to_vec_pretty(value)?)?;
    std::fs::rename(partial, path)
}

/// An app window as the platform reports it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub id: u32,
    pub frame: Rect,
    /// When `frame` was read, in seconds on the reader's clock.
    pub seen: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_by_preset_name() {
        let path = std::env::temp_dir().join(format!("dw-settings-{}.json", std::process::id()));
        assert_eq!(Settings::load(&path).density(), DEFAULT_DENSITY);
        let mut settings = Settings::default();
        settings.set_density(3);
        settings.set_wind(3);
        settings.paused = true;
        settings.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("Heavy") && text.contains("Blizzard"));
        let loaded = Settings::load(&path);
        assert_eq!(
            (loaded.density(), loaded.wind(), loaded.paused),
            (3, 3, true)
        );
        std::fs::write(&path, "{\"density\": \"Heavy\"}").unwrap();
        let older = Settings::load(&path);
        assert_eq!(
            (older.density(), older.wind(), older.paused),
            (3, DEFAULT_WIND, false)
        );
        std::fs::write(&path, "{\"density\": \"Gone\"}").unwrap();
        assert_eq!(Settings::load(&path).density(), DEFAULT_DENSITY);
        std::fs::write(&path, "not json").unwrap();
        assert_eq!(Settings::load(&path), Settings::default());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn touching_edges_do_not_intersect() {
        let a = Rect::new(0.0, 0.0, 10.0, 10.0);
        assert!(!a.intersects(&Rect::new(10.0, 0.0, 5.0, 5.0)));
        assert!(a.intersects(&Rect::new(9.0, 9.0, 5.0, 5.0)));
    }
}
