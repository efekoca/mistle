use effects_core::cat::purr::{RATE, WAV};

#[cfg(windows)]
mod wasapi;
#[cfg(windows)]
pub(crate) use wasapi::{OUTPUT, Windows};

/// As long as a frame, so that a fade has no steps.
const RAMP: usize = RATE * 33 / 1000;

#[derive(Default)]
struct Loop {
    cursor: usize,
    gain: f32,
    target: f32,
    remaining: usize,
}

impl Loop {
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
            let i = self.cursor * 2;
            let raw = i16::from_le_bytes([pcm[i], pcm[i + 1]]);
            *sample = (raw as f32 * self.gain).round() as i16;
            self.cursor = (self.cursor + 1) % (pcm.len() / 2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ramps_cross_short_buffers_and_the_loop_wraps_without_a_gap() {
        let count = WAV[44..].len() / 2;
        let mut voice = Loop::new((count - RAMP - 1) as f64 / RATE as f64);
        let mut data = [0; RAMP + 2];
        voice.fill(&mut data[..RAMP / 2], 1.);
        assert!((voice.gain - 0.5).abs() < 1e-4, "{}", voice.gain);
        voice.fill(&mut data[RAMP / 2..], 1.);
        assert_eq!(voice.gain, 1.);
        assert_eq!(voice.cursor, 1);
        assert_eq!(data[RAMP + 1], i16::from_le_bytes([WAV[44], WAV[45]]));
        assert!(data[RAMP].abs_diff(data[RAMP + 1]) < 32);
        voice.fill(&mut data, 0.);
        assert_eq!(voice.gain, 0.);
        assert_eq!(data[RAMP..], [0; 2]);
    }
}
