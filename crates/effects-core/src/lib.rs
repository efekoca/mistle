//! Platform-independent state, object logic, IPC protocol and licensing.

pub mod ipc;
pub mod objects;
pub mod plow;
pub mod power;
pub mod screens;
pub mod tree;
pub mod visit;
pub mod visitor;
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

    pub fn contains(&self, [x, y]: [f64; 2]) -> bool {
        x >= self.x && x < self.x + self.width && y >= self.y && y < self.y + self.height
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
    ("Very light", Density::new(700, 0.005, 0.12)),
    ("Light", Density::new(1500, 0.007, 0.14)),
    ("Moderate", Density::new(3000, 0.010, 0.18)),
    ("Heavy", Density::new(6000, 0.012, 0.20)),
    ("Very heavy", Density::new(12000, 0.015, 0.22)),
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

pub const FRAME_RATES: [u32; 4] = [15, 20, 30, 60];
pub const DEFAULT_FPS: u32 = 30;

/// Strength of the scene animation when wallpaper motion is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase", try_from = "String")]
pub enum MotionLevel {
    Gentle,
    #[default]
    Natural,
    Vivid,
}

// Only string tokens are valid on the wire, including for unit variants.
impl TryFrom<String> for MotionLevel {
    type Error = &'static str;

    fn try_from(token: String) -> Result<Self, Self::Error> {
        match token.as_str() {
            "gentle" => Ok(Self::Gentle),
            "natural" => Ok(Self::Natural),
            "vivid" => Ok(Self::Vivid),
            _ => Err("unknown wallpaper motion level"),
        }
    }
}

// An unknown preference on disk must not discard wallpaper backups. IPC stays strict.
fn saved_preference<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned + Default,
{
    let value = serde::Deserialize::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

/// What the agent keeps between launches. Presets are stored by name, so reordering them keeps the
/// choice.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Settings {
    #[serde(deserialize_with = "saved_preference")]
    pub density: Option<String>,
    #[serde(deserialize_with = "saved_preference")]
    pub wind: Option<String>,
    #[serde(deserialize_with = "saved_preference")]
    pub fps: Option<u32>,
    /// Paused from the menu.
    #[serde(deserialize_with = "saved_preference")]
    pub paused: bool,
    /// Dock support through Accessibility.
    #[serde(deserialize_with = "saved_preference")]
    pub dock_support: bool,
    /// Windows catch no snow.
    #[serde(deserialize_with = "saved_preference")]
    pub keep_windows_clean: bool,
    /// Keys of the screens without snow.
    pub screens_off: Vec<String>,
    /// The first-run tour was shown.
    #[serde(deserialize_with = "saved_preference")]
    pub toured: bool,
    /// Our winter wallpaper is on, and what each screen showed before it.
    pub wallpaper: bool,
    #[serde(
        deserialize_with = "saved_preference",
        skip_serializing_if = "Option::is_none"
    )]
    pub wallpaper_scene: Option<String>,
    /// Motion is enabled until the user opts out.
    #[serde(
        deserialize_with = "saved_preference",
        skip_serializing_if = "Option::is_none"
    )]
    pub wallpaper_motion: Option<bool>,
    #[serde(
        deserialize_with = "saved_preference",
        skip_serializing_if = "Option::is_none"
    )]
    pub wallpaper_motion_level: Option<MotionLevel>,
    #[serde(
        deserialize_with = "saved_preference",
        skip_serializing_if = "Option::is_none"
    )]
    pub wallpaper_motion_details: Option<bool>,
    pub wallpaper_before: wallpaper::Previous,
    #[serde(
        deserialize_with = "saved_preference",
        skip_serializing_if = "Option::is_none"
    )]
    pub tree: Option<tree::Tree>,
    /// Separate from the decoration so older Home versions can still edit it.
    #[serde(
        deserialize_with = "saved_preference",
        skip_serializing_if = "Option::is_none"
    )]
    pub tree_size: Option<u16>,
    /// Only scheduled passes are a preference. A manual pass never survives a restart.
    #[serde(
        deserialize_with = "saved_preference",
        skip_serializing_if = "Option::is_none"
    )]
    pub snowplow_auto: Option<bool>,
}

fn preset<T>(name: Option<&str>, presets: &[(&str, T)], default: usize) -> usize {
    name.and_then(|name| presets.iter().position(|(n, _)| *n == name))
        .unwrap_or(default)
}

impl Settings {
    /// A writer needs to distinguish a new profile from an unreadable one.
    pub fn try_load(path: &std::path::Path) -> std::io::Result<Self> {
        load_json(path)
    }

    /// Missing or unreadable settings fall back to the defaults.
    pub fn load(path: &std::path::Path) -> Self {
        Self::try_load(path).unwrap_or_default()
    }

    pub fn save(&self, path: &std::path::Path) -> std::io::Result<()> {
        save_json(path, self)
    }

    pub fn tree(&self) -> tree::Tree {
        self.tree.unwrap_or_default()
    }

    pub fn tree_size(&self) -> u16 {
        self.tree_size
            .filter(|&p| tree::valid_size(p))
            .unwrap_or(100)
    }

    pub fn wallpaper_motion(&self) -> bool {
        self.wallpaper_motion.unwrap_or(true)
    }

    pub fn wallpaper_motion_level(&self) -> MotionLevel {
        self.wallpaper_motion_level.unwrap_or_default()
    }

    pub fn wallpaper_motion_details(&self) -> bool {
        self.wallpaper_motion_details.unwrap_or(false)
    }

    pub fn scene(&self) -> &str {
        self.wallpaper_scene
            .as_deref()
            .filter(|id| wallpaper::SCENES.contains(id))
            .unwrap_or(wallpaper::DEFAULT_SCENE)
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

    pub fn fps(&self) -> u32 {
        self.fps
            .filter(|fps| FRAME_RATES.contains(fps))
            .unwrap_or(DEFAULT_FPS)
    }

    pub fn set_fps(&mut self, fps: u32) {
        self.fps = Some(fps);
    }
}

fn load_json<T: serde::de::DeserializeOwned + Default>(
    path: &std::path::Path,
) -> std::io::Result<T> {
    use std::io::{Error, ErrorKind};
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(T::default()),
        Err(e) => return Err(e),
    };
    // Serde can also decode structs from positional arrays, which are not profile files.
    if bytes.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
        return Err(Error::new(
            ErrorKind::InvalidData,
            "Expected a JSON object.",
        ));
    }
    serde_json::from_slice(&bytes).map_err(|e| Error::new(ErrorKind::InvalidData, e))
}

/// Writes beside the file and renames over it, so a crash never leaves it half written.
fn save_json<T>(path: &std::path::Path, value: &T) -> std::io::Result<()>
where
    T: serde::Serialize + serde::de::DeserializeOwned + Default,
{
    // Runtime defaults are safe to use, but must never replace an unreadable record.
    load_json::<T>(path)?;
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
        settings.set_fps(60);
        settings.paused = true;
        settings.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("Heavy") && text.contains("Blizzard"));
        let loaded = Settings::load(&path);
        assert_eq!(
            (loaded.density(), loaded.wind(), loaded.fps(), loaded.paused),
            (3, 3, 60, true)
        );
        std::fs::write(&path, "{\"density\": \"Heavy\"}").unwrap();
        let older = Settings::load(&path);
        assert_eq!(
            (older.density(), older.wind(), older.fps(), older.paused),
            (3, DEFAULT_WIND, 30, false)
        );
        for fps in [45, 120] {
            std::fs::write(&path, format!(r#"{{"fps":{fps}}}"#)).unwrap();
            assert_eq!(Settings::load(&path).fps(), DEFAULT_FPS);
        }
        std::fs::write(&path, "{\"density\": \"Gone\"}").unwrap();
        assert_eq!(Settings::load(&path).density(), DEFAULT_DENSITY);
        std::fs::write(&path, "not json").unwrap();
        assert_eq!(Settings::load(&path), Settings::default());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_bad_preference_does_not_erase_unrelated_choices_or_restore_urls_on_save() {
        let path = std::env::temp_dir().join(format!("mistle-prefs-{}.json", std::process::id()));
        let base = serde_json::json!({
            "screens_off": ["unplugged"],
            "tree_size": 130,
            "wallpaper": true,
            "wallpaper_before": [["A", "file:///first.jpg"], ["unplugged", "file:///other.jpg"]]
        });
        let mut expected: Settings = serde_json::from_value(base.clone()).unwrap();
        expected.set_wind(2);
        for key in [
            "density",
            "wind",
            "fps",
            "paused",
            "dock_support",
            "keep_windows_clean",
            "toured",
            "wallpaper_scene",
            "wallpaper_motion",
        ] {
            let mut file = base.clone();
            file[key] = serde_json::json!({"bad": true});
            std::fs::write(&path, file.to_string()).unwrap();
            let mut loaded = Settings::load(&path);
            loaded.set_wind(2);
            loaded.save(&path).unwrap();
            assert_eq!(Settings::load(&path), expected, "{key}");
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn fallback_values_never_overwrite_a_damaged_profile() {
        let dir = std::env::temp_dir().join(format!("mistle-damaged-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let settings = dir.join("settings.json");
        let objects = dir.join("objects.json");
        for original in [
            r#"{"wallpaper_before":[["B","file:///original.jpg"]],"fps":"#,
            r#"{"wallpaper_before":[["B","file:///original.jpg"],["A"]]}"#,
            r#"{"wallpaper_before":[["B","file:///original.jpg"]],"screens_off":[1]}"#,
            r#"[]"#,
        ] {
            std::fs::write(&settings, original).unwrap();
            let mut loaded = Settings::load(&settings);
            loaded.toured = true;
            assert!(loaded.save(&settings).is_err(), "{original}");
            assert_eq!(std::fs::read_to_string(&settings).unwrap(), original);
        }
        for original in [
            r#"{"tree_x":{"B":247},"screens":{"A":["#,
            r#"{"tree_x":{"B":247},"screens":{"A":[{"x":101,"radii":null}]}}"#,
        ] {
            std::fs::write(&objects, original).unwrap();
            assert!(objects::Objects::load(&objects).save(&objects).is_err());
            let mut desks = objects::Desks::load(Some(settings.clone()));
            desks.desk("C", [800., 500.], |desk| desk.add(300.));
            assert!(desks.load_error().is_some());
            assert!(desks.to_save().is_none(), "{original}");
            assert_eq!(std::fs::read_to_string(&objects).unwrap(), original);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn missing_or_unknown_motion_level_keeps_other_settings_and_wallpaper_backups() {
        let mut file = serde_json::json!({
            "fps": 20,
            "wallpaper": true,
            "wallpaper_motion": false,
            "wallpaper_before": [["display", "file:///original.heic"]]
        });
        let old: Settings = serde_json::from_value(file.clone()).unwrap();
        assert_eq!(old.wallpaper_motion_level(), MotionLevel::Natural);
        assert!(
            serde_json::to_value(&old)
                .unwrap()
                .get("wallpaper_motion_level")
                .is_none()
        );
        for unknown in [serde_json::json!("future"), serde_json::json!(42)] {
            file["wallpaper_motion_level"] = unknown;
            let loaded: Settings = serde_json::from_value(file.clone()).unwrap();
            assert_eq!(loaded, old);
        }
    }

    #[test]
    fn touching_edges_do_not_intersect() {
        let a = Rect::new(0.0, 0.0, 10.0, 10.0);
        assert!(!a.intersects(&Rect::new(10.0, 0.0, 5.0, 5.0)));
        assert!(a.intersects(&Rect::new(9.0, 9.0, 5.0, 5.0)));
    }
}
