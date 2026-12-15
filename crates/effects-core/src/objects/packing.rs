//! Compression through each ball and at the interface between two balls.

const MAX_DENT: f64 = 0.028;
const SETTLE_RATE: f64 = 20.0; // 98% of the way to rest in 0.2 s
const SETTLED: f64 = 1e-6;

fn settle(value: &mut f64, target: f64, dt: f64, reduced: bool) {
    if reduced {
        *value = target;
    } else if dt > 0. && *value != target {
        *value += (target - *value) * -(-SETTLE_RATE * dt).exp_m1();
        if (*value - target).abs() <= SETTLED {
            *value = target;
        }
    }
}

/// The bed pressed into the ball underneath. Depth is in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Joint {
    pub depth: f64,
    crush: f64,
}

impl Joint {
    pub fn touch(radius: f64, overlap: f64, speed: f64) -> Self {
        // Dissipate the normal kinetic energy, saturating as the snow packs.
        let energy = (speed / 430.).powi(2);
        Self {
            depth: overlap.clamp(0.025 * radius, 0.33 * radius),
            crush: 0.15 * energy / (1. + energy),
        }
    }

    pub fn press(&mut self, radius: f64, above_area: f64, dt: f64, reduced: bool) {
        // A head on top adds pressure to the join below. Removing it cannot
        // undo the indentation already made there.
        let load = above_area / (radius * radius + above_area);
        let target = radius * (0.15 + 0.06 * load + self.crush);
        if target > self.depth {
            settle(&mut self.depth, target, dt, reduced);
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Packing {
    compression: f64,
    dent: f64,
}

impl Packing {
    pub(super) fn rest(radius: f64, above_area: f64) -> Self {
        let r = radius.max(1.0);
        let load = above_area.max(0.0);
        // Self-weight grows with size. One ball of equal area adds 1.25 points
        // of compression, with diminishing returns as the snow packs down.
        let compression = 0.030 + 0.020 * r / (r + 24.0) + 0.025 * load / (load + r * r);
        Self {
            compression,
            dent: 0.0,
        }
    }

    pub(super) fn impact(&mut self, speed: f64) {
        // Only a harder hit can compact the same snow further.
        let strength = ((speed.abs() - 40.0) / 600.0).clamp(0.0, 1.0);
        self.dent = self.dent.max(MAX_DENT * strength);
    }

    pub(super) fn step(
        &mut self,
        dt: f64,
        radius: f64,
        above_area: f64,
        supported: bool,
        reduced: bool,
    ) {
        let weight = if supported {
            Self::rest(radius, above_area).strain()
        } else {
            0.0
        };
        settle(&mut self.compression, weight + self.dent, dt, reduced);
    }

    pub(super) fn strain(self) -> f64 {
        self.compression
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn self_weight_and_load_are_bounded() {
        for (radius, expected) in [(8.0, 0.035), (24.0, 0.040), (60.0, 0.044_285_714_286)] {
            let area = radius * radius;
            let alone = Packing::rest(radius, 0.0).strain();
            let pair = Packing::rest(radius, area).strain();
            let pile = Packing::rest(radius, 100.0 * area).strain();
            assert!((alone - expected).abs() < 1e-12);
            assert!((pair - alone - 0.0125).abs() < 1e-12);
            assert!(pair < pile && pile < alone + 0.025);
        }
    }

    #[test]
    fn same_motion_at_15_30_and_60_hz() {
        let mut states = [Packing::default(); 3];
        for frame in 0..45 {
            for (state, hz) in states.iter_mut().zip([15, 30, 60]) {
                if frame == 0 {
                    state.impact(240.0);
                } else if frame == 18 {
                    state.impact(900.0);
                }
                for _ in 0..hz / 15 {
                    state.step(
                        1.0 / hz as f64,
                        24.0,
                        576.0,
                        !(8..18).contains(&frame),
                        false,
                    );
                }
            }
            for state in &states[1..] {
                assert!((state.strain() - states[0].strain()).abs() < 1e-12);
            }
        }
    }

    #[test]
    fn impacts_settle_quickly_without_overshoot_or_rebound() {
        for fps in [15, 30, 60] {
            for (mut state, load) in [(Packing::default(), 0.0), (Packing::rest(24.0, 0.0), 576.0)]
            {
                let start = state.strain();
                let target = Packing::rest(24.0, load).strain() + MAX_DENT;
                state.impact(2000.0);
                for frame in 1..=fps {
                    let before = state.strain();
                    state.step(1.0 / f64::from(fps), 24.0, load, true, false);
                    assert!((before..=target).contains(&state.strain()));
                    if frame == fps / 5 {
                        let progress = (state.strain() - start) / (target - start);
                        assert!((0.95..1.0).contains(&progress));
                    }
                }
                assert_eq!(state.strain(), target);
            }
        }
    }

    #[test]
    fn only_stronger_impacts_deepen_the_dent() {
        let rest = Packing::rest(24.0, 0.0);
        let mut state = rest;
        state.impact(40.0);
        assert_eq!(state, rest);
        for speed in [100.0, 250.0, 400.0, 640.0] {
            let before = state.strain();
            state.impact(speed);
            state.step(1.0, 24.0, 0.0, true, false);
            assert!(state.strain() > before);
            let settled = state;
            for hit in [speed, speed / 2.0, speed] {
                state.impact(hit);
                state.step(1.0, 24.0, 0.0, true, false);
                assert_eq!(state, settled);
            }
        }
        assert!((0.025..=0.030).contains(&(state.strain() - rest.strain())));
        let mut saturated = rest;
        saturated.impact(f64::MAX);
        saturated.step(f64::MAX, 24.0, 0.0, true, false);
        assert_eq!(saturated, state);
    }

    #[test]
    fn repeated_contacts_do_not_change_an_ongoing_compression() {
        let mut single = Packing::rest(24.0, 0.0);
        single.impact(340.0);
        let mut repeated = single;
        for dt in [0.0, 1.0 / 60.0, 1.0 / 30.0, 1.0 / 15.0, 1.0] {
            repeated.impact(340.0);
            repeated.impact(180.0);
            single.step(dt, 24.0, 0.0, true, false);
            repeated.step(dt, 24.0, 0.0, true, false);
            assert_eq!(repeated, single);
        }
    }

    #[test]
    fn unloading_releases_only_weight_and_reduced_motion_skips_the_wait() {
        let mut state = Packing::default();
        state.impact(900.0);
        let mut reduced = state;
        for (load, supported) in [(576.0, true), (0.0, true), (0.0, false), (576.0, true)] {
            let weight = if supported {
                Packing::rest(24.0, load).strain()
            } else {
                0.0
            };
            let target = weight + MAX_DENT;
            reduced.step(0.0, 24.0, load, supported, true);
            assert_eq!(reduced.strain(), target);
            let start = state.strain();
            for frame in 1..=60 {
                let before = state.strain();
                state.step(1.0 / 60.0, 24.0, load, supported, false);
                assert!((before.min(target)..=before.max(target)).contains(&state.strain()));
                if frame == 1 {
                    assert_ne!(state.strain(), start);
                    assert_ne!(state.strain(), target);
                }
            }
            assert_eq!(state, reduced);
        }
    }
}
