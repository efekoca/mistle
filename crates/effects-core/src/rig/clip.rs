//! A key changes only its named channels. The destination controls easing.

use super::{Channels, lerp};

#[derive(Clone, Copy)]
pub enum Ease {
    Linear,
    StepEnd,
    SineInOut,
    ExpoOut,
    Bezier([f32; 4]),
}

impl Ease {
    pub(crate) fn sample(self, t: f32) -> f32 {
        if t <= 0. || t >= 1. {
            return t.clamp(0., 1.);
        }
        match self {
            Self::Linear => t,
            Self::StepEnd => 0.,
            Self::SineInOut => 0.5 * (1. - (std::f32::consts::PI * t).cos()),
            Self::ExpoOut => 1. - (-10. * t).exp2(),
            Self::Bezier([x1, y1, x2, y2]) => {
                // CSS time is x, not the curve parameter.
                let b = 3. * x1;
                let c = 3. * x2 - 2. * b;
                let d = 1. - b - c;
                let mut u = t;
                for _ in 0..5 {
                    let x = u * (b + u * (c + u * d));
                    u -= (x - t) / (b + u * (2. * c + 3. * u * d));
                }
                let v = 1. - u;
                u * (3. * v * (v * y1 + u * y2) + u * u)
            }
        }
    }
}

#[derive(Clone, Copy)]
pub enum Change {
    Angle(usize, f32),
    Root(usize, f32),
    Registration(usize, f32),
    Opacity(usize, f32),
    Face(usize),
    Body(usize),
}

pub struct Key<'a> {
    pub ms: f32,
    pub ease: Ease,
    pub changes: &'a [Change],
}

#[derive(Clone, Copy)]
pub struct Local<const N: usize> {
    pub channels: Channels<N>,
    pub registration: [f32; 2],
    pub scoped_offset: (&'static [usize], [f32; 2]),
    pub opacity: [f32; N],
    pub face: usize,
    pub body: usize,
}

impl<const N: usize> Local<N> {
    pub fn overlay(&mut self, keys: &[Key<'_>], ms: f32, weight: f32) {
        let base = std::mem::replace(
            &mut self.channels,
            Channels {
                root: [0.; 2],
                angles: [0.; N],
            },
        );
        self.apply(keys, ms);
        for (angle, held) in self.channels.angles.iter_mut().zip(base.angles) {
            *angle = held + weight * *angle;
        }
        for (offset, held) in self.channels.root.iter_mut().zip(base.root) {
            *offset = held + weight * *offset;
        }
    }

    pub fn apply(&mut self, keys: &[Key<'_>], ms: f32) {
        let mut start = 0.;
        for key in keys {
            let reached = ms >= key.ms;
            if !reached
                && key
                    .changes
                    .iter()
                    .any(|c| matches!(c, Change::Body(i) if *i != self.body))
            {
                break;
            }
            let t = if reached {
                1.
            } else {
                key.ease.sample((ms - start) / (key.ms - start))
            };
            for &change in key.changes {
                let (slot, value) = match change {
                    Change::Angle(i, v) => (&mut self.channels.angles[i], v),
                    Change::Registration(i, v) => (&mut self.registration[i], v),
                    Change::Root(i, v) => (&mut self.channels.root[i], v),
                    Change::Opacity(i, v) => (&mut self.opacity[i], v),
                    Change::Face(i) => {
                        if reached {
                            self.face = i;
                        }
                        continue;
                    }
                    Change::Body(i) => {
                        if reached {
                            self.body = i;
                        }
                        continue;
                    }
                };
                *slot = if reached {
                    value
                } else {
                    lerp(*slot, value, t)
                };
            }
            if !reached {
                break;
            }
            start = key.ms;
        }
    }
}
