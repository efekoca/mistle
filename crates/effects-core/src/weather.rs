//! Weather that changes by itself.
//!
//! The resting wind: on a profile that never picked a wind, the breeze settles into calm spells
//! and picks up again over the day. The chosen wind is a ceiling the result never exceeds.
//!
//! Automatic weather: snow and wind come and go in spells of a few minutes, with clear ones between.

use crate::{DEFAULT_DENSITY, DEFAULT_WIND, DENSITIES, Density, WINDS, Wind};

/// The calmest share of the ceiling's drift.
const FLOOR: f64 = 0.3;
/// Minutes between the knots of the slow variation; not a divisor of a day, so days differ.
const SPELL: f64 = 47.0;
/// Fastest change of the share per minute, above the curve's own steepest slope.
const MAX_RATE: f64 = 0.015;
const SEED: u64 = 0x6d69_7374_6c65;

/// Share of the ceiling's drift at `minutes` of local time since the epoch.
pub fn share(minutes: f64) -> f64 {
    let hour = minutes.rem_euclid(1440.0) / 60.0;
    FLOOR + (1.0 - FLOOR) * daylight(hour) * (0.55 + 0.45 * spell(minutes))
}

/// Calm nights, a fresh morning, the strongest breeze around midday.
fn daylight(hour: f64) -> f64 {
    const KNOTS: [(f64, f64); 6] = [
        (0.0, 0.45),
        (6.5, 0.6),
        (12.0, 1.0),
        (17.5, 0.8),
        (22.0, 0.5),
        (24.0, 0.45),
    ];
    let i = KNOTS
        .windows(2)
        .position(|k| hour < k[1].0)
        .unwrap_or(KNOTS.len() - 2);
    let ((h0, v0), (h1, v1)) = (KNOTS[i], KNOTS[i + 1]);
    v0 + (v1 - v0) * smooth((hour - h0) / (h1 - h0))
}

fn spell(minutes: f64) -> f64 {
    let at = minutes / SPELL;
    let knot = at.floor();
    let (a, b) = (noise(knot as i64), noise(knot as i64 + 1));
    a + (b - a) * smooth(at - knot)
}

fn smooth(t: f64) -> f64 {
    t * t * (3.0 - 2.0 * t)
}

fn noise(knot: i64) -> f64 {
    noise_of(SEED, knot)
}

/// SplitMix64 of the knot, in [0, 1).
fn noise_of(seed: u64, knot: i64) -> f64 {
    let mut z = seed.wrapping_add((knot as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15));
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
}

/// Follows `share`, easing over jumps of the wall clock (time zone, daylight saving) instead of
/// gusting. After a long gap such as sleep it starts again from the curve.
#[derive(Debug, Default)]
pub struct RestingWind(Option<(f64, f64)>);

impl RestingWind {
    pub const fn new() -> Self {
        Self(None)
    }

    /// `now` is monotonic seconds, `minutes` local wall-clock minutes since the epoch. While
    /// `held` (battery, Low Power Mode, Reduce Motion) the share stays put and later eases on.
    pub fn update(&mut self, now: f64, minutes: f64, held: bool) -> f64 {
        let target = share(minutes);
        let value = match self.0 {
            Some((_, old)) if held => old,
            Some((at, old)) => {
                let step = MAX_RATE * ((now - at) / 60.0).max(0.0);
                old + (target - old).clamp(-step, step)
            }
            None => target,
        };
        self.0 = Some((now, value));
        value
    }
}

/// `ceiling` eased by `share`. The swirl settles less than the drift so the snow never looks still.
pub fn rested(ceiling: Wind, share: f32) -> Wind {
    let share = share.clamp(0.0, 1.0);
    Wind {
        swirl: ceiling.swirl * (0.6 + 0.4 * share),
        drift: ceiling.drift * share,
    }
}

/// What falls and blows at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weather {
    pub density: Density,
    pub wind: Wind,
    /// The density and wind presets it is, or is closest to, for what only knows those.
    pub presets: (usize, usize),
    /// Shown for a moment, so the sky shouldn't take its time.
    pub preview: bool,
}

/// The weather asked for, previews included.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chosen {
    pub density: usize,
    pub wind: usize,
    pub snowfall: bool,
    /// Takes the place of both presets.
    pub automatic: Option<Automatic>,
    pub preview: bool,
}

impl Chosen {
    pub const DEFAULT: Self = Self {
        density: DEFAULT_DENSITY,
        wind: DEFAULT_WIND,
        snowfall: true,
        automatic: None,
        preview: false,
    };

    /// The weather at `now`, with the wind preset at `share` of its strength.
    pub fn at(&self, now: f64, share: f32) -> Weather {
        let mut weather = match self.automatic {
            Some(automatic) => automatic.at(now),
            None => Weather {
                density: DENSITIES[self.density].1,
                wind: rested(WINDS[self.wind].1, share),
                presets: (self.density, self.wind),
                preview: self.preview,
            },
        };
        if !self.snowfall {
            weather.density.flakes = 0;
        }
        weather
    }
}

impl Default for Chosen {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The place of the preset whose value is closest to `to`.
pub(crate) fn nearest<T>(presets: &[(&str, T)], to: f32, value: impl Fn(&T) -> f32) -> usize {
    let distance = |i: &usize| (value(&presets[*i].1) - to).abs();
    (0..presets.len())
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
        .unwrap_or_default()
}

/// Mean length of a spell of snow and of wind, in seconds. A real one is up to a third longer or
/// shorter.
const SNOW_SPELL: f64 = 420.0;
const WIND_SPELL: f64 = 300.0;
/// The part of a spell spent changing to the next one.
const TURN: f64 = 0.45;
/// How often a spell that may be clear is.
const CLEAR: f64 = 0.6;
/// Snow the weather opens with, so that turning it on never looks like turning snow off.
const OPENING: f64 = 0.5;

/// Automatic weather since it was turned on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Automatic {
    since: f64,
    seed: u64,
}

impl Automatic {
    /// `now` is monotonic seconds, and `seed` makes this run differ from the last.
    pub fn new(now: f64, seed: u64) -> Self {
        Self { since: now, seed }
    }

    /// The run that is on, a new one, or none, as the setting says.
    pub fn follow(run: Option<Self>, on: bool, now: f64) -> Option<Self> {
        let seed = || {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos() as u64)
        };
        on.then(|| run.unwrap_or_else(|| Self::new(now, seed())))
    }

    pub fn at(&self, now: f64) -> Weather {
        let elapsed = (now - self.since).max(0.0);
        let snow = turning(elapsed / SNOW_SPELL, self.seed, |k| self.snow(k));
        let wind = turning(elapsed / WIND_SPELL, !self.seed, |k| self.wind(k));
        let density = snowfall(snow);
        let wind = blowing((0.75 * wind + 0.25 * snow) as f32);
        Weather {
            density,
            wind,
            presets: (
                nearest(&DENSITIES, density.flakes as f32, |d| d.flakes as f32),
                nearest(&WINDS, wind.drift, |w| w.drift),
            ),
            preview: false,
        }
    }

    fn snow(&self, spell: i64) -> f64 {
        if spell <= 0 {
            return OPENING;
        }
        // Every other spell at most, so it never stays dry for long.
        if spell % 2 == 1 && noise_of(self.seed ^ (SEED << 8), spell) < CLEAR {
            return 0.0;
        }
        // The first change after opening is one to notice.
        let least = if spell == 1 { 0.85 } else { 0.25 };
        least + (1.0 - least) * noise_of(self.seed ^ SEED, spell).powf(1.4)
    }

    fn wind(&self, spell: i64) -> f64 {
        noise_of(!self.seed ^ SEED, spell)
    }
}

/// A value that holds for each spell and turns smoothly into the next.
fn turning(at: f64, seed: u64, value: impl Fn(i64) -> f64) -> f64 {
    let start = |k: i64| k as f64 + (noise_of(seed, k) - 0.5) / 3.0 * f64::from(k > 0);
    let mut spell = at.floor() as i64;
    if at < start(spell) {
        spell -= 1;
    } else if at >= start(spell + 1) {
        spell += 1;
    }
    let (from, to) = (start(spell), start(spell + 1));
    let turn = ((at - from) / (to - from) - (1.0 - TURN)) / TURN;
    let (now, next) = (value(spell), value(spell + 1));
    now + (next - now) * smooth(turn.clamp(0.0, 1.0))
}

/// From none at 0 to the Heavy preset at 1.
fn snowfall(share: f64) -> Density {
    let share = share.clamp(0.0, 1.0) as f32;
    let (light, heavy) = (DENSITIES[1].1, DENSITIES[3].1);
    Density {
        flakes: (heavy.flakes as f32 * share.powf(1.7)).round() as u32,
        front_share: light.front_share + (heavy.front_share - light.front_share) * share,
        front_alpha: light.front_alpha + (heavy.front_alpha - light.front_alpha) * share,
    }
}

/// From the Calm preset at 0 to the Windy preset at 1.
fn blowing(share: f32) -> Wind {
    let at = share.clamp(0.0, 1.0) * 2.0;
    let i = (at as usize).min(1);
    let (a, b, t) = (WINDS[i].1, WINDS[i + 1].1, at - i as f32);
    Wind {
        swirl: a.swirl + (b.swirl - a.swirl) * t,
        drift: a.drift + (b.drift - a.drift) * t,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: f64 = 1440.0;
    // Tuesday 15 December 2026, local midnight.
    const START: f64 = 29_954_880.0;

    fn week() -> impl Iterator<Item = f64> {
        (0..7 * 1440).map(|m| START + f64::from(m))
    }

    #[test]
    fn the_breeze_is_a_ceiling_and_never_stills() {
        for m in week() {
            let s = share(m);
            assert!((FLOOR..=1.0).contains(&s), "{s} at minute {m}");
        }
        for (_, wind) in WINDS {
            for s in [0.0, 0.3, 0.7, 1.0, 1.5] {
                let r = rested(wind, s);
                assert!(r.swirl <= wind.swirl && r.drift <= wind.drift);
            }
        }
    }

    #[test]
    fn it_changes_slowly_enough_to_never_gust() {
        let steepest = week()
            .map(|m| (share(m + 1.0) - share(m)).abs())
            .fold(0.0, f64::max);
        assert!(steepest <= MAX_RATE, "{steepest} per minute");
    }

    #[test]
    fn a_week_holds_calm_spells_and_full_breezes_and_no_two_days_repeat() {
        let shares: Vec<f64> = week().map(share).collect();
        assert!(shares.iter().any(|&s| s < 0.5));
        assert!(shares.iter().any(|&s| s > 0.9));
        let noon = |d: f64| share(START + d * DAY + 720.0);
        assert!((0..6).all(|d| (noon(f64::from(d)) - noon(f64::from(d + 1))).abs() > 1e-6));
    }

    #[test]
    fn nights_are_calmer_than_middays() {
        let mean = |hour: f64| {
            (0..30)
                .map(|d| share(START + f64::from(d) * DAY + hour * 60.0))
                .sum::<f64>()
                / 30.0
        };
        assert!(mean(2.0) + 0.2 < mean(12.0));
    }

    #[test]
    fn a_clock_jump_eases_and_a_long_gap_starts_from_the_curve() {
        let mut wind = RestingWind::new();
        let first = wind.update(0.0, START + 720.0, false);
        assert_eq!(first, share(START + 720.0));
        // The wall clock jumps ten hours (a new time zone) within 30 s.
        let eased = wind.update(30.0, START + 120.0, false);
        assert!((eased - first).abs() <= MAX_RATE * 0.5 + 1e-12);
        let woke = wind.update(8.0 * 3600.0, START + 1200.0, false);
        assert_eq!(woke, share(START + 1200.0));
    }

    #[test]
    fn a_held_breeze_stays_put_and_eases_on_afterwards() {
        let mut wind = RestingWind::new();
        let first = wind.update(0.0, START + 120.0, false);
        let mut now = 0.0;
        for m in (150..840).step_by(30) {
            now += 1800.0;
            assert_eq!(wind.update(now, START + f64::from(m), true), first);
        }
        let target = share(START + 840.0);
        assert!((target - first).abs() > MAX_RATE);
        let resumed = wind.update(now + 60.0, START + 841.0, false);
        assert!((resumed - first).abs() <= MAX_RATE + 1e-12);
    }

    /// One day of automatic weather in five-second steps, for several runs.
    fn automatic_days() -> impl Iterator<Item = Vec<Weather>> {
        (0..12).map(|seed| {
            let weather = Automatic::new(100.0, seed * 977 + 5);
            (0..17_280)
                .map(|i| weather.at(100.0 + f64::from(i) * 5.0))
                .collect()
        })
    }

    #[test]
    fn automatic_weather_opens_with_snow_and_soon_changes() {
        for seed in 0..50 {
            let weather = Automatic::new(9.0, seed);
            let opening = weather.at(9.0).density.flakes;
            assert!((1500..=3000).contains(&opening), "{opening}");
            assert_eq!(weather.at(8.0), weather.at(9.0));
            let changed = |i| {
                let flakes = weather.at(9.0 + f64::from(i) * 5.0).density.flakes;
                flakes.abs_diff(opening) > 1500
            };
            assert!(
                (0..130).any(changed),
                "no change within 11 minutes for {seed}"
            );
        }
    }

    #[test]
    fn automatic_weather_has_clear_spells_showers_calm_and_wind() {
        for day in automatic_days() {
            let share = |test: &dyn Fn(&Weather) -> bool| {
                day.iter().filter(|w| test(w)).count() as f64 / day.len() as f64
            };
            let clear = share(&|w| w.density.flakes == 0);
            assert!((0.05..0.35).contains(&clear), "clear {clear}");
            assert!(share(&|w| w.density.flakes > 4000) > 0.02);
            assert!(share(&|w| w.wind.drift < 7.0) > 0.05);
            assert!(share(&|w| w.wind.drift > 20.0) > 0.05);
            let dry = day.split(|w| w.density.flakes > 0).map(<[_]>::len).max();
            assert!(dry.unwrap() * 5 < 15 * 60, "dry for {dry:?} steps");
        }
    }

    /// Performance is measured with 3,000 flakes falling. Flakes that nothing replaces are run
    /// for up to 160 more seconds, until the last of them has landed.
    #[test]
    fn automatic_weather_costs_less_than_the_measured_scene() {
        for day in automatic_days() {
            let flakes: Vec<_> = day.iter().map(|w| w.density.flakes).collect();
            let run = flakes.windows(160 / 5 + 1).map(|w| w.iter().max().unwrap());
            let mean = f64::from(run.clone().sum::<u32>()) / run.len() as f64;
            assert!(mean < 2900.0, "{mean}");
            assert!(
                day.iter()
                    .all(|w| w.density.flakes <= DENSITIES[3].1.flakes)
            );
            assert!(day.iter().all(|w| w.wind.drift <= WINDS[2].1.drift));
        }
    }

    #[test]
    fn automatic_weather_turns_slowly_and_no_two_runs_match() {
        let days: Vec<_> = automatic_days().collect();
        for day in &days {
            for pair in day.windows(2) {
                let flakes = pair[0].density.flakes.abs_diff(pair[1].density.flakes);
                let drift = (pair[0].wind.drift - pair[1].wind.drift).abs();
                assert!(flakes <= 600, "{flakes} flakes in five seconds");
                assert!(drift <= 2.4, "{drift} pt/s in five seconds");
            }
        }
        assert!(days.windows(2).all(|d| d[0] != d[1]));
    }

    #[test]
    fn automatic_weather_names_the_presets_it_is_closest_to() {
        let run = Automatic::new(0.0, 7);
        for t in 0..2000 {
            let weather = run.at(f64::from(t) * 5.0);
            let (density, wind) = weather.presets;
            let off = |i: usize| DENSITIES[i].1.flakes.abs_diff(weather.density.flakes);
            assert!((0..DENSITIES.len()).all(|i| off(i) >= off(density)));
            let off = |i: usize| (WINDS[i].1.drift - weather.wind.drift).abs();
            assert!((0..WINDS.len()).all(|i| off(i) >= off(wind)));
        }
    }

    #[test]
    fn the_chosen_weather_is_the_presets_until_it_is_automatic_or_off() {
        let mut chosen = Chosen {
            density: 4,
            wind: 3,
            ..Chosen::DEFAULT
        };
        let weather = chosen.at(0.0, 0.5);
        assert_eq!(weather.density, DENSITIES[4].1);
        assert_eq!(weather.wind, rested(WINDS[3].1, 0.5));
        assert_eq!(weather.presets, (4, 3));

        chosen.snowfall = false;
        let off = chosen.at(0.0, 0.5);
        assert_eq!(off.density.flakes, 0);
        assert_eq!((off.wind, off.presets), (weather.wind, (4, 3)));

        let run = Automatic::follow(None, true, 10.0).unwrap();
        chosen.automatic = Some(run);
        assert_eq!(chosen.at(900.0, 0.5).wind, run.at(900.0).wind);
        assert_eq!(chosen.at(900.0, 0.5).density.flakes, 0);
        chosen.snowfall = true;
        assert_eq!(chosen.at(900.0, 0.5), run.at(900.0));

        assert_eq!(Automatic::follow(Some(run), true, 900.0), Some(run));
        assert_eq!(Automatic::follow(Some(run), false, 900.0), None);
    }
}
