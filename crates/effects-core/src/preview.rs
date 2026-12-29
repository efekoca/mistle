//! Weather a client looks at without choosing it, and what falls and blows because of it.

use crate::ipc::server::Client;
use crate::ipc::{Command, RecipeTrial, names};
use crate::recipe::Recipe;
use crate::weather::{Automatic, Chosen};
use crate::{DEFAULT_WIND, DENSITIES, Settings, WINDS};

/// A memory and a recipe share this one slot.
#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    pub client: Client,
    density: Option<usize>,
    wind: Wind,
    pub recipe: Option<RecipeTrial>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Wind {
    Keep,
    Rest,
    Preset(usize),
}

impl Preview {
    /// What `command` from a client leaves on show. The latest weather choice wins over any
    /// preview, and a new preview replaces the old one.
    pub fn after(current: Option<Self>, command: &Command, from: Option<Client>) -> Option<Self> {
        let index = |name: &str, presets: Vec<String>| presets.iter().position(|p| p == name);
        let density = |name: &str| index(name, names(&DENSITIES));
        let wind = |name: &str| index(name, names(&WINDS)).map_or(Wind::Keep, Wind::Preset);
        match command {
            Command::Preview {
                density: d,
                wind: w,
            } => Some(Self {
                client: from?,
                density: d.as_deref().and_then(density),
                wind: w.as_deref().map_or(Wind::Keep, wind),
                recipe: None,
            }),
            Command::PreviewRecipe { code } => {
                let recipe = Recipe::decode(code).ok()?;
                Some(Self {
                    client: from?,
                    density: density(&recipe.density),
                    wind: if recipe.wind_resting {
                        Wind::Rest
                    } else {
                        wind(&recipe.wind)
                    },
                    recipe: Some(RecipeTrial {
                        code: recipe.code(),
                        recipe,
                    }),
                })
            }
            Command::EndPreview => current.filter(|p| Some(p.client) != from),
            Command::SetDensity { .. }
            | Command::SetWind { .. }
            | Command::RestWind
            | Command::HoldWind { .. }
            | Command::SetSnowfall { .. }
            | Command::SetAutomaticWeather { .. }
            | Command::ApplyRecipe { .. }
            | Command::ResetEffects => None,
            _ => current,
        }
    }
}

fn wind(preview: Option<&Preview>) -> Wind {
    preview.map_or(Wind::Keep, |p| p.wind)
}

/// Whether a recipe on trial lets the wind rest.
pub fn tries_rest(preview: Option<&Preview>) -> bool {
    wind(preview) == Wind::Rest
}

/// Whether the wind rests over the day: one that was never picked does, and a recipe that lets it.
pub fn rests(settings: &Settings, preview: Option<&Preview>) -> bool {
    match wind(preview) {
        Wind::Keep => settings.wind.is_none(),
        Wind::Rest => true,
        Wind::Preset(_) => false,
    }
}

/// The share of a wind that doesn't rest: what was kept steady, unless a preview shows a wind.
pub fn held_share(settings: &Settings, preview: Option<&Preview>) -> f32 {
    let held = settings.held_share();
    held.filter(|_| wind(preview) == Wind::Keep).unwrap_or(1.0)
}

/// A preview shows its own weather, as choosing it would.
pub fn weather(
    settings: &Settings,
    preview: Option<&Preview>,
    automatic: Option<Automatic>,
) -> Chosen {
    let density = preview.and_then(|p| p.density);
    Chosen {
        density: density.unwrap_or(settings.density()),
        wind: match wind(preview) {
            Wind::Keep => settings.wind(),
            Wind::Rest => DEFAULT_WIND,
            Wind::Preset(wind) => wind,
        },
        snowfall: density.is_some() || settings.snowfall(),
        automatic: automatic.filter(|_| preview.is_none()),
        preview: preview.is_some(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preview(wind: Wind) -> Preview {
        Preview {
            client: 1,
            density: None,
            wind,
            recipe: None,
        }
    }

    #[test]
    fn only_an_untouched_wind_rests_and_a_kept_one_keeps_its_share() {
        let mut s = Settings::default();
        assert!(rests(&s, None) && held_share(&s, None) == 1.0);
        assert!(!rests(&s, Some(&preview(Wind::Preset(0)))));
        s.apply(&Command::HoldWind { share: Some(0.4) }).unwrap();
        assert!(!rests(&s, None));
        assert!(rests(&s, Some(&preview(Wind::Rest))));
        assert_eq!(held_share(&s, None), 0.4);
        assert_eq!(held_share(&s, Some(&preview(Wind::Keep))), 0.4);
        for wind in [Wind::Preset(3), Wind::Rest] {
            assert_eq!(held_share(&s, Some(&preview(wind))), 1.0);
        }
    }

    #[test]
    fn it_shows_its_own_weather_over_an_automatic_or_a_clear_one() {
        let run = Automatic::follow(None, true, 0.0);
        let mut s = Settings::default();
        s.apply(&Command::SetAutomaticWeather { on: true }).unwrap();
        assert_eq!(weather(&s, None, run).automatic, run);
        let windy = preview(Wind::Preset(3));
        let shown = weather(&s, Some(&windy), run);
        assert_eq!((shown.automatic, shown.wind), (None, 3));

        s.apply(&Command::SetSnowfall { on: false }).unwrap();
        assert!(!weather(&s, None, run).snowfall);
        assert!(!weather(&s, Some(&windy), run).snowfall);
        let heavy = Preview {
            density: Some(3),
            ..windy
        };
        let shown = weather(&s, Some(&heavy), run);
        assert_eq!((shown.snowfall, shown.density), (true, 3));
    }

    #[test]
    fn a_choice_ends_it_and_a_recipe_takes_the_memory_slot() {
        let memory = Command::Preview {
            density: Some("Heavy".into()),
            wind: Some("Calm".into()),
        };
        let tried = Preview::after(None, &memory, Some(1)).unwrap();
        assert_eq!((tried.density, tried.wind), (Some(3), Wind::Preset(0)));
        assert_eq!(Preview::after(None, &memory, None), None);
        let after = |command, from| Preview::after(Some(tried.clone()), &command, from);
        let name = String::from;
        for choice in [
            Command::SetDensity {
                name: name("Light"),
            },
            Command::SetWind {
                name: name("Windy"),
            },
            Command::RestWind,
            Command::HoldWind { share: Some(0.5) },
            Command::SetSnowfall { on: false },
            Command::SetAutomaticWeather { on: true },
            Command::ResetEffects,
        ] {
            assert_eq!(after(choice, None), None);
        }
        let same = Some(tried.clone());
        assert_eq!(after(Command::SetFps { fps: 60 }, None), same);
        assert_eq!(after(Command::EndPreview, Some(2)), same);
        assert_eq!(after(Command::EndPreview, Some(1)), None);

        let mut recipe = Recipe::of(&Settings::default());
        recipe.density = "Very heavy".into();
        let code = recipe.code();
        let trial = Command::PreviewRecipe {
            code: code.to_lowercase(),
        };
        let shown = after(trial, Some(2)).unwrap();
        assert_eq!((shown.client, shown.wind), (2, Wind::Rest));
        assert_eq!(shown.recipe.unwrap().code, code);
        let nonsense = Command::PreviewRecipe { code: name("MIST") };
        assert_eq!(after(nonsense, Some(2)), None);
    }
}
