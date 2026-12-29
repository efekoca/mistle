//! Which wallpaper file suits a screen, and what each screen showed before ours.

pub mod change;
pub mod library;
pub mod motion;
pub mod schedule;
pub mod skein;
pub mod time;

use std::path::Path;

/// Scene IDs are also the file stems in the bundle and the values on the wire.
pub const SCENES: [&str; 4] = [
    "alpine-village",
    "pine-valley",
    "aurora-fjord",
    "lantern-bridge",
];
pub const DEFAULT_SCENE: &str = "aurora-fjord";

/// Stable shader codes, independent of the order in the gallery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum MotionScene {
    AuroraFjord = 0,
    AlpineVillage = 1,
    PineValley = 2,
    LanternBridge = 3,
}

impl MotionScene {
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "aurora-fjord" => Some(Self::AuroraFjord),
            "alpine-village" => Some(Self::AlpineVillage),
            "pine-valley" => Some(Self::PineValley),
            "lantern-bridge" => Some(Self::LanternBridge),
            _ => None,
        }
    }
}

/// Seconds in which full light turns to none when a wallpaper moves to its next hour.
const TURN: f64 = 4.0;

/// What the painted hour of a wallpaper leaves for the motion layer to light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// Lamps, windows, the lighthouse and the aurora: off in the bright frames.
    pub lamps: f32,
    pub daylight: f32,
    pub stars: f32,
}

impl Light {
    /// The local schedule inside each wallpaper file: dawn, day, dusk and night.
    pub fn at(minute: u16) -> Self {
        let (lamps, daylight, stars) = match minute {
            390..720 => (0.0, 0.7, 0.0),
            720..1050 => (0.0, 1.0, 0.0),
            1050..1320 => (0.75, 0.3, 0.4),
            _ => (1.0, 0.0, 1.0),
        };
        Self {
            lamps,
            daylight,
            stars,
        }
    }

    /// This light `seconds` later, on its way to `target`.
    pub fn toward(self, target: Self, seconds: f64) -> Self {
        let step = (seconds / TURN).max(0.0) as f32;
        let ease = |from: f32, to: f32| {
            if (to - from).abs() <= step {
                to
            } else {
                from + step.copysign(to - from)
            }
        };
        Self {
            lamps: ease(self.lamps, target.lamps),
            daylight: ease(self.daylight, target.daylight),
            stars: ease(self.stars, target.stars),
        }
    }
}

/// Aspect ratios this close, as a difference of `ln(width / height)`, are one shape: notched
/// laptops go with 16:10 and 21:9 screens with each other, while 16:10, 16:9 (0.105 apart) and 21:9
/// stay apart.
const ASPECT_TOLERANCE: f64 = 0.08;

/// A wallpaper file prepared for one pixel size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Variant {
    pub file: String,
    pub width: u32,
    pub height: u32,
}

impl Variant {
    pub fn belongs_to(&self, scene: &str) -> bool {
        self.file
            .rsplit_once('-')
            .is_some_and(|(stem, _)| stem == scene)
    }

    /// Parses `<stem>-<width>x<height>.heic` or `.jpg`; anything else is `None`.
    pub fn parse(file_name: &str) -> Option<Self> {
        let base = file_name
            .strip_suffix(".heic")
            .or_else(|| file_name.strip_suffix(".jpg"))?;
        Self::parse_base(file_name, base)
    }

    /// Parses `<stem>-<width>x<height>.json` for a multi-frame wallpaper schedule.
    pub fn parse_schedule(file_name: &str) -> Option<Self> {
        let base = file_name.strip_suffix(".json")?;
        Self::parse_base(file_name, base)
    }

    fn parse_base(file_name: &str, base: &str) -> Option<Self> {
        let (stem, size) = base.rsplit_once('-')?;
        if stem.is_empty() {
            return None;
        }
        let (w, h) = size.split_once('x')?;
        let number = |n: &str| {
            n.bytes()
                .all(|b| b.is_ascii_digit())
                .then(|| n.parse::<u32>().ok())?
        };
        let (width, height) = (number(w)?, number(h)?);
        if width == 0 || height == 0 {
            return None;
        }
        Some(Self {
            file: file_name.to_owned(),
            width,
            height,
        })
    }
}

/// The wallpaper files in `folder`, by name.
pub fn variants(folder: &Path) -> Vec<Variant> {
    let mut list: Vec<Variant> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let variant = Variant::parse(entry.file_name().to_str()?)?;
            let metadata = entry.metadata().ok()?;
            (metadata.is_file() && metadata.len() > 0).then_some(variant)
        })
        .collect();
    list.sort_by(|a, b| a.file.cmp(&b.file));
    list
}

/// Only recognised scenes with files in this build can be selected.
pub fn scenes(variants: &[Variant]) -> Vec<String> {
    SCENES
        .into_iter()
        .filter(|id| variants.iter().any(|v| v.belongs_to(id)))
        .map(str::to_owned)
        .collect()
}

pub fn for_scene(variants: &[Variant], scene: &str) -> Vec<Variant> {
    variants
        .iter()
        .filter(|v| v.belongs_to(scene))
        .cloned()
        .collect()
}

/// The variant for a screen of `width` by `height` pixels: of those closest to its shape, the
/// smallest that covers it, else the largest. macOS fills the screen and crops what is over.
pub fn pick(width: u32, height: u32, variants: &[Variant]) -> Option<&Variant> {
    if width == 0 || height == 0 {
        return None;
    }
    let screen = (f64::from(width) / f64::from(height)).ln();
    let aspect = |v: &Variant| (f64::from(v.width) / f64::from(v.height)).ln();
    let usable = || variants.iter().filter(|v| v.width > 0 && v.height > 0);
    // Group files around the closest framing. A screen between 16:10 and 16:9
    // must not merge those two groups and let the smaller file win.
    let closest = usable()
        .map(aspect)
        .min_by(|a, b| (a - screen).abs().total_cmp(&(b - screen).abs()))?;
    let shape = || usable().filter(move |v| (aspect(v) - closest).abs() <= ASPECT_TOLERANCE);
    let area = |v: &Variant| u64::from(v.width) * u64::from(v.height);
    let is_heic = |v: &Variant| v.file.ends_with(".heic");
    shape()
        .filter(|v| v.width >= width && v.height >= height)
        .min_by_key(|v| (area(v), !is_heic(v)))
        .or_else(|| shape().max_by_key(|v| (area(v), is_heic(v))))
}

/// Original pictures by screen key and, on Windows, the shared desktop position.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Previous(pub Vec<(String, String)>, pub Option<u32>);

// Keep the bare list for macOS and Windows records without a known position.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
enum SavedPrevious<T> {
    Paths(T),
    Windows { paths: T, position: u32 },
}

impl serde::Serialize for Previous {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.1 {
            Some(position) => SavedPrevious::Windows {
                paths: &self.0,
                position,
            },
            None => SavedPrevious::Paths(&self.0),
        }
        .serialize(serializer)
    }
}

impl<'de> serde::Deserialize<'de> for Previous {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match SavedPrevious::deserialize(deserializer)? {
            SavedPrevious::Paths(paths) => Self(paths, None),
            SavedPrevious::Windows { paths, position } => Self(paths, Some(position)),
        })
    }
}

impl Previous {
    /// Records `url` for `key` unless one is already recorded or the screen already shows ours:
    /// applying again, or after a crash, must never lose the user's own picture.
    pub fn remember(&mut self, key: &str, url: &str, ours: bool) {
        if ours || self.0.iter().any(|(k, _)| k == key) {
            return;
        }
        self.push(key, url);
    }

    /// Records the picture that was up when the user turned the wallpaper on. An older one stays
    /// for the Space that still shows ours.
    pub fn push(&mut self, key: &str, url: &str) {
        self.0.push((key.to_owned(), url.to_owned()));
    }

    /// Removes and returns the latest picture recorded for `key`.
    pub fn take(&mut self, key: &str) -> Option<String> {
        let index = self.0.iter().rposition(|(k, _)| k == key)?;
        Some(self.0.remove(index).1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lamps_and_stars_burn_only_from_dusk_to_dawn() {
        for (minute, lamps, daylight, stars) in [
            (0, 1.0, 0.0, 1.0),
            (389, 1.0, 0.0, 1.0),
            (390, 0.0, 0.7, 0.0),
            (719, 0.0, 0.7, 0.0),
            (720, 0.0, 1.0, 0.0),
            (1049, 0.0, 1.0, 0.0),
            (1050, 0.75, 0.3, 0.4),
            (1319, 0.75, 0.3, 0.4),
            (1320, 1.0, 0.0, 1.0),
            (1439, 1.0, 0.0, 1.0),
        ] {
            let expected = Light {
                lamps,
                daylight,
                stars,
            };
            assert_eq!(Light::at(minute), expected, "at {minute}");
        }
    }

    #[test]
    fn one_hour_turns_into_the_next_without_a_jump() {
        let hours = [0, 480, 780, 1200].map(Light::at);
        for (from, to) in hours.iter().zip(hours.iter().cycle().skip(1)) {
            let mut light = *from;
            assert_eq!(light.toward(*to, 0.0), *from);
            for _ in 0..61 {
                let next = light.toward(*to, 1.0 / 15.0);
                for (a, b) in [
                    (light.lamps, next.lamps),
                    (light.daylight, next.daylight),
                    (light.stars, next.stars),
                ] {
                    assert!((a - b).abs() < 0.017, "{a} to {b}");
                }
                light = next;
            }
            // Exactly, because the lamp passes are skipped only at zero.
            assert_eq!(light, *to);
        }
    }

    #[test]
    fn every_scene_has_its_own_shader_code() {
        assert_eq!(MotionScene::from_id("pine-valley-special"), None);
        for (id, code) in SCENES.into_iter().zip([1, 2, 0, 3]) {
            assert_eq!(MotionScene::from_id(id).unwrap() as u8, code);
        }
    }

    #[test]
    fn a_scene_never_borrows_another_scenes_resolution() {
        let available = [
            "alpine-village-3024x1964.heic",
            "aurora-fjord-3840x2160.heic",
            "aurora-fjord-5120x2160.heic",
            "pine-valley-special-3840x2160.heic",
        ]
        .into_iter()
        .map(|name| Variant::parse(name).unwrap())
        .collect::<Vec<_>>();
        assert_eq!(scenes(&available), ["alpine-village", "aurora-fjord"]);
        let scene = for_scene(&available, DEFAULT_SCENE);
        assert_eq!(
            pick(3024, 1964, &scene).unwrap().file,
            "aurora-fjord-3840x2160.heic"
        );
        assert_eq!(
            pick(3440, 1440, &scene).unwrap().file,
            "aurora-fjord-5120x2160.heic"
        );
        assert!(for_scene(&available, "pine-valley").is_empty());
    }

    #[test]
    fn winter_framing_matches_the_preview_before_optimizing_pixel_count() {
        let variants = [
            "aurora-fjord-3840x2160.heic",
            "aurora-fjord-3840x2400.heic",
            "aurora-fjord-5120x2160.heic",
        ]
        .map(|file| Variant::parse(file).unwrap());
        for (width, height, expected) in [
            (3024, 1964, 1),
            (3456, 2234, 1),
            (2560, 1664, 1),
            (2880, 1800, 1),
            (1800, 1080, 1),
            (1920, 1080, 0),
            (5120, 2880, 0),
            (3440, 1440, 2),
        ] {
            assert_eq!(
                pick(width, height, &variants),
                Some(&variants[expected]),
                "{width}x{height}"
            );
        }
    }

    #[test]
    fn parses_variant_file_names() {
        assert_eq!(
            Variant::parse("winter-5120x2880.heic"),
            Some(Variant {
                file: "winter-5120x2880.heic".into(),
                width: 5120,
                height: 2880,
            })
        );
        assert_eq!(
            Variant::parse("winter-night-3024x1964.heic"),
            Some(Variant {
                file: "winter-night-3024x1964.heic".into(),
                width: 3024,
                height: 1964,
            })
        );
        assert_eq!(
            Variant::parse("winter-5120x2880.jpg"),
            Some(Variant {
                file: "winter-5120x2880.jpg".into(),
                width: 5120,
                height: 2880,
            })
        );
        assert_eq!(
            Variant::parse("winter-night-3024x1964.jpg"),
            Some(Variant {
                file: "winter-night-3024x1964.jpg".into(),
                width: 3024,
                height: 1964,
            })
        );
        for bad in [
            // Wrong extension.
            "winter-5120x2880.png",
            "winter-5120x2880.jpeg",
            "winter-5120x2880.HEIC",
            "winter-5120x2880.JPG",
            "winter-5120x2880.json",
            "winter-5120x2880",
            // Frame-indexed JPEGs belong to a schedule, not standalone variants.
            "aurora-fjord-3840x2160-0.jpg",
            "aurora-fjord-day.jpg",
            // Missing stem or size.
            "winter.heic",
            "winter-.heic",
            "-5120x2880.heic",
            "winter-5120.heic",
            "winter-5120x.heic",
            "winter-x2880.heic",
            "winter-5120X2880.heic",
            "winter-+5120x2880.heic",
            "winter-5120x2880x2.heic",
            // Zero size.
            "winter-0x2880.heic",
            "winter-5120x0.heic",
            "winter-0x0.heic",
        ] {
            assert_eq!(Variant::parse(bad), None, "{bad}");
        }
    }

    fn standard_variants() -> Vec<Variant> {
        [
            "winter-2880x1800.heic",
            "winter-3024x1964.heic",
            "winter-3840x2160.heic",
            "winter-5120x2880.heic",
            "winter-6016x3384.heic",
            "winter-3440x1440.heic",
            "winter-5120x2160.heic",
        ]
        .into_iter()
        .map(|name| Variant::parse(name).unwrap())
        .collect()
    }

    #[test]
    fn picks_matching_variants_for_common_screens() {
        let variants = standard_variants();
        for (width, height, expected) in [
            (3024, 1964, "winter-3024x1964.heic"),
            (2880, 1800, "winter-2880x1800.heic"),
            (3840, 2160, "winter-3840x2160.heic"),
            (5120, 2880, "winter-5120x2880.heic"),
            (6016, 3384, "winter-6016x3384.heic"),
            (3440, 1440, "winter-3440x1440.heic"),
            (5120, 2160, "winter-5120x2160.heic"),
            // Standard 16:9 QHD stays in the 16:9 class instead of dropping to 16:10.
            (2560, 1440, "winter-3840x2160.heic"),
            // 38" ultrawide groups with 21:9 and picks the one that covers it.
            (3840, 1600, "winter-5120x2160.heic"),
            // 13" notched MacBook Air groups with 16:10; 2880x1800 is the smallest covering.
            (2560, 1664, "winter-2880x1800.heic"),
        ] {
            let chosen = pick(width, height, &variants).expect("variant");
            assert_eq!(chosen.file, expected, "{width}x{height}");
        }
    }

    #[test]
    fn treats_notched_and_16_10_as_same_class_but_not_ultrawide() {
        // 2880x1800 prefers covering 3024x1964 over upscaling exact 16:10 2560x1600.
        let laptop = [
            Variant::parse("winter-2560x1600.heic").unwrap(),
            Variant::parse("winter-3024x1964.heic").unwrap(),
        ];
        assert_eq!(
            pick(2880, 1800, &laptop).unwrap().file,
            "winter-3024x1964.heic"
        );

        // Even though 5120x2160 covers 3024x1964 in both dimensions, 21:9 is not the same class.
        let split = [
            Variant::parse("winter-2880x1800.heic").unwrap(),
            Variant::parse("winter-5120x2160.heic").unwrap(),
        ];
        assert_eq!(
            pick(3024, 1964, &split).unwrap().file,
            "winter-2880x1800.heic"
        );
    }

    #[test]
    fn picks_largest_in_class_when_screen_exceeds_every_variant() {
        let variants = standard_variants();
        assert_eq!(
            pick(7680, 4320, &variants).unwrap().file,
            "winter-6016x3384.heic"
        );
        assert_eq!(
            pick(6880, 2880, &variants).unwrap().file,
            "winter-5120x2160.heic"
        );
        assert_eq!(
            pick(3456, 2234, &variants).unwrap().file,
            "winter-3024x1964.heic"
        );
    }

    #[test]
    fn pick_returns_none_for_empty_list_or_zero_screen() {
        assert_eq!(pick(3840, 2160, &[]), None);
        assert_eq!(pick(0, 2160, &standard_variants()), None);
        assert_eq!(pick(3840, 0, &standard_variants()), None);
    }

    #[test]
    fn settings_preserve_legacy_wallpaper_lists_and_windows_position() {
        use crate::Settings;
        use serde_json::json;
        use std::fs;

        let dir = std::env::temp_dir().join(format!("mistle-wallpaper-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let paths = json!([["A", "file:///Users/me/first.heic"]]);
        fs::write(&path, json!({"wallpaper_before": paths}).to_string()).unwrap();
        let mut settings = Settings::try_load(&path).unwrap();
        assert_eq!(
            settings.wallpaper_before.get("A"),
            Some("file:///Users/me/first.heic")
        );
        assert_eq!(settings.wallpaper_before.1, None);
        let saved =
            || serde_json::from_slice::<serde_json::Value>(&fs::read(&path).unwrap()).unwrap();
        settings.save(&path).unwrap();
        assert_eq!(saved()["wallpaper_before"], paths);

        settings.wallpaper_before.1 = Some(0);
        settings.save(&path).unwrap();
        assert_eq!(
            saved()["wallpaper_before"],
            json!({"paths": paths, "position": 0})
        );
        assert_eq!(Settings::try_load(&path).unwrap(), settings);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn previous_remembers_first_user_picture_and_ignores_ours() {
        let mut prev = Previous::default();
        prev.remember("a", "file:///bundle/winter-3024x1964.heic", true);
        assert!(prev.0.is_empty());

        prev.remember("a", "file:///Users/me/first.heic", false);
        prev.remember("a", "file:///Users/me/second.heic", false);
        prev.remember("a", "file:///bundle/winter-3024x1964.heic", true);
        prev.remember("b", "file:///Users/me/other.jpg", false);
        assert_eq!(
            prev.0,
            vec![
                ("a".into(), "file:///Users/me/first.heic".into()),
                ("b".into(), "file:///Users/me/other.jpg".into()),
            ]
        );

        let json = serde_json::to_string(&prev).unwrap();
        let back: Previous = serde_json::from_str(&json).unwrap();
        assert_eq!(back, prev);

        assert_eq!(prev.take("missing"), None);
        assert_eq!(prev.take("a"), Some("file:///Users/me/first.heic".into()));
        assert_eq!(prev.take("a"), None);
        assert_eq!(prev.take("b"), Some("file:///Users/me/other.jpg".into()));
        assert!(prev.0.is_empty());
    }

    #[test]
    fn lists_only_wallpaper_files() {
        let dir = std::env::temp_dir().join(format!("dw-wallpapers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in [
            "winter-5120x2880.heic",
            "winter-3024x1964.heic",
            "winter-3024x1964.png",
            "readme.txt",
        ] {
            std::fs::write(dir.join(name), b"sample").unwrap();
        }
        std::fs::write(dir.join("empty-20x10.heic"), b"").unwrap();
        std::fs::create_dir(dir.join("folder-20x10.heic")).unwrap();
        let names: Vec<String> = variants(&dir).into_iter().map(|v| v.file).collect();
        assert_eq!(names, ["winter-3024x1964.heic", "winter-5120x2880.heic"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn jpg_variants_parse_and_pick_without_displacing_heic_on_ties() {
        let mixed = [
            "aurora-fjord-3840x2160.jpg",
            "aurora-fjord-3840x2160.heic",
            "aurora-fjord-3840x2400.jpg",
            "aurora-fjord-5120x2160.jpg",
        ]
        .map(|name| Variant::parse(name).unwrap());
        assert_eq!(scenes(&mixed), ["aurora-fjord"]);
        // Both covering and fallback-largest branches prefer .heic over equal-sized .jpg.
        assert_eq!(
            pick(1920, 1080, &mixed).unwrap().file,
            "aurora-fjord-3840x2160.heic"
        );
        assert_eq!(
            pick(5120, 2880, &mixed).unwrap().file,
            "aurora-fjord-3840x2160.heic"
        );
        // When only .jpg exists for an aspect class, .jpg is picked normally.
        assert_eq!(
            pick(3440, 1440, &mixed).unwrap().file,
            "aurora-fjord-5120x2160.jpg"
        );

        assert_eq!(
            Variant::parse_schedule("aurora-fjord-3840x2160.json"),
            Some(Variant {
                file: "aurora-fjord-3840x2160.json".into(),
                width: 3840,
                height: 2160,
            })
        );
        assert_eq!(Variant::parse_schedule("aurora-fjord-3840x2160.jpg"), None);
    }
}
