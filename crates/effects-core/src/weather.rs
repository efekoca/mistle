//! The resting wind. On a profile that never picked a wind, the breeze settles into calm spells
//! and picks up again over the day. The chosen wind is a ceiling the result never exceeds.

use crate::Wind;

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

/// SplitMix64 of the knot, in [0, 1).
fn noise(knot: i64) -> f64 {
    let mut z = SEED.wrapping_add((knot as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WINDS;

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
}
