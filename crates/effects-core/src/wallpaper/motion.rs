//! Shared wallpaper-motion timing and lighthouse flash curve for macOS and Windows.

use std::f64::consts::TAU;

use crate::wallpaper::{Light, MotionScene};
use crate::{MotionLevel, WINDS};

/// Normal wallpaper-motion frame period (15 fps).
pub const NORMAL_FRAME_PERIOD: f64 = 1.0 / 15.0;

/// Power-saving wallpaper-motion frame period (7.5 fps).
pub const POWER_SAVING_FRAME_PERIOD: f64 = 2.0 / 15.0;

/// Cadence slack so ticks right on a display-link boundary are never skipped.
pub const FRAME_DUE_SLACK: f64 = 0.001;

/// Rotating Fresnel-lens flash period in seconds (Fl 6s maritime characteristic).
pub const LIGHTHOUSE_PERIOD: f64 = 6.0;

/// Constant steady glow level when Reduce Motion is active (no flashing).
pub const LIGHTHOUSE_REDUCED_LEVEL: f32 = 0.22;

/// Number of `f32` lanes in the `Aurora` shader uniform buffer.
pub const UNIFORM_FLOATS: usize = 16;

/// Seconds in one lap of the slow clock behind the clouds and mist, in calm air.
pub const LAP: f64 = 900.0;

/// Seconds in which the scene comes to life when the motion layer appears.
pub const ARRIVAL: f64 = 1.5;

/// Smooth periodic lighthouse breathing envelope in `0.0..=1.0`.
///
/// Uses a `c^3` swell on a 6-second cycle (clear pulse with ~2.5 s of calm between flashes).
/// Under Reduce Motion it holds a steady, gentle light with no flashing.
pub fn lighthouse_flash(seconds: f64, reduce_motion: bool) -> f32 {
    if reduce_motion {
        return LIGHTHOUSE_REDUCED_LEVEL;
    }
    let phase = seconds.rem_euclid(LIGHTHOUSE_PERIOD) / LIGHTHOUSE_PERIOD;
    let c = 0.5 + 0.5 * (TAU * phase).cos();
    (c * c * c) as f32
}

/// Target frame period in seconds (15 fps normal, 7.5 fps in power saving).
pub const fn frame_period(power_saving: bool) -> f64 {
    if power_saving {
        POWER_SAVING_FRAME_PERIOD
    } else {
        NORMAL_FRAME_PERIOD
    }
}

/// True when the next wallpaper-motion frame is due at monotonic time `now` (seconds).
pub fn due(last: Option<f64>, now: f64, power_saving: bool) -> bool {
    let period = frame_period(power_saving);
    last.is_none_or(|t| now - t >= period - FRAME_DUE_SLACK)
}

/// Phase-integrated clock shared by macOS and Windows wallpaper motion.
///
/// Integrates phase across speed changes instead of multiplying uptime by a new speed so switching
/// `MotionLevel`, `wind`, or `details` eases smoothly without visual jumps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionClock {
    pub last: f64,
    pub seconds: f64,
    pub amount: f64,
    pub rate: f64,
    pub drift: f64,
    pub detail_mix: f64,
    /// Part of the slow lap already done, `0.0..1.0`. The wind and the level hurry it.
    pub lap: f64,
    pub arrival: f64,
}

impl MotionClock {
    pub fn sample(
        previous: Option<Self>,
        now: f64,
        level: MotionLevel,
        wind: usize,
        details: bool,
    ) -> Self {
        let level_index = match level {
            MotionLevel::Gentle => 0u8,
            MotionLevel::Natural => 1u8,
            MotionLevel::Vivid => 2u8,
        };
        let max_wind = WINDS.len() - 1;
        let drift = wind.min(max_wind) as f64 / max_wind as f64;
        let period = [20.0, 14.0, 10.0][usize::from(level_index)];
        let rate = 20.0 / period;
        let amount = f64::from(level_index);
        let Some(old) = previous else {
            return Self {
                last: now,
                seconds: now.rem_euclid(period) * rate,
                amount,
                rate,
                drift,
                detail_mix: if details { 1.0 } else { 0.0 },
                lap: (now / LAP).rem_euclid(1.0),
                arrival: 0.0,
            };
        };
        let dt = (now - old.last).max(0.0);
        let pace = (0.8 + 0.2 * old.amount) * (1.0 + 1.8 * old.drift);
        let blend = 1.0 - (-dt / 0.2).exp();
        let fade = dt / 0.35;
        Self {
            last: now,
            seconds: (old.seconds + dt * old.rate).rem_euclid(20.0),
            amount: old.amount + blend * (amount - old.amount),
            rate: old.rate + blend * (rate - old.rate),
            drift: old.drift + (1.0 - (-dt / 0.8).exp()) * (drift - old.drift),
            detail_mix: if details {
                (old.detail_mix + fade).min(1.0)
            } else {
                (old.detail_mix - fade).max(0.0)
            },
            lap: (old.lap + dt * pace / LAP).rem_euclid(1.0),
            arrival: (old.arrival + dt / ARRIVAL).min(1.0),
        }
    }

    /// True when the next wallpaper-motion frame is due at monotonic time `now` (seconds).
    pub fn due(last: Option<f64>, now: f64, power_saving: bool) -> bool {
        due(last, now, power_saving)
    }
}

/// Packs the `Aurora` shader uniform buffer shared by Metal and Direct3D 11. `artwork` is the
/// visible rectangle in the original file, then the size of that file.
pub fn motion_uniforms(
    artwork: [f32; 6],
    scene: MotionScene,
    light: Light,
    now: f64,
    clock: &MotionClock,
    reduce_motion: bool,
) -> [f32; UNIFORM_FLOATS] {
    let mut params = [0.0f32; UNIFORM_FLOATS];
    params[..6].copy_from_slice(&artwork);
    params[6] = lighthouse_flash(now, reduce_motion);
    params[7] = light.lamps;
    params[8] = clock.amount as f32;
    params[9] = clock.seconds as f32;
    params[10] = f32::from(scene as u8);
    params[11] = clock.drift as f32;
    params[12] = light.daylight;
    params[13] = light.stars;
    params[14] = clock.lap as f32;
    params[15] = clock.arrival as f32;
    params
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lighthouse_flash_peaks_smoothly_every_six_seconds_and_stays_calm_between_flashes() {
        assert!((lighthouse_flash(0.0, false) - 1.0).abs() < 1e-6);
        assert!((lighthouse_flash(LIGHTHOUSE_PERIOD, false) - 1.0).abs() < 1e-6);
        assert!((lighthouse_flash(12.0, false) - 1.0).abs() < 1e-6);
        assert!(lighthouse_flash(LIGHTHOUSE_PERIOD * 0.5, false) < 1e-6);

        // Negative or large timestamps wrap cleanly onto the 6-second cycle.
        for offset in [0.0, 0.4, 1.1, 2.7, 4.9] {
            let a = lighthouse_flash(offset, false);
            let b = lighthouse_flash(offset + LIGHTHOUSE_PERIOD * 100.0, false);
            let c = lighthouse_flash(offset - LIGHTHOUSE_PERIOD * 3.0, false);
            assert!((a - b).abs() < 1e-5, "{offset}: {a} vs {b}");
            assert!((a - c).abs() < 1e-5, "{offset}: {a} vs {c}");
        }

        // Smooth rise and fall at 15 fps with no hard pop across the entire cycle (including wrap).
        let steps = (LIGHTHOUSE_PERIOD * 15.0) as usize;
        let samples: Vec<f32> = (0..steps)
            .map(|i| lighthouse_flash(i as f64 / 15.0, false))
            .collect();
        for i in 0..steps {
            let curr = samples[i];
            let next = samples[(i + 1) % steps];
            assert!((0.0..=1.0).contains(&curr));
            let jump = (next - curr).abs();
            assert!(jump <= 0.06, "step {i}: {curr} -> {next} (jump {jump})");
        }

        // Clear, smooth pulse: ~1.8 s above 0.5 with ~2.5 s of calm (below 0.05) between flashes.
        let bright = samples.iter().filter(|&&v| v >= 0.5).count();
        let quiet = samples.iter().filter(|&&v| v < 0.05).count();
        assert!((22..=32).contains(&bright), "bright frames: {bright}");
        assert!(
            (32..=42).contains(&quiet),
            "quiet frames: {quiet} of {steps}"
        );
    }

    #[test]
    fn lighthouse_flash_under_reduce_motion_is_steady_and_gentle() {
        for i in 0..120 {
            let t = i as f64 * 0.15;
            let level = lighthouse_flash(t, true);
            assert_eq!(level, LIGHTHOUSE_REDUCED_LEVEL, "at {t}s");
            assert!(level > 0.0 && level < 0.4);
        }
    }

    #[test]
    fn motion_uniforms_pack_beacon_clock_scene_wind_and_light() {
        let artwork = [0.0, 0.0, 3840.0, 2160.0, 3840.0, 2160.0];
        let light = Light::at(18 * 60);
        let clock = MotionClock::sample(None, 3.0, MotionLevel::Natural, 2, false);
        let clock = MotionClock::sample(Some(clock), 3.75, MotionLevel::Natural, 2, false);
        let pack = |now, still| {
            motion_uniforms(artwork, MotionScene::AuroraFjord, light, now, &clock, still)
        };
        let normal = pack(3.0, false);
        assert!(normal[6] < 1e-6);
        assert_eq!(normal[7], light.lamps);
        assert_eq!(normal[8], 1.0);
        assert_eq!(normal[10], 0.0);
        assert_eq!(normal[12..], [0.3, 0.4, clock.lap as f32, 0.5]);

        assert_eq!(pack(3.0, true)[6], LIGHTHOUSE_REDUCED_LEVEL);
        assert_eq!(pack(0.0, true)[6], LIGHTHOUSE_REDUCED_LEVEL);
    }

    #[test]
    fn the_slow_lap_never_jumps_and_only_the_wind_and_level_hurry_it() {
        let lap = |level, wind| {
            let mut clock = MotionClock::sample(None, LAP - 1.0, level, wind, false);
            let mut done = 0.0;
            for frame in 1..=30 {
                let now = LAP - 1.0 + f64::from(frame) / 15.0;
                let next = MotionClock::sample(Some(clock), now, level, wind, false);
                let step = (next.lap - clock.lap).rem_euclid(1.0);
                assert!((0.0..1.0).contains(&next.lap) && step < 0.001, "{step}");
                done += step;
                clock = next;
            }
            done * LAP
        };
        let calm = lap(MotionLevel::Natural, 0);
        assert!((1.99..=2.01).contains(&calm), "{calm} s of the lap in 2 s");
        assert!(lap(MotionLevel::Gentle, 0) < calm);
        assert!(lap(MotionLevel::Vivid, 0) > calm);
        assert!(lap(MotionLevel::Natural, WINDS.len() - 1) > 2.0 * calm);
    }

    #[test]
    fn a_scene_comes_to_life_gently() {
        let mut clock = MotionClock::sample(None, 5.0, MotionLevel::Natural, 1, false);
        assert_eq!(clock.arrival, 0.0);
        for (now, arrival) in [(5.75, 0.5), (6.5, 1.0), (60.0, 1.0)] {
            clock = MotionClock::sample(Some(clock), now, MotionLevel::Natural, 1, false);
            assert_eq!(clock.arrival, arrival);
        }
    }
}
