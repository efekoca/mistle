//! One decoration shared by every active display. Each desk owns its own position.

mod gifts;
pub use gifts::{MAX_GIFT_X, MAX_GIFTS, MIN_GIFT_X, TreeGift, TreeGifts};

use serde::{Deserialize, Deserializer, Serialize};

/// Desktop size in percent. Home's ornament editor uses its own fixed zoom.
pub fn valid_size(percent: u16) -> bool {
    (60..=150).contains(&percent) && percent % 5 == 0
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lights {
    Off,
    Warm,
    Color,
}

/// What the string of lights does, like the button on a real one.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LightMode {
    Steady,
    #[default]
    Twinkle,
    Fade,
    Chase,
    Mix,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Tree {
    pub enabled: bool,
    pub star: bool,
    pub snow: bool,
    pub lights: Lights,
    #[serde(default, deserialize_with = "crate::saved_preference")]
    pub light_mode: LightMode,
    /// Top to bottom in tree.svg. Zero leaves a branch bare. The remaining IDs
    /// follow the atlas rows: baubles, cones and bells, bows and stars.
    #[serde(deserialize_with = "ornaments")]
    pub ornaments: [u8; 13],
    /// Hides ornaments, star, lights and gifts while keeping their layout.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub plain: bool,
}

impl Tree {
    pub fn visible_star(&self) -> bool {
        self.star && !self.plain
    }

    pub fn visible_gifts<'a>(&self, gifts: &'a TreeGifts) -> &'a [TreeGift] {
        if self.plain || !gifts.enabled {
            &[]
        } else {
            gifts.items()
        }
    }
}

fn ornaments<'de, D: Deserializer<'de>>(d: D) -> Result<[u8; 13], D::Error> {
    let slots = <[u8; 13]>::deserialize(d)?;
    if slots.iter().any(|&id| id > 12) {
        return Err(serde::de::Error::custom("unknown tree ornament"));
    }
    Ok(slots)
}

impl Default for Tree {
    fn default() -> Self {
        Self {
            enabled: false,
            star: true,
            snow: true,
            lights: Lights::Warm,
            light_mode: LightMode::default(),
            ornaments: [1, 7, 0, 2, 5, 6, 9, 4, 1, 0, 3, 12, 10],
            plain: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Settings, ipc::Command};

    #[test]
    fn size_survives_edits_from_older_home_and_resetting_positions() {
        let mut settings = Settings::default();
        assert_eq!(settings.tree_size(), 100);
        assert!(
            serde_json::to_value(&settings)
                .unwrap()
                .get("tree_size")
                .is_none()
        );
        for percent in (60..=150).step_by(5) {
            settings.apply(&Command::SetTreeSize { percent }).unwrap();
            let mut tree = settings.tree();
            tree.enabled = !tree.enabled;
            tree.ornaments.rotate_left(1);
            settings.apply(&Command::SetTree { tree }).unwrap();
            settings.apply(&Command::ResetTreePositions).unwrap();
            settings = serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
            assert_eq!(settings.tree_size(), percent);
            assert_eq!(settings.tree(), tree);
        }
    }

    #[test]
    fn bad_size_does_not_discard_a_design_or_replace_the_active_setting() {
        let mut settings = Settings::default();
        settings
            .apply(&Command::SetTreeSize { percent: 125 })
            .unwrap();
        let tree = Tree {
            enabled: true,
            lights: Lights::Off,
            ..Tree::default()
        };
        settings.apply(&Command::SetTree { tree }).unwrap();
        settings
            .wallpaper_before
            .remember("A", "file:///winter.heic", false);
        for bad in [
            "-5", "0", "55", "67", "151", "125.5", "65536", "null", r#""100""#,
        ] {
            let command = format!(r#"{{"type":"set_tree_size","percent":{bad}}}"#);
            assert!(
                Command::parse(&command)
                    .and_then(|c| settings.apply(&c))
                    .is_err()
            );
            assert_eq!(settings.tree_size(), 125);

            let mut disk = serde_json::to_value(&settings).unwrap();
            disk["tree_size"] = serde_json::from_str(bad).unwrap();
            let read: Settings = serde_json::from_value(disk).unwrap();
            assert_eq!(read.tree_size(), 100);
            assert_eq!(read.tree(), tree);
            assert_eq!(read.wallpaper_before, settings.wallpaper_before);
        }
    }

    #[test]
    fn hidden_until_requested_and_preserved_across_launches() {
        let mut settings: Settings = serde_json::from_str(r#"{"paused":true,"fps":15}"#).unwrap();
        assert!(!settings.tree().enabled);
        assert!(
            serde_json::to_value(&settings)
                .unwrap()
                .get("tree")
                .is_none()
        );
        let mut tree = Tree {
            enabled: true,
            lights: Lights::Color,
            ..Tree::default()
        };
        for enabled in [true, false, true] {
            tree.enabled = enabled;
            settings.apply(&Command::SetTree { tree }).unwrap();
            settings = serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
            assert_eq!(settings.tree(), tree);
            assert!(settings.paused);
            assert_eq!(settings.fps(), 15);
        }
    }

    #[test]
    fn a_missing_or_unknown_light_mode_twinkles_and_keeps_the_design() {
        let mut settings = Settings::default();
        let mut tree = Tree {
            enabled: true,
            lights: Lights::Color,
            light_mode: LightMode::Chase,
            ..Tree::default()
        };
        settings.apply(&Command::SetTree { tree }).unwrap();
        let mut disk = serde_json::to_value(&settings).unwrap();
        assert_eq!(disk["tree"]["light_mode"], "chase");
        let read = |disk| serde_json::from_value::<Settings>(disk).unwrap().tree();
        assert_eq!(read(disk.clone()), tree);

        tree.light_mode = LightMode::Twinkle;
        disk["tree"]["light_mode"] = "disco".into();
        assert_eq!(read(disk.clone()), tree);
        disk["tree"].as_object_mut().unwrap().remove("light_mode");
        assert_eq!(read(disk), tree);
    }

    #[test]
    fn plain_tree_preserves_the_saved_design() {
        let mut settings = Settings::default();
        let original = Tree {
            enabled: true,
            lights: Lights::Color,
            ornaments: [12, 0, 3, 1, 7, 5, 9, 8, 2, 6, 0, 4, 10],
            ..Tree::default()
        };
        let plain = Tree {
            plain: true,
            ..original
        };
        settings.apply(&Command::SetTree { tree: plain }).unwrap();
        let restored: Settings =
            serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
        let mut tree = restored.tree();
        assert!(tree.plain);
        assert!(!tree.visible_star());
        tree.plain = false;
        assert!(tree.visible_star());
        assert_eq!(tree, original);
    }

    #[test]
    fn invalid_ornaments_never_reach_the_atlas_or_discard_wallpaper_backups() {
        let mut settings = Settings::default();
        settings
            .wallpaper_before
            .remember("A", "file:///winter.heic", false);
        for bad in [vec![0; 12], vec![0; 14], vec![13; 13], vec![-1; 13]] {
            let mut disk = serde_json::to_value(&settings).unwrap();
            let mut tree = serde_json::to_value(Tree::default()).unwrap();
            tree["ornaments"] = bad.into();
            disk["tree"] = tree.clone();
            let read: Settings = serde_json::from_value(disk).unwrap();
            assert_eq!(read.wallpaper_before, settings.wallpaper_before);
            assert!(read.tree.is_none());
            let line = serde_json::json!({"type":"set_tree", "tree":tree}).to_string();
            assert!(Command::parse(&line).is_err());
        }
    }
}
