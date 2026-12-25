use serde::{Deserialize, Deserializer, Serialize};

pub const MAX_GIFTS: usize = 6;
pub const MIN_GIFT_X: f32 = -12.0;
pub const MAX_GIFT_X: f32 = 142.0;

const EMPTY_GIFT: TreeGift = TreeGift { style: 0, x: 0.0 };

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TreeGift {
    pub style: u8,
    pub x: f32,
}

impl TreeGift {
    pub fn sanitize(style: u8, x: f32) -> Option<Self> {
        if !(1..=3).contains(&style) || !x.is_finite() {
            return None;
        }
        let clamped = x.clamp(MIN_GIFT_X, MAX_GIFT_X);
        let rounded = (clamped * 10.0).round() / 10.0;
        let x = if rounded == 0.0 { 0.0 } else { rounded };
        Some(Self { style, x })
    }

    /// Half the width of its box, in points of tree.svg.
    pub fn half_width(self) -> f32 {
        match self.style {
            1 => 17.0,
            2 => 14.0,
            _ => 20.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TreeGifts {
    pub enabled: bool,
    len: u8,
    items: [TreeGift; MAX_GIFTS],
}

impl TreeGifts {
    pub fn new(enabled: bool, items: &[TreeGift]) -> Self {
        let mut buf = [EMPTY_GIFT; MAX_GIFTS];
        let mut len = 0usize;
        for clean in items
            .iter()
            .filter_map(|gift| TreeGift::sanitize(gift.style, gift.x))
            .take(MAX_GIFTS)
        {
            buf[len] = clean;
            len += 1;
        }
        Self {
            enabled,
            len: len as u8,
            items: buf,
        }
    }

    pub fn items(&self) -> &[TreeGift] {
        &self.items[..usize::from(self.len)]
    }

    pub const fn len(&self) -> usize {
        self.len as usize
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl Default for TreeGifts {
    fn default() -> Self {
        Self::new(
            true,
            &[
                TreeGift { style: 2, x: 16.0 },
                TreeGift { style: 3, x: 34.0 },
                TreeGift { style: 1, x: 112.0 },
            ],
        )
    }
}

impl Serialize for TreeGifts {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut state = serializer.serialize_struct("TreeGifts", 2)?;
        state.serialize_field("enabled", &self.enabled)?;
        state.serialize_field("items", self.items())?;
        state.end()
    }
}

impl<'de> Deserialize<'de> for TreeGifts {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Layout {
            enabled: bool,
            items: Vec<TreeGift>,
        }
        let layout = Layout::deserialize(deserializer)?;
        let gifts = Self::new(layout.enabled, &layout.items);
        if gifts.len() != layout.items.len() {
            return Err(serde::de::Error::custom("invalid or excess tree gifts"));
        }
        Ok(gifts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Settings, ipc::Command, recipe::Recipe};

    #[test]
    fn bounds_and_rounding() {
        // Sanitization checks style bounds, finiteness, clamping, 0.1 quantization, and -0.0.
        assert_eq!(TreeGift::sanitize(0, 10.0), None);
        assert_eq!(TreeGift::sanitize(4, 10.0), None);
        assert_eq!(TreeGift::sanitize(1, f32::NAN), None);
        assert_eq!(TreeGift::sanitize(1, f32::INFINITY), None);
        assert_eq!(TreeGift::sanitize(1, f32::NEG_INFINITY), None);
        assert_eq!(
            TreeGift::sanitize(1, -50.0),
            Some(TreeGift {
                style: 1,
                x: MIN_GIFT_X
            })
        );
        assert_eq!(
            TreeGift::sanitize(2, 200.0),
            Some(TreeGift {
                style: 2,
                x: MAX_GIFT_X
            })
        );
        assert_eq!(
            TreeGift::sanitize(3, 16.54),
            Some(TreeGift { style: 3, x: 16.5 })
        );
        let zero = TreeGift::sanitize(1, -0.04).unwrap();
        assert_eq!(zero.x.to_bits(), 0.0_f32.to_bits());

        // TreeGifts::new filters invalid gifts and caps at MAX_GIFTS.
        let capped = TreeGifts::new(
            true,
            &[
                TreeGift { style: 0, x: 1.0 },
                TreeGift { style: 1, x: 10.0 },
                TreeGift { style: 2, x: 20.0 },
                TreeGift { style: 3, x: 30.0 },
                TreeGift { style: 1, x: 40.0 },
                TreeGift { style: 2, x: 50.0 },
                TreeGift { style: 3, x: 60.0 },
                TreeGift { style: 1, x: 70.0 },
            ],
        );
        assert_eq!(capped.len(), MAX_GIFTS);
        assert_eq!(capped.items()[0], TreeGift { style: 1, x: 10.0 });
        assert_eq!(capped.items()[5], TreeGift { style: 3, x: 60.0 });
    }

    #[test]
    fn gifts_survive_old_tree_edits_and_recipe_changes() {
        let mut settings = Settings::default();
        let code = Recipe::of(&settings).code();
        let gifts = TreeGifts::new(false, &[TreeGift { style: 3, x: -7.5 }]);
        settings.apply(&Command::SetTreeGifts { gifts }).unwrap();
        assert_eq!(Recipe::of(&settings).code(), code);
        settings
            .apply(&Command::SetTree {
                tree: Default::default(),
            })
            .unwrap();
        settings.apply(&Command::ApplyRecipe { code }).unwrap();
        let restored: Settings =
            serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
        assert_eq!(restored.tree_gifts(), gifts);
        let bad: Settings = serde_json::from_str(
            r#"{"tree_size":120,"tree_gifts":{"enabled":true,"items":[{"style":4,"x":0}]}}"#,
        )
        .unwrap();
        assert_eq!(bad.tree_size(), 120);
        assert_eq!(bad.tree_gifts(), TreeGifts::default());
    }
}
