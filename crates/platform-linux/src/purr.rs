//! The sound of Kiri's purr.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

#[cfg(target_os = "linux")]
mod pulse;
#[cfg(target_os = "linux")]
pub use pulse::{OUTPUT, Pulse, available};

use effects_core::cat::purr::{RATE, WAV};

/// As long as a frame, so that a fade has no steps.
const RAMP: usize = RATE * 33 / 1000;

/// The recording from some place on, over and over.
#[derive(Default)]
struct Loop {
    cursor: usize,
    gain: f32,
    target: f32,
    remaining: usize,
}

impl Loop {
    /// Silent, from `position` seconds on.
    fn new(position: f64) -> Self {
        Self {
            cursor: (position * RATE as f64).round() as usize,
            ..Self::default()
        }
    }

    fn fill(&mut self, samples: &mut [i16], gain: f32) {
        if gain != self.target {
            self.target = gain;
            self.remaining = RAMP;
        }
        let pcm = &WAV[44..];
        for sample in samples {
            if self.remaining != 0 {
                self.gain += (gain - self.gain) / self.remaining as f32;
                self.remaining -= 1;
            }
            let i = self.cursor % (pcm.len() / 2) * 2;
            let raw = i16::from_le_bytes([pcm[i], pcm[i + 1]]);
            *sample = (f32::from(raw) * self.gain).round() as i16;
            self.cursor = i / 2 + 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fade_goes_on_across_buffers_and_the_recording_starts_again_without_a_gap() {
        let count = WAV[44..].len() / 2;
        let mut voice = Loop::new((count - RAMP - 1) as f64 / RATE as f64);
        let mut data = [0; RAMP + 2];
        voice.fill(&mut data[..RAMP / 2], 1.0);
        assert!((voice.gain - 0.5).abs() < 1e-4, "{}", voice.gain);
        voice.fill(&mut data[RAMP / 2..], 1.0);
        assert_eq!((voice.gain, voice.cursor), (1.0, 1));
        assert_eq!(data[RAMP + 1], i16::from_le_bytes([WAV[44], WAV[45]]));
        assert!(data[RAMP].abs_diff(data[RAMP + 1]) < 32);
        voice.fill(&mut data, 0.0);
        assert_eq!(voice.gain, 0.0);
        assert_eq!(data[RAMP..], [0; 2]);
    }
}
