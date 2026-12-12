//! Which wallpaper file suits a screen, and what each screen showed before ours.

use std::path::Path;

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
    /// Parses `<stem>-<width>x<height>.heic`; anything else is `None`.
    pub fn parse(file_name: &str) -> Option<Self> {
        let (stem, size) = file_name.strip_suffix(".heic")?.rsplit_once('-')?;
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
        .filter_map(|entry| Variant::parse(entry.ok()?.file_name().to_str()?))
        .collect();
    list.sort_by(|a, b| a.file.cmp(&b.file));
    list
}

/// The variant for a screen of `width` by `height` pixels: of those closest to its shape, the
/// smallest that covers it, else the largest. macOS fills the screen and crops what is over.
pub fn pick(width: u32, height: u32, variants: &[Variant]) -> Option<&Variant> {
    if width == 0 || height == 0 {
        return None;
    }
    let aspect = |w: u32, h: u32| (f64::from(w) / f64::from(h)).ln();
    let off = |v: &Variant| (aspect(v.width, v.height) - aspect(width, height)).abs();
    let usable = || variants.iter().filter(|v| v.width > 0 && v.height > 0);
    let best = usable().map(off).min_by(f64::total_cmp)?;
    let shape = || usable().filter(move |v| off(v) <= best + ASPECT_TOLERANCE);
    let area = |v: &&Variant| u64::from(v.width) * u64::from(v.height);
    shape()
        .filter(|v| v.width >= width && v.height >= height)
        .min_by_key(area)
        .or_else(|| shape().max_by_key(area))
}

/// What each screen showed before ours: screen key and file URL string.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Previous(pub Vec<(String, String)>);

impl Previous {
    /// Records `url` for `key` unless one is already recorded or the screen already shows ours:
    /// applying again, or after a crash, must never lose the user's own picture.
    pub fn remember(&mut self, key: &str, url: &str, ours: bool) {
        if ours || self.0.iter().any(|(k, _)| k == key) {
            return;
        }
        self.0.push((key.to_owned(), url.to_owned()));
    }

    /// Removes and returns the picture remembered for `key`.
    pub fn take(&mut self, key: &str) -> Option<String> {
        let index = self.0.iter().position(|(k, _)| k == key)?;
        Some(self.0.remove(index).1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        for bad in [
            // Wrong extension.
            "winter-5120x2880.png",
            "winter-5120x2880.jpg",
            "winter-5120x2880.HEIC",
            "winter-5120x2880",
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
            std::fs::write(dir.join(name), b"").unwrap();
        }
        let names: Vec<String> = variants(&dir).into_iter().map(|v| v.file).collect();
        assert_eq!(names, ["winter-3024x1964.heic", "winter-5120x2880.heic"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
