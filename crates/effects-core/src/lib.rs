//! Platform-independent state, object logic and IPC protocol.

#![forbid(unsafe_code)]

pub mod cat;
pub mod crash;
pub mod effects_break;
pub mod hesper_schedule;
pub mod ipc;
mod lane;
pub mod language;
pub mod memory;
pub mod objects;
pub mod panel;
mod persistence;
pub mod plow;
pub mod power;
pub mod preview;
pub mod profile;
pub mod recipe;
pub mod retry;
pub mod rig;
pub mod screens;
pub mod star_path;
pub mod tree;
pub mod visit;
pub mod visitor;
pub mod wallpaper;
pub mod weather;

pub use language::{Language, tr, tr_with, word};
pub use persistence::{replace as replace_file, write_beside};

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

    /// Everything about it `by` times as large, its distance from the origin too.
    pub fn scaled(self, by: f64) -> Rect {
        Rect::new(self.x * by, self.y * by, self.width * by, self.height * by)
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

/// Whether a window this size gets a pile; tooltips, palettes and the like don't.
pub fn catches_snow(frame: &Rect) -> bool {
    frame.width >= 120.0 && frame.height >= 60.0
}

/// Snow-catching window slots per screen (matches `DOCK - 1` in `effects-render`).
pub const MAX_SNOW_WINDOWS: usize = 14;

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
    (word("Very light"), Density::new(140, 0.0, 0.0)),
    (word("Light"), Density::new(1500, 0.007, 0.14)),
    (word("Moderate"), Density::new(3000, 0.010, 0.18)),
    (word("Heavy"), Density::new(6000, 0.012, 0.20)),
    (word("Very heavy"), Density::new(12000, 0.015, 0.22)),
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
    (word("Calm"), Wind::new(0.5, 2.0)),
    (word("Breeze"), Wind::new(1.5, 9.0)),
    (word("Windy"), Wind::new(3.0, 30.0)),
    (word("Blizzard"), Wind::new(5.0, 80.0)),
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

pub const DEFAULT_WINDOW_SNOW: u8 = 30;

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

/// When the tree, snowballs and snowmen appear in front of application windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase", try_from = "String")]
pub enum ObjectLayer {
    #[default]
    Behind,
    Moving,
    Front,
}

impl TryFrom<String> for ObjectLayer {
    type Error = &'static str;

    fn try_from(token: String) -> Result<Self, Self::Error> {
        match token.as_str() {
            "behind" => Ok(Self::Behind),
            "moving" => Ok(Self::Moving),
            "front" => Ok(Self::Front),
            _ => Err("unknown object layer"),
        }
    }
}

/// Applied to all two- and three-ball stacks without changing the saved balls.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case", try_from = "String")]
pub enum SnowmanStyle {
    Plain,
    #[default]
    TopHat,
    Beanie,
}

impl TryFrom<String> for SnowmanStyle {
    type Error = &'static str;

    fn try_from(token: String) -> Result<Self, Self::Error> {
        match token.as_str() {
            "plain" => Ok(Self::Plain),
            "top_hat" => Ok(Self::TopHat),
            "beanie" => Ok(Self::Beanie),
            _ => Err("unknown snowman style"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase", try_from = "String")]
pub enum FlakeMode {
    Natural,
    #[default]
    Subtle,
    Rich,
}

impl TryFrom<String> for FlakeMode {
    type Error = &'static str;

    fn try_from(token: String) -> Result<Self, Self::Error> {
        match token.as_str() {
            "natural" => Ok(Self::Natural),
            "subtle" => Ok(Self::Subtle),
            "rich" => Ok(Self::Rich),
            _ => Err("unknown flake mode"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase", try_from = "String")]
pub enum FlakeSize {
    #[default]
    Small,
    Medium,
}

impl TryFrom<String> for FlakeSize {
    type Error = &'static str;

    fn try_from(token: String) -> Result<Self, Self::Error> {
        match token.as_str() {
            "small" => Ok(Self::Small),
            "medium" => Ok(Self::Medium),
            _ => Err("unknown flake size"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase", try_from = "String")]
pub enum CatCoat {
    #[default]
    Ginger,
    Grey,
    Black,
    White,
}

impl TryFrom<String> for CatCoat {
    type Error = &'static str;

    fn try_from(token: String) -> Result<Self, Self::Error> {
        match token.as_str() {
            "ginger" => Ok(Self::Ginger),
            "grey" => Ok(Self::Grey),
            "black" => Ok(Self::Black),
            "white" => Ok(Self::White),
            _ => Err("unknown cat coat"),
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
    pub language: Language,
    #[serde(deserialize_with = "saved_preference")]
    pub density: Option<String>,
    #[serde(deserialize_with = "saved_preference")]
    pub wind: Option<String>,
    /// How much of `wind` blows after Keep Steady froze the breeze; `None` is full strength.
    #[serde(
        deserialize_with = "saved_preference",
        skip_serializing_if = "Option::is_none"
    )]
    pub wind_share: Option<f32>,
    /// Snow falls until the user turns it off; `density` is kept meanwhile.
    #[serde(
        deserialize_with = "saved_preference",
        skip_serializing_if = "Option::is_none"
    )]
    pub snowfall: Option<bool>,
    /// Snow and wind come and go by themselves instead of following `density` and `wind`.
    #[serde(deserialize_with = "saved_preference")]
    pub automatic_weather: bool,
    #[serde(deserialize_with = "saved_preference")]
    pub fps: Option<u32>,
    /// An indefinite manual pause, independent of any break.
    #[serde(deserialize_with = "saved_preference")]
    pub paused: bool,
    #[serde(
        deserialize_with = "saved_preference",
        skip_serializing_if = "Option::is_none"
    )]
    pub effects_break: Option<effects_break::EffectsBreak>,
    /// Dock support through Accessibility.
    #[serde(deserialize_with = "saved_preference")]
    pub dock_support: bool,
    /// Windows catch no snow.
    #[serde(deserialize_with = "saved_preference")]
    pub keep_windows_clean: bool,
    /// Percent of the falling snow that shows in front of windows.
    #[serde(
        deserialize_with = "saved_preference",
        skip_serializing_if = "Option::is_none"
    )]
    pub window_snow: Option<u8>,
    /// Keys of the screens without snow.
    pub screens_off: Vec<String>,
    #[serde(skip_serializing_if = "screens::DisplayKeys::is_empty")]
    pub display_keys: screens::DisplayKeys,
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
    #[serde(
        deserialize_with = "saved_preference",
        skip_serializing_if = "Option::is_none"
    )]
    pub tree_gifts: Option<tree::TreeGifts>,
    /// Separate from the decoration so older Home versions can still edit it.
    #[serde(
        deserialize_with = "saved_preference",
        skip_serializing_if = "Option::is_none"
    )]
    pub tree_size: Option<u16>,
    #[serde(
        deserialize_with = "saved_preference",
        skip_serializing_if = "Option::is_none"
    )]
    pub object_layer: Option<ObjectLayer>,
    #[serde(
        deserialize_with = "saved_preference",
        skip_serializing_if = "Option::is_none"
    )]
    pub snowman_style: Option<SnowmanStyle>,
    #[serde(
        deserialize_with = "saved_preference",
        skip_serializing_if = "Option::is_none"
    )]
    pub flake_mode: Option<FlakeMode>,
    #[serde(
        deserialize_with = "saved_preference",
        skip_serializing_if = "Option::is_none"
    )]
    pub flake_size: Option<FlakeSize>,
    /// Only scheduled passes are a preference. A manual pass never survives a restart.
    #[serde(
        deserialize_with = "saved_preference",
        skip_serializing_if = "Option::is_none"
    )]
    pub snowplow_auto: Option<bool>,
    #[serde(
        deserialize_with = "saved_preference",
        skip_serializing_if = "Option::is_none"
    )]
    pub hesper_auto: Option<bool>,
    #[serde(
        deserialize_with = "saved_preference",
        skip_serializing_if = "Option::is_none"
    )]
    pub cat_enabled: Option<bool>,
    #[serde(
        deserialize_with = "saved_preference",
        skip_serializing_if = "Option::is_none"
    )]
    pub cozy_box: Option<bool>,
    #[serde(
        deserialize_with = "saved_preference",
        skip_serializing_if = "Option::is_none"
    )]
    pub cat_purr: Option<bool>,
    #[serde(
        deserialize_with = "saved_preference",
        skip_serializing_if = "Option::is_none"
    )]
    pub cat_size: Option<u16>,
    #[serde(
        deserialize_with = "saved_preference",
        skip_serializing_if = "Option::is_none"
    )]
    pub cat_coat: Option<CatCoat>,
    #[serde(
        deserialize_with = "saved_preference",
        skip_serializing_if = "Option::is_none"
    )]
    pub cat_name: Option<cat::CatName>,
}

fn preset<T>(name: Option<&str>, presets: &[(&str, T)], default: usize) -> usize {
    name.and_then(|name| presets.iter().position(|(n, _)| *n == name))
        .unwrap_or(default)
}

impl Settings {
    /// A writer needs to distinguish a new profile from an unreadable one.
    pub fn try_load(path: &std::path::Path) -> std::io::Result<Self> {
        Self::try_load_with_dock_default(path, false)
    }

    pub fn try_load_with_dock_default(
        path: &std::path::Path,
        dock_default: bool,
    ) -> std::io::Result<Self> {
        persistence::load_settings(path, false, dock_default)
    }

    /// Once the agent owns the profile, restore a verified backup and archive a bad original.
    pub fn recover(path: &std::path::Path) -> std::io::Result<Self> {
        Self::recover_with_dock_default(path, false)
    }

    pub fn recover_with_dock_default(
        path: &std::path::Path,
        dock_default: bool,
    ) -> std::io::Result<Self> {
        persistence::load_settings(path, true, dock_default)
    }

    /// Use defaults only if neither copy is usable.
    pub fn load(path: &std::path::Path) -> Self {
        Self::load_with_dock_default(path, false)
    }

    pub fn load_with_dock_default(path: &std::path::Path, dock_default: bool) -> Self {
        Self::try_load_with_dock_default(path, dock_default).unwrap_or_else(|_| Self {
            dock_support: dock_default,
            ..Self::default()
        })
    }

    pub fn save(&self, path: &std::path::Path) -> std::io::Result<()> {
        persistence::save(path, self)
    }

    pub fn tree(&self) -> tree::Tree {
        self.tree.unwrap_or_default()
    }

    pub fn tree_gifts(&self) -> tree::TreeGifts {
        self.tree_gifts.unwrap_or_default()
    }

    pub fn tree_size(&self) -> u16 {
        self.tree_size
            .filter(|&p| tree::valid_size(p))
            .unwrap_or(100)
    }

    pub fn window_snow(&self) -> u8 {
        self.window_snow
            .filter(|&percent| percent <= 100)
            .unwrap_or(DEFAULT_WINDOW_SNOW)
    }

    pub fn object_layer(&self) -> ObjectLayer {
        self.object_layer.unwrap_or_default()
    }

    pub fn snowman_style(&self) -> SnowmanStyle {
        self.snowman_style.unwrap_or_default()
    }

    pub fn flake_mode(&self) -> FlakeMode {
        self.flake_mode.unwrap_or_default()
    }

    pub fn flake_size(&self) -> FlakeSize {
        self.flake_size.unwrap_or_default()
    }

    pub fn cat_enabled(&self) -> bool {
        self.cat_enabled.unwrap_or(true)
    }

    pub fn cozy_box(&self) -> bool {
        self.cozy_box.unwrap_or(false)
    }

    pub fn cat_purr(&self) -> bool {
        self.cat_purr.unwrap_or(false)
    }

    /// Of the cat and the Cozy Box, in percent.
    pub fn cat_size(&self) -> u16 {
        self.cat_size.filter(|&p| cat::valid_size(p)).unwrap_or(100)
    }

    pub fn cat_coat(&self) -> CatCoat {
        self.cat_coat.unwrap_or_default()
    }

    pub fn cat_name(&self) -> &str {
        self.cat_name
            .as_ref()
            .map_or(cat::DEFAULT_CAT_NAME, cat::CatName::as_str)
    }

    pub fn cat_label(&self) -> String {
        tr_with("{0}, cat", &[&self.cat_name()])
    }

    pub fn hesper_auto(&self) -> bool {
        self.hesper_auto.unwrap_or(true)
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

    pub fn snowfall(&self) -> bool {
        self.snowfall.unwrap_or(true)
    }

    /// Choosing the weather by hand ends the automatic one.
    pub fn set_density(&mut self, index: usize) {
        self.density = Some(DENSITIES[index].0.to_owned());
        self.snowfall = None;
        self.automatic_weather = false;
    }

    /// Index into `WINDS`.
    pub fn wind(&self) -> usize {
        preset(self.wind.as_deref(), &WINDS, DEFAULT_WIND)
    }

    pub fn set_wind(&mut self, index: usize) {
        self.wind = Some(WINDS[index].0.to_owned());
        self.wind_share = None;
        self.automatic_weather = false;
    }

    /// The share Keep Steady froze, while a wind is chosen.
    pub fn held_share(&self) -> Option<f32> {
        self.wind.as_ref()?;
        self.wind_share.filter(|s| (0.0..=1.0).contains(s))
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
        assert_eq!(Settings::load(&path), settings);
        std::fs::remove_file(path.with_extension("bak")).unwrap();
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
            "window_snow",
            "object_layer",
            "snowman_style",
            "flake_mode",
            "flake_size",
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
        std::fs::remove_file(path.with_extension("bak")).unwrap();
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
    fn missing_or_unknown_object_layer_keeps_other_settings_and_wallpaper_backups() {
        let mut file = serde_json::json!({
            "tree_size": 125,
            "wallpaper_before": [["display", "file:///original.heic"]]
        });
        let old: Settings = serde_json::from_value(file.clone()).unwrap();
        assert_eq!(old.object_layer(), ObjectLayer::Behind);
        let saved = serde_json::to_value(&old).unwrap();
        assert!(saved.get("object_layer").is_none());
        for bad in [serde_json::json!("future"), serde_json::json!(42)] {
            file["object_layer"] = bad;
            let loaded: Settings = serde_json::from_value(file.clone()).unwrap();
            assert_eq!(loaded, old);
        }
    }

    #[test]
    fn older_or_unknown_window_snow_falls_back_and_keeps_the_other_settings() {
        let mut file = serde_json::json!({ "tree_size": 125 });
        let old: Settings = serde_json::from_value(file.clone()).unwrap();
        assert_eq!(old.window_snow(), DEFAULT_WINDOW_SNOW);
        assert!(
            serde_json::to_value(&old)
                .unwrap()
                .get("window_snow")
                .is_none()
        );
        for bad in [
            serde_json::json!("full"),
            serde_json::json!("soft"),
            serde_json::json!("off"),
            serde_json::json!(-5),
            serde_json::json!(30.5),
            serde_json::json!(300),
            serde_json::json!(true),
        ] {
            file["window_snow"] = bad;
            let loaded: Settings = serde_json::from_value(file.clone()).unwrap();
            assert_eq!(loaded, old, "{file}");
        }
        for (saved, shown) in [
            (0, 0),
            (7, 7),
            (100, 100),
            (101, DEFAULT_WINDOW_SNOW),
            (255, DEFAULT_WINDOW_SNOW),
        ] {
            file["window_snow"] = saved.into();
            let loaded: Settings = serde_json::from_value(file.clone()).unwrap();
            assert_eq!(loaded.window_snow(), shown, "{file}");
            assert_eq!(loaded.tree_size(), 125);
        }
    }

    #[test]
    fn flake_preferences_fall_back_independently_in_saved_settings() {
        let mut file = serde_json::json!({
            "density": "Heavy",
            "wallpaper": true,
            "wallpaper_before": [["display", "file:///original.heic"]]
        });
        let old: Settings = serde_json::from_value(file.clone()).unwrap();
        assert_eq!(old.flake_mode(), FlakeMode::Subtle);
        assert_eq!(old.flake_size(), FlakeSize::Small);
        let saved = serde_json::to_value(&old).unwrap();
        assert!(saved.get("flake_mode").is_none());
        assert!(saved.get("flake_size").is_none());

        file["flake_mode"] = "future".into();
        file["flake_size"] = "medium".into();
        let loaded: Settings = serde_json::from_value(file.clone()).unwrap();
        assert_eq!(
            loaded,
            Settings {
                flake_size: Some(FlakeSize::Medium),
                ..old.clone()
            }
        );

        file["flake_mode"] = "rich".into();
        file["flake_size"] = "future".into();
        let loaded: Settings = serde_json::from_value(file).unwrap();
        assert_eq!(
            loaded,
            Settings {
                flake_mode: Some(FlakeMode::Rich),
                ..old
            }
        );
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
