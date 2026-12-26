//! All deadlines use the same active milliseconds as the cat's gestures.
use super::{CatSchedule, Ms, State};

mod output;
pub use output::{Output, Player};

pub const WAV: &[u8] = include_bytes!("../../../../assets/purr.wav");
pub const RATE: usize = 8000;
pub const BREATH: f64 = 3.2;

#[derive(Clone, Copy, Debug, Default)]
pub struct Sample {
    pub gain: f32,
    pub position: f64,
}

#[derive(Clone, Copy, Default)]
struct Envelope {
    start: Ms,
    from: f32,
    rise: Ms,
    level: f32,
    release: Ms,
    fade: Ms,
}

fn ease(ms: Ms, duration: Ms) -> f32 {
    let t = (ms as f32 / duration as f32).min(1.);
    0.5 - 0.5 * (std::f32::consts::PI * t).cos()
}

impl Envelope {
    fn gain(self, now: Ms) -> f32 {
        if now >= self.release + self.fade {
            0.
        } else if now >= self.release {
            self.level * ease(self.release + self.fade - now, self.fade)
        } else {
            self.from + (self.level - self.from) * ease(now.saturating_sub(self.start), self.rise)
        }
    }
}

#[derive(Default)]
pub(super) struct Purr {
    pet: Envelope,
    nap: Envelope,
}

impl Purr {
    fn gain(&self, now: Ms) -> f32 {
        self.pet.gain(now).max(self.nap.gain(now))
    }

    pub(super) fn stroke(&mut self, now: Ms) {
        if now >= self.pet.release {
            let from = self.gain(now);
            self.pet = Envelope {
                start: now + if from == 0. { 400 } else { 0 },
                from,
                rise: 800,
                level: 1.,
                release: now,
                fade: 2500,
            };
        }
        self.pet.release = now + 2000;
    }

    pub(super) fn enter(&mut self, state: State, now: Ms) {
        use State::*;
        match state {
            LieDown => {
                self.nap = Envelope {
                    start: now,
                    from: self.nap.gain(now),
                    rise: 1400,
                    level: 0.6,
                    release: now + 20_000,
                    fade: 8000,
                };
            }
            Sleep | Petted | Sit | SitFront | Loaf | Turn => {}
            _ => self.interrupt(now),
        }
    }

    pub(super) fn interrupt(&mut self, now: Ms) {
        if self.pet.release + self.pet.fade > now + 150
            || self.nap.release + self.nap.fade > now + 150
        {
            self.pet = Envelope {
                level: self.gain(now),
                release: now,
                fade: 150,
                ..Envelope::default()
            };
            self.nap = Envelope::default();
        }
    }
}

impl CatSchedule {
    pub fn purr_gain(&self) -> f32 {
        if self.paused {
            0.
        } else {
            self.purr.gain(self.now)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cat::{Ball, CatTiming, Event, IdleSample, Input, Surface};

    const INPUT: Input = Input {
        surface: Surface {
            floor: [0., 1000.],
            dock: None,
            turn_margin: 48.,
        },
        reduced: false,
        idle: Some(IdleSample {
            idle_ms: 30_000,
            stale: false,
        }),
    };

    fn sample(cat: &mut CatSchedule, now: Ms, events: &[Event]) -> f32 {
        cat.update(now, INPUT, events);
        cat.purr_gain()
    }

    #[test]
    fn strokes_and_naps_follow_the_active_clock() {
        for fps in [Some(15), Some(30), Some(60), Some(120), None] {
            let mut stroked = CatSchedule::new(1, 500., CatTiming::default());
            let mut asleep = CatSchedule::new(
                1,
                500.,
                CatTiming {
                    sit_to_loaf: [1000; 2],
                    loaf_to_lie_down: [1167; 2],
                    sleep_to_wake: [60_000; 2],
                    ..CatTiming::default()
                },
            );
            let (mut last, mut pet, mut nap) = (0, 0_f32, 0_f32);
            for i in 0.. {
                let t = match fps {
                    Some(hz) => i as u64 * 1000 / hz,
                    None => [0, 3, 47, 59][i % 4] as u64 + (i / 4) as u64 * 100,
                };
                let events: &[_] = match t {
                    0 | 3000 => &[Event::Petted],
                    1000 => &[Event::HesperNear {
                        x: 460.,
                        strokes: true,
                    }],
                    _ => &[],
                };
                let a = sample(&mut stroked, t, events);
                let b = sample(&mut asleep, t, &[]);
                let dt = (t - last) as f32;
                assert!((pet - a).abs() <= dt * 1.571 / 800. + 1e-6);
                assert!((nap - b).abs() <= dt * 0.943 / 1400. + 1e-6);
                let expected =
                    ease(t.saturating_sub(400), 800) * ease(7500_u64.saturating_sub(t), 2500);
                assert!((a - expected).abs() < 1e-6, "{t} {a}");
                let expected = 0.6
                    * ease(t.saturating_sub(4000), 1400)
                    * ease(32000_u64.saturating_sub(t), 8000);
                assert!((b - expected).abs() < 1e-6, "{t} {b}");
                (last, pet, nap) = (t, a, b);
                if t >= 33_000 {
                    break;
                }
            }
            assert_eq!(sample(&mut asleep, 34_000, &[Event::Petted]), 0.);
            assert_eq!(sample(&mut asleep, 35_200, &[]), 1.);
        }
    }

    #[test]
    fn another_stroke_reverses_a_fade_without_a_step_and_pause_freezes_it() {
        let mut cat = CatSchedule::new(1, 500., CatTiming::default());
        sample(&mut cat, 0, &[Event::Petted]);
        assert_eq!(sample(&mut cat, 3250, &[Event::Petted]), 0.5);
        assert_eq!(sample(&mut cat, 3650, &[]), 0.75);
        assert_eq!(sample(&mut cat, 3650, &[Event::Pause]), 0.);
        assert_eq!(sample(&mut cat, 60_000, &[Event::Resume]), 0.75);
        assert_eq!(sample(&mut cat, 60_400, &[]), 1.);
    }

    #[test]
    fn an_interruption_cancels_even_a_pending_stroke_and_never_restarts_the_fade() {
        for event in [
            Event::PickedUp,
            Event::Dropped { x: 500. },
            Event::PlowPassing(true),
            Event::PlowNear,
            Event::BallNear(Ball {
                id: 1,
                x: 525.,
                speed: 80.,
                radius: 8.,
                user_thrown: true,
            }),
            Event::BallContact {
                id: 1,
                speed: 300.,
                rear: true,
            },
        ] {
            for t in [100, 800, 1500] {
                let mut cat = CatSchedule::new(1, 500., CatTiming::default());
                sample(&mut cat, 0, &[Event::Petted]);
                let gain = sample(&mut cat, t, &[]);
                assert_eq!(sample(&mut cat, t, &[event]), gain);
                for ms in 1..=150 {
                    let level = sample(&mut cat, t + ms, &[]);
                    assert!(
                        (level - gain * ease(150 - ms, 150)).abs() < 1e-6,
                        "{event:?}"
                    );
                }
                assert_eq!(sample(&mut cat, t + 4000, &[]), 0.);
            }
        }
    }

    #[test]
    fn mono_pcm_has_four_breaths_and_a_quiet_seam() {
        assert_eq!(&WAV[..4], b"RIFF");
        assert_eq!(&WAV[8..24], b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        assert_eq!(&WAV[24..28], &(RATE as u32).to_le_bytes());
        assert_eq!(&WAV[32..40], b"\x02\0\x10\0data");
        let pcm = &WAV[44..];
        assert_eq!(&WAV[40..44], &(pcm.len() as u32).to_le_bytes());
        assert_eq!(pcm.len(), 8 * (BREATH * RATE as f64) as usize);
        let sample = |i| i16::from_le_bytes([pcm[i], pcm[i + 1]]);
        assert!(sample(0).abs_diff(sample(pcm.len() - 2)) < 32);
    }
}
