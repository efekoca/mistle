//! A short code that carries a tree, a scene and the weather from one Mistle to another, without an
//! account or a server. It never carries a permission, a path or a command.

use serde::{Deserialize, Serialize};

use crate::tree::{LightMode, Lights, Tree};
use crate::{
    DEFAULT_WIND, DENSITIES, FlakeMode, FlakeSize, Settings, SnowmanStyle, WINDS, tr, word,
};

const PREFIX: &str = "MIST";
const VERSION: u128 = 1;
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// 72 bits of recipe and an 8-bit checksum, five bits a character.
const CHARS: usize = 16;
const ORNAMENTS: u128 = 13u128.pow(13);

// A code's meaning never follows the order or the names of the presets on screen.
const SCENES: [&str; 4] = [
    "alpine-village",
    "pine-valley",
    "aurora-fjord",
    "lantern-bridge",
];
const DENSITY_CODES: [&str; 5] = ["Very light", "Light", "Moderate", "Heavy", "Very heavy"];
/// Code 0 is the resting breeze; a chosen wind is its place here plus one.
const WIND_CODES: [&str; 4] = ["Calm", "Breeze", "Windy", "Blizzard"];
const LIGHTS: [Lights; 3] = [Lights::Off, Lights::Warm, Lights::Color];
const STYLES: [SnowmanStyle; 3] = [
    SnowmanStyle::Plain,
    SnowmanStyle::TopHat,
    SnowmanStyle::Beanie,
];
const FLAKE_MODES: [FlakeMode; 3] = [FlakeMode::Natural, FlakeMode::Subtle, FlakeMode::Rich];
const FLAKE_SIZES: [FlakeSize; 2] = [FlakeSize::Small, FlakeSize::Medium];

const INVALID: &str = word("That isn’t a Mistle recipe code. Check it and try again.");
const NEWER: &str = word("This recipe comes from a newer Mistle. Update Mistle to use it.");

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recipe {
    pub tree: Tree,
    pub scene: String,
    pub density: String,
    /// The preset that blows, or the breeze's ceiling while it rests.
    pub wind: String,
    pub wind_resting: bool,
    pub snowman_style: SnowmanStyle,
    pub flake_mode: FlakeMode,
    pub flake_size: FlakeSize,
}

impl Recipe {
    /// A breeze kept steady travels as the resting breeze: how far it had settled belongs to
    /// that moment, and the full preset would blow far harder.
    pub fn of(settings: &Settings) -> Self {
        let resting = settings.wind.is_none() || settings.held_share().is_some();
        Self {
            tree: Tree {
                light_mode: LightMode::default(),
                ..settings.tree()
            },
            scene: settings.scene().to_owned(),
            density: DENSITIES[settings.density()].0.to_owned(),
            wind: WINDS[if resting {
                DEFAULT_WIND
            } else {
                settings.wind()
            }]
            .0
            .to_owned(),
            wind_resting: resting,
            snowman_style: settings.snowman_style(),
            flake_mode: settings.flake_mode(),
            flake_size: settings.flake_size(),
        }
    }

    pub fn code(&self) -> String {
        let mut bits = Bits::default();
        bits.put(VERSION, 3);
        let t = &self.tree;
        for flag in [t.enabled, t.star, t.snow, t.plain] {
            bits.put(u128::from(flag), 1);
        }
        bits.put(place(&LIGHTS, &t.lights), 2);
        let ornaments = t.ornaments.iter().fold(0, |v, &id| v * 13 + u128::from(id));
        bits.put(ornaments, 49);
        bits.put(place(&SCENES, &self.scene.as_str()), 3);
        bits.put(place(&DENSITY_CODES, &self.density.as_str()), 3);
        let wind = if self.wind_resting {
            0
        } else {
            place(&WIND_CODES, &self.wind.as_str()) + 1
        };
        bits.put(wind, 3);
        bits.put(place(&STYLES, &self.snowman_style), 2);
        bits.put(place(&FLAKE_MODES, &self.flake_mode), 2);
        bits.put(place(&FLAKE_SIZES, &self.flake_size), 1);
        let word = bits.0 << 8 | u128::from(checksum(bits.0));
        let chars: String = (0..CHARS)
            .rev()
            .map(|i| char::from(ALPHABET[(word >> (5 * i)) as usize & 31]))
            .collect();
        let groups: Vec<&str> = (0..CHARS).step_by(4).map(|i| &chars[i..i + 4]).collect();
        format!("{PREFIX}-{}", groups.join("-"))
    }

    /// Accepts any case, spaces, dashes and the usual look-alike letters. Every field is checked,
    /// since a matching checksum only rules out typing errors.
    pub fn decode(text: &str) -> Result<Self, String> {
        let mut text: String = text
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '-')
            .flat_map(char::to_uppercase)
            .collect();
        if text.len() == PREFIX.len() + CHARS && text.starts_with(PREFIX) {
            text.drain(..PREFIX.len());
        }
        if text.chars().count() != CHARS {
            return Err(tr(INVALID).into());
        }
        let mut word = 0u128;
        for c in text.chars() {
            let c = match c {
                'O' => '0',
                'I' | 'L' => '1',
                c => c,
            };
            let value = ALPHABET.iter().position(|&a| char::from(a) == c);
            word = word << 5 | value.ok_or(tr(INVALID))? as u128;
        }
        let data = word >> 8;
        if checksum(data) as u128 != word & 0xff {
            return Err(tr(INVALID).into());
        }
        let mut bits = Bits(data, 72);
        match bits.take(3) {
            VERSION => {}
            0 => return Err(tr(INVALID).into()),
            _ => return Err(tr(NEWER).into()),
        }
        let [enabled, star, snow, plain] = [(); 4].map(|_| bits.take(1) == 1);
        let lights = *pick(&LIGHTS, bits.take(2))?;
        let mut packed = bits.take(49);
        if packed >= ORNAMENTS {
            return Err(tr(INVALID).into());
        }
        let mut ornaments = [0u8; 13];
        for slot in ornaments.iter_mut().rev() {
            *slot = (packed % 13) as u8;
            packed /= 13;
        }
        let scene = pick(&SCENES, bits.take(3))?.to_string();
        let density = pick(&DENSITY_CODES, bits.take(3))?.to_string();
        let wind = bits.take(3);
        let wind_resting = wind == 0;
        let wind = if wind_resting {
            WINDS[DEFAULT_WIND].0
        } else {
            pick(&WIND_CODES, wind - 1)?
        };
        Ok(Self {
            tree: Tree {
                enabled,
                star,
                snow,
                lights,
                light_mode: LightMode::default(),
                ornaments,
                plain,
            },
            scene,
            density,
            wind: wind.to_owned(),
            wind_resting,
            snowman_style: *pick(&STYLES, bits.take(2))?,
            flake_mode: *pick(&FLAKE_MODES, bits.take(2))?,
            flake_size: *pick(&FLAKE_SIZES, bits.take(1))?,
        })
    }
}

impl Settings {
    /// Everything but the scene, which changes through the wallpaper. Size, positions, the window
    /// layer and what the lights do stay as they are.
    pub fn apply_recipe(&mut self, recipe: &Recipe) {
        self.tree = Some(Tree {
            light_mode: self.tree().light_mode,
            ..recipe.tree
        });
        self.density = Some(recipe.density.clone());
        self.snowfall = None;
        self.automatic_weather = false;
        self.wind = (!recipe.wind_resting).then(|| recipe.wind.clone());
        self.wind_share = None;
        self.snowman_style = Some(recipe.snowman_style);
        self.flake_mode = Some(recipe.flake_mode);
        self.flake_size = Some(recipe.flake_size);
    }
}

/// Bits in the low end of a `u128`, first in at the top.
#[derive(Default)]
struct Bits(u128, u32);

impl Bits {
    fn put(&mut self, value: u128, width: u32) {
        debug_assert!(value < 1 << width);
        self.0 = self.0 << width | value;
        self.1 += width;
    }

    fn take(&mut self, width: u32) -> u128 {
        self.1 -= width;
        self.0 >> self.1 & ((1 << width) - 1)
    }
}

fn place<T: PartialEq>(codes: &[T], value: &T) -> u128 {
    codes
        .iter()
        .position(|c| c == value)
        .expect("every value has a code") as u128
}

fn pick<T>(codes: &[T], code: u128) -> Result<&T, String> {
    usize::try_from(code)
        .ok()
        .and_then(|i| codes.get(i))
        .ok_or_else(|| tr(INVALID).to_owned())
}

/// CRC-8 with polynomial 0x07: catches any single mistyped character.
fn checksum(data: u128) -> u8 {
    data.to_be_bytes()[7..].iter().fold(0, |mut crc, &byte| {
        crc ^= byte;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 {
                crc << 1 ^ 0x07
            } else {
                crc << 1
            };
        }
        crc
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::Command;

    fn sample() -> Recipe {
        let mut settings = Settings::default();
        let mut tree = settings.tree();
        tree.enabled = true;
        tree.lights = Lights::Color;
        tree.ornaments = [12, 0, 3, 11, 1, 0, 7, 12, 2, 9, 4, 0, 6];
        settings.tree = Some(tree);
        settings.wallpaper_scene = Some("lantern-bridge".into());
        settings.set_density(4);
        settings.set_wind(3);
        settings.snowman_style = Some(SnowmanStyle::Beanie);
        settings.flake_mode = Some(FlakeMode::Rich);
        settings.flake_size = Some(FlakeSize::Medium);
        Recipe::of(&settings)
    }

    #[test]
    fn codes_are_stable_and_cover_every_preset() {
        assert_eq!(sample().code(), "MIST-7MZV-0VZN-0JND-S5CS");
        assert_eq!(
            Recipe::of(&Settings::default()).code(),
            "MIST-5J42-FP43-GRN1-22HN"
        );
        let mut scenes = SCENES.to_vec();
        let mut shipped = crate::wallpaper::SCENES.to_vec();
        scenes.sort();
        shipped.sort();
        assert_eq!(scenes, shipped);
        assert_eq!(DENSITY_CODES.to_vec(), crate::ipc::names(&DENSITIES));
        assert_eq!(WIND_CODES.to_vec(), crate::ipc::names(&WINDS));
    }

    #[test]
    fn every_recipe_survives_a_round_trip() {
        let base = sample();
        for i in 0..200usize {
            let mut r = base.clone();
            r.tree.enabled = i % 2 == 0;
            r.tree.star = i % 3 == 0;
            r.tree.snow = i % 5 == 0;
            r.tree.plain = i % 7 == 0;
            r.tree.lights = LIGHTS[i % 3];
            r.tree.ornaments = std::array::from_fn(|s| ((i * 7 + s * 5) % 13) as u8);
            r.scene = SCENES[i % 4].into();
            r.density = DENSITY_CODES[i % 5].into();
            r.wind_resting = i % 5 == 4;
            r.wind = if r.wind_resting {
                WINDS[DEFAULT_WIND].0.into()
            } else {
                WIND_CODES[i % 4].into()
            };
            r.snowman_style = STYLES[i % 3];
            r.flake_mode = FLAKE_MODES[(i / 3) % 3];
            r.flake_size = FLAKE_SIZES[i % 2];
            assert_eq!(Recipe::decode(&r.code()), Ok(r));
        }
        let mut full = base;
        full.tree.ornaments = [12; 13];
        assert_eq!(Recipe::decode(&full.code()), Ok(full));
    }

    #[test]
    fn pasted_codes_forgive_case_spacing_and_look_alikes() {
        let code = sample().code();
        let bare = code.trim_start_matches("MIST-").replace('-', "");
        for text in [
            code.to_lowercase(),
            format!("  {bare} \n"),
            bare.replace('0', "o").replace('1', "l"),
            code.replace('-', " "),
        ] {
            assert_eq!(Recipe::decode(&text), Ok(sample()), "{text}");
        }
    }

    #[test]
    fn any_single_mistyped_character_is_caught() {
        let code = sample().code().trim_start_matches("MIST-").replace('-', "");
        for (i, original) in code.char_indices() {
            for &other in ALPHABET {
                let other = char::from(other);
                if other == original {
                    continue;
                }
                let mut typo = code.clone();
                typo.replace_range(i..i + 1, &other.to_string());
                assert_eq!(Recipe::decode(&typo), Err(INVALID.into()), "{typo}");
            }
        }
        for text in [
            "",
            "MIST",
            "MIST-7MZV-0VZN-0JND",
            "MIST-7MZV-0VZN-0JND-S5CSX",
            "MIST-7MZV-0VZN-0JND-S5CU",
        ] {
            assert_eq!(Recipe::decode(text), Err(INVALID.into()), "{text}");
        }
    }

    /// A checksum anyone can compute must not let an out-of-range field through.
    fn forged(fields: &[(u128, u32)]) -> String {
        let mut bits = Bits::default();
        for &(value, width) in fields {
            bits.put(value, width);
        }
        assert_eq!(bits.1, 72);
        let word = bits.0 << 8 | u128::from(checksum(bits.0));
        (0..CHARS)
            .rev()
            .map(|i| char::from(ALPHABET[(word >> (5 * i)) as usize & 31]))
            .collect()
    }

    #[test]
    fn forged_fields_are_refused_even_with_a_valid_checksum() {
        let valid = [
            (1, 3),
            (0, 4),
            (0, 2),
            (0, 49),
            (0, 3),
            (0, 3),
            (0, 3),
            (0, 2),
            (0, 2),
            (0, 1),
        ];
        assert!(Recipe::decode(&forged(&valid)).is_ok());
        // Lights, ornaments, scene, density, wind, snowman style and flake mode.
        let bad = [
            (2, 3),
            (3, ORNAMENTS),
            (4, 4),
            (5, 5),
            (6, 5),
            (7, 3),
            (8, 3),
        ];
        for (field, value) in bad {
            let mut fields = valid;
            fields[field].0 = value;
            assert_eq!(
                Recipe::decode(&forged(&fields)),
                Err(INVALID.into()),
                "field {field}"
            );
        }
        let mut fields = valid;
        fields[0].0 = 0;
        assert_eq!(Recipe::decode(&forged(&fields)), Err(INVALID.into()));
        fields[0].0 = 2;
        assert_eq!(Recipe::decode(&forged(&fields)), Err(NEWER.into()));
    }

    #[test]
    fn a_kept_breeze_travels_as_the_resting_one() {
        let mut settings = Settings::default();
        assert!(Recipe::of(&settings).wind_resting);
        settings
            .apply(&Command::HoldWind { share: Some(0.3) })
            .unwrap();
        assert!(Recipe::of(&settings).wind_resting);
        settings.set_wind(0);
        let pinned = Recipe::of(&settings);
        assert_eq!((pinned.wind.as_str(), pinned.wind_resting), ("Calm", false));
    }

    #[test]
    fn applying_keeps_size_lights_layer_and_scene_and_lets_the_breeze_rest() {
        let mut settings = Settings {
            tree_size: Some(130),
            tree: Some(Tree {
                light_mode: LightMode::Chase,
                ..Default::default()
            }),
            ..Default::default()
        };
        settings
            .apply(&Command::HoldWind { share: Some(0.3) })
            .unwrap();
        let mut recipe = sample();
        recipe.wind_resting = true;
        recipe.wind = WINDS[DEFAULT_WIND].0.into();
        settings.apply_recipe(&recipe);
        let tree = Tree {
            light_mode: LightMode::Chase,
            ..recipe.tree
        };
        assert_eq!(settings.tree(), tree);
        assert_eq!(settings.tree_size(), 130);
        assert_eq!(settings.scene(), crate::wallpaper::DEFAULT_SCENE);
        assert_eq!((settings.wind.as_ref(), settings.wind_share), (None, None));
        assert_eq!(
            Recipe::of(&settings),
            Recipe {
                scene: settings.scene().into(),
                ..recipe
            }
        );
    }
}
