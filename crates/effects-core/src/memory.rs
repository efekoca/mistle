//! A single offered print can cover, but never implicitly replace, a kept one.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::ipc::{Light, Memory};
use crate::weather::nearest;
use crate::{DENSITIES, SnowmanStyle, WINDS, persistence};

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct Memories {
    offered: Option<Memory>,
    kept: Option<Memory>,
    /// The local day of the last offer. Recipes carry no date.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    offered_on: Option<i64>,
}

impl Memories {
    pub fn recover(path: &Path) -> std::io::Result<Self> {
        let mut cards: Self = persistence::load(path, true)?;
        // Forget acts on the slot. Home must ask for confirmation for that same slot.
        if let Some(card) = &mut cards.offered {
            card.kept = false;
        }
        if let Some(card) = &mut cards.kept {
            card.kept = true;
        }
        Ok(cards)
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        persistence::save(path, self)
    }

    pub fn visible(&self) -> Option<&Memory> {
        self.offered.as_ref().or(self.kept.as_ref())
    }

    /// Called when the user has just built a snowman of `balls` balls, with local wall-clock
    /// minutes since the epoch. Today's card grows with a third ball while it is only offered;
    /// it keeps its first light and weather. A clock set back waits for a later day.
    pub fn offer(
        &mut self,
        minutes: i64,
        balls: usize,
        style: SnowmanStyle,
        density: usize,
        drift: f32,
    ) -> bool {
        let day = minutes.div_euclid(1440);
        let balls = balls as u8;
        if self.offered_on.is_some_and(|last| last >= day) {
            let today = self.offered_on == Some(day);
            return match &mut self.offered {
                Some(card) if today && card.balls < balls => {
                    card.balls = balls;
                    true
                }
                _ => false,
            };
        }
        let wind = nearest(&WINDS, drift, |w| w.drift);
        self.offered = Some(Memory {
            style,
            balls,
            wind: WINDS[wind].0.into(),
            density: DENSITIES[density].0.into(),
            light: match minutes.rem_euclid(1440) / 60 {
                6..=10 => Light::Morning,
                11..=16 => Light::Day,
                17..=20 => Light::Evening,
                _ => Light::Night,
            },
            kept: false,
        });
        self.offered_on = Some(day);
        true
    }

    pub fn keep(&mut self) -> bool {
        let Some(mut card) = self.offered.take() else {
            return false;
        };
        card.kept = true;
        self.kept = Some(card);
        true
    }

    pub fn forget(&mut self) -> bool {
        self.offered.take().or_else(|| self.kept.take()).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::weather;

    fn offer(cards: &mut Memories, hour: i64) -> bool {
        cards.offer(hour * 60, 2, SnowmanStyle::Beanie, 2, WINDS[1].1.drift)
    }

    #[test]
    fn local_light_and_the_nearest_felt_wind() {
        use Light::*;
        for (hour, light) in [
            (5, Night),
            (6, Morning),
            (10, Morning),
            (11, Day),
            (16, Day),
            (17, Evening),
            (20, Evening),
            (21, Night),
        ] {
            let mut cards = Memories::default();
            assert!(offer(&mut cards, hour));
            let card = cards.visible().unwrap();
            assert_eq!(card.light, light);
            assert_eq!(card.wind, "Breeze");
            assert_eq!(card.density, "Moderate");
            assert_eq!(card.style, SnowmanStyle::Beanie);
            assert_eq!(card.balls, 2);
            assert!(!card.kept);
        }
        let mut cards = Memories::default();
        let drift = weather::rested(WINDS[1].1, weather::share(0.) as f32).drift;
        assert!(cards.offer(0, 2, SnowmanStyle::Plain, 0, drift));
        assert_eq!(cards.visible().unwrap().wind, "Calm");
    }

    #[test]
    fn one_per_local_day_even_after_forgetting_or_clock_rollback() {
        let mut cards = Memories::default();
        assert!(!cards.keep());
        assert!(!cards.forget());
        assert!(offer(&mut cards, 23));
        assert!(cards.keep());
        assert!(!cards.keep());
        assert!(offer(&mut cards, 24 + 8));
        assert!(!offer(&mut cards, 24 + 18));
        assert_eq!(cards.visible().unwrap().light, Light::Morning);
        assert!(offer(&mut cards, 48 + 12));
        assert_eq!(cards.visible().unwrap().light, Light::Day);
        assert!(cards.forget());
        assert!(cards.visible().unwrap().kept);
        assert_eq!(cards.visible().unwrap().light, Light::Night);
        assert!(!offer(&mut cards, 24));
        assert!(!offer(&mut cards, 48 + 17));
        assert!(offer(&mut cards, 72 + 18));
        assert!(cards.keep());
        assert_eq!(cards.visible().unwrap().light, Light::Evening);
        assert!(cards.forget());
        assert!(cards.visible().is_none());
    }

    #[test]
    fn only_todays_offered_card_grows_with_a_third_ball() {
        let mut cards = Memories::default();
        let mut at = |hour: i64, balls| {
            let style = SnowmanStyle::Plain;
            cards.offer(hour * 60, balls, style, 0, WINDS[0].1.drift)
        };
        assert!(at(8, 2));
        assert!(!at(9, 2));
        assert!(at(18, 3));
        assert!(!at(19, 3));
        assert!(!at(20, 2));
        let card = cards.visible().unwrap();
        assert_eq!((card.balls, card.light), (3, Light::Morning));

        let mut cards = Memories::default();
        assert!(cards.offer(8 * 60, 2, SnowmanStyle::Plain, 0, 0.));
        assert!(cards.keep());
        assert!(!cards.offer(9 * 60, 3, SnowmanStyle::Plain, 0, 0.));
        assert_eq!(cards.visible().unwrap().balls, 2);
        assert!(cards.offer(32 * 60, 2, SnowmanStyle::Plain, 0, 0.));
        assert!(cards.forget());
        assert!(!cards.offer(33 * 60, 3, SnowmanStyle::Plain, 0, 0.));
        assert_eq!(cards.visible().unwrap().balls, 2);
        assert!(cards.offer(56 * 60, 3, SnowmanStyle::Plain, 0, 0.));
        assert_eq!(cards.visible().unwrap().balls, 3);
        assert!(!cards.offer(40 * 60, 3, SnowmanStyle::Plain, 0, 0.));
    }

    #[test]
    fn local_midnight_reopens_the_offer_even_within_one_utc_day() {
        let mut cards = Memories::default();
        let mut at = |utc: i64| cards.offer(utc + 180, 2, SnowmanStyle::Plain, 0, WINDS[2].1.drift);
        assert!(at(20 * 60 + 59));
        assert!(at(21 * 60));
        assert!(!at(24 * 60));
        assert_eq!(cards.visible().unwrap().light, Light::Night);
    }

    #[test]
    fn a_missing_kept_slot_recovers_the_saved_card() {
        let dir = std::env::temp_dir().join(format!("mistle-kept-{}", std::process::id()));
        let path = dir.join("memory.json");
        let mut cards = Memories::default();
        assert!(offer(&mut cards, 23));
        assert!(cards.keep());
        cards.save(&path).unwrap();
        for half in [
            r#"{"schema":1,"offered":null,"offered_on":0}"#,
            r#"{"offered":null}"#,
        ] {
            std::fs::write(&path, half).unwrap();
            let cards = Memories::recover(&path).unwrap();
            assert!(cards.visible().unwrap().kept, "{half}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn recovery_preserves_the_daily_limit_and_cannot_resurrect_a_forgotten_card() {
        let dir = std::env::temp_dir().join(format!("mistle-memory-{}", std::process::id()));
        let path = dir.join("memory.json");
        let mut cards = Memories::recover(&path).unwrap();
        assert!(offer(&mut cards, 23));
        assert!(cards.keep());
        assert!(offer(&mut cards, 32));
        cards.save(&path).unwrap();
        let mut json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(json.as_object().unwrap().len(), 4);
        assert_eq!(json["offered_on"], 1);
        assert_eq!(json["offered"].as_object().unwrap().len(), 6);
        json["offered"]["kept"] = true.into();
        json["kept"]["kept"] = false.into();
        std::fs::write(&path, json.to_string()).unwrap();
        let mut cards = Memories::recover(&path).unwrap();
        assert!(!cards.visible().unwrap().kept);
        assert!(cards.forget());
        assert!(cards.visible().unwrap().kept);
        std::fs::create_dir(path.with_extension("partial")).unwrap();
        assert!(cards.save(&path).is_err());
        assert!(!Memories::recover(&path).unwrap().visible().unwrap().kept);
        std::fs::remove_dir(path.with_extension("partial")).unwrap();
        cards.save(&path).unwrap();
        std::fs::write(&path, "{").unwrap();
        let mut cards = Memories::recover(&path).unwrap();
        assert!(cards.visible().unwrap().kept);
        assert!(cards.forget());
        cards.save(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let mut cards = Memories::recover(&path).unwrap();
        assert!(cards.visible().is_none());
        assert!(!offer(&mut cards, 47));
        assert!(offer(&mut cards, 48));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
