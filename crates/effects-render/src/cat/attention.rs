//! Pointer-driven curiosity for the 3D desktop cat.
//!
//! Uses only the screen-space pointer already sampled into `Snow::pointer` and
//! the active monotonic cat clock. When the user brings the pointer from
//! outside the head zone and holds it near the head briefly during a settled
//! 3D `Sit/Hold` or `Loaf/Hold`, emits a single normalized screen-space signal
//! (`-1..=1`, with `0.0` over the face) and disarms until the pointer leaves
//! past the rearm margin and returns after the active-time cooldown.

use crate::gather::on_screen;

/// Horizontal half-extent of the curiosity zone around the real head center (pt).
pub(super) const TARGET_X: f64 = 78.0;
/// Vertical half-extent of the curiosity zone around the real head center (pt).
pub(super) const TARGET_Y: f64 = 36.0;
/// Horizontal half-extent over the face that maps to screen signal `0.0` (slow blink).
pub(super) const CENTER_X: f64 = 16.0;
/// Minimum visible glance magnitude on either side of the center band.
pub(super) const MIN_GLANCE: f32 = 0.65;
/// Extra margin beyond the target zone required to rearm after a trigger or disarm (pt).
pub(super) const EXIT_MARGIN: f64 = 10.0;
/// Dwell duration near the head required to emit a one-shot curiosity signal (ms).
pub(super) const DWELL_MS: u64 = 430;
/// Maximum pointer drift radius tolerated as resting hand jitter during dwell (pt).
pub(super) const JITTER_RADIUS: f64 = 6.0;
/// Minimum pointer travel from outside into the dwell point to prove mouse-driven entry (pt).
pub(super) const MIN_ENTRY_TRAVEL: f64 = 8.0;
/// Minimum active-clock spacing between curiosity triggers (ms).
pub(super) const COOLDOWN_MS: u64 = 4_000;
/// Resting radius and settle window used to re-anchor a stationary outside pointer.
const OUTSIDE_SETTLE_RADIUS: f64 = 2.0;
const OUTSIDE_SETTLE_MS: u64 = 250;

#[derive(Clone, Copy, Debug)]
pub(super) struct Sample {
    pub now_ms: u64,
    pub screen: [f64; 2],
    pub pointer: Option<[f64; 2]>,
    pub head: Option<[f64; 2]>,
    /// How much of the head's height is the snow under her. It is read only once the pointer is
    /// near, so it can jump without a movement of hers.
    pub lift: f64,
    pub waiting_first_frame: bool,
    pub pointer_visible: bool,
    pub eligible: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    /// Before the first eligible 3D head observation on a newly created resident.
    Fresh,
    /// Disarmed until the pointer exits past `EXIT_MARGIN` (or leaves the screen).
    NeedExit,
    /// Pointer is outside the target zone and armed for a deliberate entry.
    Outside {
        rest: [f64; 2],
        far: [f64; 2],
        still_anchor: [f64; 2],
        still_since_ms: u64,
    },
    /// Pointer entered the target zone from outside and is holding near `anchor`.
    Dwell {
        anchor: [f64; 2],
        since_ms: u64,
        origin: [f64; 2],
        far: [f64; 2],
        /// Where the head was without the snow under her.
        pose: [f64; 2],
    },
}

pub(super) struct Attention {
    phase: Phase,
    last_pointer: Option<[f64; 2]>,
    last_lift: f64,
    cooldown_until: Option<u64>,
}

impl Default for Attention {
    fn default() -> Self {
        Self {
            phase: Phase::Fresh,
            last_pointer: None,
            last_lift: 0.0,
            cooldown_until: None,
        }
    }
}

fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// Whether the pointer is over what can become the target once the snow under her is read, which
/// lifts her head by at most `lift`.
pub(super) fn may_reach(p: [f64; 2], head: [f64; 2], lift: f64) -> bool {
    (p[0] - head[0]).abs() <= TARGET_X
        && (head[1] - lift - TARGET_Y..=head[1] + TARGET_Y).contains(&p[1])
}

pub(super) fn in_target(p: [f64; 2], head: [f64; 2], screen: [f64; 2]) -> bool {
    on_screen(p, screen) && (p[0] - head[0]).abs() <= TARGET_X && (p[1] - head[1]).abs() <= TARGET_Y
}

fn outside_rearm(p: [f64; 2], head: [f64; 2], screen: [f64; 2]) -> bool {
    !on_screen(p, screen)
        || (p[0] - head[0]).abs() > TARGET_X + EXIT_MARGIN
        || (p[1] - head[1]).abs() > TARGET_Y + EXIT_MARGIN
}

/// Maps horizontal offset from the real head center (`px - hx`) to a normalized
/// screen-space curiosity signal (`0.0` over the face, `+0.65..=1.0` right,
/// `-1.0..=-0.65` left).
pub(super) fn screen_signal(dx: f64) -> f32 {
    let abs = dx.abs();
    if abs <= CENTER_X {
        return 0.0;
    }
    let t = ((abs - CENTER_X) / (TARGET_X - CENTER_X)).clamp(0.0, 1.0);
    let magnitude = f64::from(MIN_GLANCE) + (1.0 - f64::from(MIN_GLANCE)) * t;
    (dx.signum() * magnitude) as f32
}

impl Attention {
    /// Cancels any active dwell and disarms stationary pointers on resume while
    /// keeping the active-clock cooldown intact.
    pub(super) fn freeze(&mut self) {
        self.phase = Phase::NeedExit;
        self.last_pointer = None;
    }

    pub(super) fn step(&mut self, s: Sample) -> Option<f32> {
        let prev = self.last_pointer;
        let pointer = s.pointer.filter(|[x, y]| x.is_finite() && y.is_finite());
        self.last_pointer = pointer;

        if s.waiting_first_frame && self.phase == Phase::Fresh {
            return None;
        }
        let Some(head) = s.head.filter(|_| s.eligible) else {
            self.phase = Phase::NeedExit;
            return None;
        };
        let Some(p) = pointer else {
            if self.phase != Phase::Fresh {
                self.phase = Phase::NeedExit;
            }
            return None;
        };

        let lifted = |lift: f64| [head[0], head[1] + s.lift - lift];
        let pose = lifted(0.0);
        let before = lifted(std::mem::replace(&mut self.last_lift, s.lift));
        let inside = in_target(p, head, s.screen);
        let far_out = outside_rearm(p, head, s.screen);
        let enter_outside = |at: [f64; 2]| Phase::Outside {
            rest: at,
            far: at,
            still_anchor: at,
            still_since_ms: s.now_ms,
        };

        match self.phase {
            Phase::Fresh => {
                if !inside {
                    self.phase = enter_outside(p);
                } else if s.pointer_visible
                    && let Some(prev_p) = prev.filter(|&q| !in_target(q, head, s.screen))
                {
                    self.phase = Phase::Dwell {
                        anchor: p,
                        since_ms: s.now_ms,
                        origin: prev_p,
                        far: prev_p,
                        pose,
                    };
                } else {
                    self.phase = Phase::NeedExit;
                }
                None
            }
            Phase::NeedExit => {
                if far_out {
                    self.phase = enter_outside(p);
                }
                None
            }
            Phase::Outside {
                mut rest,
                mut far,
                mut still_anchor,
                mut still_since_ms,
            } => {
                if !inside {
                    if dist(p, still_anchor) <= OUTSIDE_SETTLE_RADIUS {
                        if s.now_ms.saturating_sub(still_since_ms) >= OUTSIDE_SETTLE_MS {
                            rest = p;
                            far = p;
                        }
                    } else {
                        still_anchor = p;
                        still_since_ms = s.now_ms;
                        if dist(p, rest) > dist(far, rest) {
                            far = p;
                        }
                    }
                    self.phase = Phase::Outside {
                        rest,
                        far,
                        still_anchor,
                        still_since_ms,
                    };
                } else if s.pointer_visible && prev.is_some_and(|q| !in_target(q, before, s.screen))
                {
                    self.phase = Phase::Dwell {
                        anchor: p,
                        since_ms: s.now_ms,
                        origin: rest,
                        far,
                        pose,
                    };
                } else {
                    self.phase = Phase::NeedExit;
                }
                None
            }
            Phase::Dwell {
                mut anchor,
                mut since_ms,
                origin,
                far,
                pose: posed,
            } => {
                if !inside {
                    self.phase = enter_outside(p);
                    return None;
                }
                if !s.pointer_visible || dist(pose, posed) > JITTER_RADIUS {
                    self.phase = Phase::NeedExit;
                    return None;
                }
                if dist(p, anchor) > JITTER_RADIUS {
                    anchor = p;
                    since_ms = s.now_ms;
                    self.phase = Phase::Dwell {
                        anchor,
                        since_ms,
                        origin,
                        far,
                        pose: posed,
                    };
                    return None;
                }
                if s.now_ms.saturating_sub(since_ms) < DWELL_MS {
                    return None;
                }
                self.phase = Phase::NeedExit;
                if dist(p, origin) < MIN_ENTRY_TRAVEL && dist(p, far) < MIN_ENTRY_TRAVEL {
                    return None;
                }
                if self.cooldown_until.is_some_and(|until| s.now_ms < until) {
                    return None;
                }
                self.cooldown_until = Some(s.now_ms.saturating_add(COOLDOWN_MS));
                Some(screen_signal(p[0] - head[0]))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        COLS, Snow,
        cat::{Cat, FrameSet, Play, testing},
    };
    use effects_core::{
        CatCoat, DENSITIES, ObjectLayer, Rect, Window,
        cat::{Beat, CatTiming, Facing, IdleSample, Stage, State},
        objects::Desk,
        plow::Plow,
        visit::Visit,
    };

    const SCREEN: [f64; 2] = [576.0, 324.0];
    const HEAD: [f64; 2] = [200.0, 297.0];
    const OUTSIDE: [f64; 2] = [360.0, 297.0];
    const WORK: Option<IdleSample> = Some(IdleSample {
        idle_ms: 0,
        stale: false,
    });
    const IDLE: Option<IdleSample> = Some(IdleSample {
        idle_ms: 30_000,
        stale: false,
    });

    fn sample(now_ms: u64, pointer: Option<[f64; 2]>) -> Sample {
        Sample {
            now_ms,
            screen: SCREEN,
            pointer,
            head: Some(HEAD),
            lift: 0.0,
            waiting_first_frame: false,
            pointer_visible: pointer.is_some(),
            eligible: true,
        }
    }

    fn quiet_timing() -> CatTiming {
        let mut timing = CatTiming {
            sit_to_loaf: [120_000; 2],
            loaf_to_lie_down: [120_000; 2],
            ..CatTiming::desktop()
        };
        for b in &mut timing.beats {
            b.states = &[];
            b.working_states = &[];
        }
        timing
    }

    fn step_attention_at_fps(fps: u64, target: [f64; 2]) -> (Option<u64>, Option<f32>) {
        let mut att = Attention::default();
        let step_ms = |i: u64| (i as f64 * 1000.0 / fps as f64).round() as u64;
        assert_eq!(att.step(sample(0, Some(OUTSIDE))), None);
        let entry_ms = step_ms(1);
        let mut fired_at = None;
        let mut fired_signal = None;
        for i in 1..=(fps * 2) {
            let now = step_ms(i);
            if let Some(sig) = att.step(sample(now, Some(target))) {
                assert!(fired_at.is_none(), "must trigger at most once");
                fired_at = Some(now - entry_ms);
                fired_signal = Some(sig);
            }
        }
        (fired_at, fired_signal)
    }

    #[test]
    fn screen_signal_maps_center_to_zero_and_sides_to_visible_range() {
        assert_eq!(screen_signal(0.0), 0.0);
        assert_eq!(screen_signal(-0.0).to_bits(), 0.0_f32.to_bits());
        assert_eq!(screen_signal(CENTER_X), 0.0);
        assert_eq!(screen_signal(-CENTER_X), 0.0);

        let right_inner = screen_signal(CENTER_X + 0.1);
        let left_inner = screen_signal(-(CENTER_X + 0.1));
        assert!((MIN_GLANCE..=1.0).contains(&right_inner), "{right_inner}");
        assert!((-1.0..=-MIN_GLANCE).contains(&left_inner), "{left_inner}");

        let right_mid = screen_signal(47.0);
        let left_mid = screen_signal(-47.0);
        assert!((right_mid - 0.825).abs() < 1e-4, "{right_mid}");
        assert!((left_mid + 0.825).abs() < 1e-4, "{left_mid}");

        assert!((screen_signal(TARGET_X) - 1.0).abs() < 1e-6);
        assert!((screen_signal(-TARGET_X) + 1.0).abs() < 1e-6);
    }

    #[test]
    fn triggers_once_around_430ms_across_15_30_60_hz() {
        for fps in [15, 30, 60] {
            let dt = (1000.0 / fps as f64).ceil() as u64;
            let (elapsed, sig) = step_attention_at_fps(fps, [HEAD[0] + 48.0, HEAD[1] - 10.0]);
            let elapsed = elapsed.expect("should trigger");
            assert!(
                (DWELL_MS..=DWELL_MS + dt).contains(&elapsed),
                "{fps} Hz triggered at {elapsed} ms"
            );
            let sig = sig.unwrap();
            assert!((MIN_GLANCE..=1.0).contains(&sig), "{fps} Hz sig={sig}");

            let (_, left_sig) = step_attention_at_fps(fps, [HEAD[0] - 48.0, HEAD[1] + 10.0]);
            assert!((-1.0..=-MIN_GLANCE).contains(&left_sig.unwrap()));

            let (_, center_sig) = step_attention_at_fps(fps, [HEAD[0] + 8.0, HEAD[1]]);
            assert_eq!(center_sig, Some(0.0));
        }
    }

    #[test]
    fn jitter_within_radius_triggers_while_larger_drift_resets_dwell() {
        // Resting hand jitter inside JITTER_RADIUS still triggers at ~430 ms,
        // including opposite-side wobble up to 6 pt peak-to-peak.
        let mut att = Attention::default();
        assert_eq!(att.step(sample(0, Some(OUTSIDE))), None);
        let base = [HEAD[0] + 40.0, HEAD[1]];
        let offsets = [
            [0.0, 0.0],
            [3.0, -2.5],
            [-3.5, 2.0],
            [2.0, 3.0],
            [-2.5, -2.0],
        ];
        let mut fired = None;
        for i in 1..=20u64 {
            let t = i * 33;
            let [jx, jy] = offsets[((i - 1) as usize) % offsets.len()];
            if let Some(sig) = att.step(sample(t, Some([base[0] + jx, base[1] + jy]))) {
                assert!(fired.is_none());
                fired = Some((t, sig));
            }
        }
        let (t, sig) = fired.expect("jittered dwell should trigger");
        assert!((460..=500).contains(&t), "t={t}");
        assert!(sig >= MIN_GLANCE);

        // Moving back and forth past JITTER_RADIUS resets dwell and never triggers.
        let mut att = Attention::default();
        assert_eq!(att.step(sample(0, Some(OUTSIDE))), None);
        for i in 1..=30u64 {
            let shift = if i % 2 == 0 { 4.0 } else { -4.0 };
            assert_eq!(
                att.step(sample(i * 33, Some([base[0] + shift, base[1]]))),
                None
            );
        }

        // Moving smoothly across the zone (fast or slow glide) exceeds JITTER_RADIUS and never fires.
        for speed_pt_per_sec in [25.0_f64, 150.0, 800.0] {
            let mut att = Attention::default();
            let mut x = HEAD[0] - 120.0;
            let mut t = 0u64;
            while x <= HEAD[0] + 120.0 {
                assert_eq!(
                    att.step(sample(t, Some([x, HEAD[1]]))),
                    None,
                    "glide at {speed_pt_per_sec} pt/s should not trigger"
                );
                t += 33;
                x += speed_pt_per_sec * 0.033;
            }
        }
    }

    #[test]
    fn no_repeat_without_exit_and_rearm_honors_4s_cooldown_without_queuing() {
        let mut att = Attention::default();
        assert_eq!(att.step(sample(0, Some(OUTSIDE))), None);
        let right = [HEAD[0] + 45.0, HEAD[1]];
        let left = [HEAD[0] - 45.0, HEAD[1]];

        // First trigger at t = 463 (entry at t = 33).
        let mut first_t = None;
        for i in 1..=20u64 {
            let t = i * 33;
            if att.step(sample(t, Some(right))).is_some() {
                first_t = Some(t);
            }
        }
        let t1 = first_t.expect("first trigger");

        // Staying inside or moving across the face without exiting never triggers again.
        for i in 1..=300u64 {
            let t = t1 + i * 33;
            let p = if i < 150 { right } else { left };
            assert_eq!(att.step(sample(t, Some(p))), None);
        }

        // Jittering just past TARGET_X (inside EXIT_MARGIN) does not rearm.
        let mut t = t1 + 10_000;
        let edge_jitter = [HEAD[0] + TARGET_X + 5.0, HEAD[1]];
        assert_eq!(att.step(sample(t, Some(edge_jitter))), None);
        for _ in 0..25 {
            t += 33;
            assert_eq!(att.step(sample(t, Some(right))), None);
        }

        // Exiting past EXIT_MARGIN rearms, and returning after cooldown triggers once.
        t += 33;
        assert_eq!(att.step(sample(t, Some(OUTSIDE))), None);
        let mut t2 = None;
        for _ in 0..20 {
            t += 33;
            if let Some(sig) = att.step(sample(t, Some(left))) {
                assert!(t2.is_none());
                assert!(sig <= -MIN_GLANCE);
                t2 = Some(t);
            }
        }
        let t2 = t2.expect("second trigger after exit and cooldown");

        // Exit immediately, return inside during the 4s cooldown, and park past cooldown expiry:
        // must NOT trigger during cooldown and must NOT queue to fire when cooldown ends.
        t = t2 + 100;
        assert_eq!(att.step(sample(t, Some(OUTSIDE))), None);
        t += 100;
        assert_eq!(att.step(sample(t, Some(right))), None);
        for _ in 0..200 {
            t += 33;
            assert_eq!(
                att.step(sample(t, Some(right))),
                None,
                "no queuing at t={t}"
            );
        }

        // Exit again after cooldown has passed and return: now triggers cleanly.
        t += 33;
        assert_eq!(att.step(sample(t, Some(OUTSIDE))), None);
        let mut t3 = None;
        for _ in 0..20 {
            t += 33;
            if att.step(sample(t, Some(right))).is_some() {
                t3 = Some(t);
            }
        }
        assert!(t3.is_some());
    }

    #[test]
    fn stationary_startup_border_jitter_and_head_movement_never_trigger() {
        // Already inside at startup.
        let mut att = Attention::default();
        for i in 0..40u64 {
            assert_eq!(
                att.step(sample(i * 33, Some([HEAD[0] + 30.0, HEAD[1]]))),
                None
            );
        }

        // First pointer appears inside after None frames.
        let mut att = Attention::default();
        assert_eq!(att.step(sample(0, None)), None);
        for i in 1..40u64 {
            assert_eq!(
                att.step(sample(i * 33, Some([HEAD[0] + 30.0, HEAD[1]]))),
                None
            );
        }

        // Border micro-jitter crossing TARGET_X by 2 pt (< MIN_ENTRY_TRAVEL) never triggers.
        let mut att = Attention::default();
        assert_eq!(
            att.step(sample(0, Some([HEAD[0] + TARGET_X + 1.0, HEAD[1]]))),
            None
        );
        for i in 1..30u64 {
            assert_eq!(
                att.step(sample(i * 33, Some([HEAD[0] + TARGET_X - 1.0, HEAD[1]]))),
                None
            );
        }

        // Head moves onto a motionless pointer (e.g. cat walked or snow lifted): never triggers.
        let mut att = Attention::default();
        let parked = [HEAD[0] + 100.0, HEAD[1]];
        assert_eq!(att.step(sample(0, Some(parked))), None);
        for i in 1..30u64 {
            let mut s = sample(i * 33, Some(parked));
            s.head = Some([HEAD[0] + 60.0, HEAD[1]]);
            assert_eq!(att.step(s), None);
        }

        // Head jumping abruptly mid-dwell cancels and disarms.
        let mut att = Attention::default();
        assert_eq!(att.step(sample(0, Some(OUTSIDE))), None);
        let target = [HEAD[0] + 40.0, HEAD[1]];
        for i in 1..=8u64 {
            assert_eq!(att.step(sample(i * 33, Some(target))), None);
        }
        let mut jumped = sample(9 * 33, Some(target));
        jumped.head = Some([HEAD[0], HEAD[1] - 10.0]);
        assert_eq!(att.step(jumped), None);
        for i in 10..=30u64 {
            let mut s = sample(i * 33, Some(target));
            s.head = Some([HEAD[0], HEAD[1] - 10.0]);
            assert_eq!(att.step(s), None);
        }

        // Off-screen pointer on an adjacent monitor near a screen-edge cat never triggers
        // (left, right, top, or bottom of this screen).
        for (edge_head, other_monitor) in [
            ([38.0, 297.0], [-12.0, 297.0]),
            ([SCREEN[0] - 38.0, 297.0], [SCREEN[0] + 12.0, 297.0]),
            ([200.0, 20.0], [200.0, -8.0]),
            ([200.0, SCREEN[1] - 18.0], [200.0, SCREEN[1] + 8.0]),
        ] {
            let mut att = Attention::default();
            let mut s0 = sample(0, Some([SCREEN[0] * 0.5, SCREEN[1] * 0.5]));
            s0.head = Some(edge_head);
            assert_eq!(att.step(s0), None);
            for i in 1..30u64 {
                let mut s = sample(i * 33, Some(other_monitor));
                s.head = Some(edge_head);
                assert_eq!(att.step(s), None);
            }
        }
    }

    #[test]
    fn disabled_occluded_and_freeze_cancel_and_preserve_active_cooldown() {
        // Occluded pointer (window covering target) never triggers and does not fire when uncovered.
        let mut att = Attention::default();
        assert_eq!(att.step(sample(0, Some(OUTSIDE))), None);
        let target = [HEAD[0] + 40.0, HEAD[1]];
        for i in 1..=10u64 {
            let mut s = sample(i * 33, Some(target));
            s.pointer_visible = false;
            assert_eq!(att.step(s), None);
        }
        for i in 11..=35u64 {
            assert_eq!(att.step(sample(i * 33, Some(target))), None);
        }

        // Mid-dwell freeze cancels dwell and disarms stationary pointer on resume.
        let mut att = Attention::default();
        assert_eq!(att.step(sample(0, Some(OUTSIDE))), None);
        for i in 1..=8u64 {
            assert_eq!(att.step(sample(i * 33, Some(target))), None);
        }
        att.freeze();
        for i in 9..=30u64 {
            assert_eq!(att.step(sample(i * 33, Some(target))), None);
        }

        // Active-time cooldown survives freeze().
        let mut att = Attention::default();
        assert_eq!(att.step(sample(0, Some(OUTSIDE))), None);
        let mut fired_at = None;
        for i in 1..=20u64 {
            if att.step(sample(i * 33, Some(target))).is_some() {
                fired_at = Some(i * 33);
            }
        }
        let t1 = fired_at.unwrap();
        att.freeze();
        // Resume at t1 + 1000 (still 3000 ms of active cooldown left), exit and re-enter: suppressed.
        assert_eq!(att.step(sample(t1 + 1000, Some(OUTSIDE))), None);
        for i in 1..=20u64 {
            assert_eq!(att.step(sample(t1 + 1000 + i * 33, Some(target))), None);
        }
        // After t1 + COOLDOWN_MS, exiting and returning triggers again.
        assert_eq!(att.step(sample(t1 + COOLDOWN_MS, Some(OUTSIDE))), None);
        let mut second = None;
        for i in 1..=20u64 {
            if let Some(sig) = att.step(sample(t1 + COOLDOWN_MS + i * 33, Some(target))) {
                second = Some(sig);
            }
        }
        assert!(second.is_some());

        // Ineligible mid-dwell (e.g. Reduce Motion / Hesper / Plow) cancels and disarms.
        let mut att = Attention::default();
        assert_eq!(att.step(sample(0, Some(OUTSIDE))), None);
        for i in 1..=8u64 {
            assert_eq!(att.step(sample(i * 33, Some(target))), None);
        }
        let mut blocked = sample(9 * 33, Some(target));
        blocked.eligible = false;
        assert_eq!(att.step(blocked), None);
        for i in 10..=30u64 {
            assert_eq!(att.step(sample(i * 33, Some(target))), None);
        }
    }

    #[test]
    fn cat_step_3d_triggers_glance_and_slow_blink_in_sit_and_loaf_even_while_working() {
        testing::require_cat_frames!();
        let bytes = testing::captured();
        let visit = Visit::default();
        let plow = Plow::default();

        for fps in [15.0_f32, 30.0, 60.0] {
            for ([dx, dy], expected_beat, expected_sign) in [
                ([0.0_f64, -22.0], Beat::SlowBlink, 0.0_f32),
                ([55.0, -3.0], Beat::HeadGlance, 1.0),
                ([-53.0, -3.0], Beat::HeadGlance, -1.0),
            ] {
                let mut snow = Snow::new(576., 324., DENSITIES[0].1, fps);
                let mut cat = Cat::new(17, &snow, quiet_timing());
                cat.set_frames(Some(
                    FrameSet::parse(bytes.clone(), CatCoat::Ginger).unwrap(),
                ));
                cat.step(&snow, WORK, &visit, &plow);
                let head = cat
                    .drawing
                    .head_center(&cat.bed, &snow)
                    .expect("3D head center");
                let anchor = cat.drawing.uniforms.anchor.map(f64::from);
                assert!((head[0] - (anchor[0] + 9.12)).abs() < 0.05, "{head:?}");
                assert!((head[1] - (anchor[1] - 26.57)).abs() < 0.05, "{head:?}");
                snow.set_pointer(0.0, [head[0] + 140.0, head[1]]);
                cat.step(&snow, WORK, &visit, &plow);

                let target = [head[0] + dx, head[1] + dy];
                let mut triggered = 0usize;
                for i in 1..=(fps as usize * 2) {
                    snow.set_pointer(i as f64 / f64::from(fps), target);
                    let f = cat.step(&snow, WORK, &visit, &plow);
                    if let Some((beat, ms)) = f.beat
                        && ms == 0.0
                    {
                        assert_eq!(beat, expected_beat, "{fps} Hz dx={dx} dy={dy}");
                        if expected_beat == Beat::HeadGlance {
                            assert!(
                                f.glance * expected_sign >= MIN_GLANCE,
                                "{fps} Hz dx={dx} glance={}",
                                f.glance
                            );
                        }
                        triggered += 1;
                    }
                }
                assert_eq!(triggered, 1, "{fps} Hz dx={dx} dy={dy}");
            }
        }

        // Loaf/Hold triggers SlowBlink using Loaf's lowered real head center.
        let mut snow = Snow::new(576., 324., DENSITIES[0].1, 30.);
        let mut timing = quiet_timing();
        timing.sit_to_loaf = [200; 2];
        let mut cat = Cat::new(17, &snow, timing);
        cat.set_frames(Some(
            FrameSet::parse(bytes.clone(), CatCoat::Ginger).unwrap(),
        ));
        for _ in 0..90 {
            let f = cat.step(&snow, IDLE, &visit, &plow);
            if f.state == State::Loaf && f.stage == Stage::Hold {
                break;
            }
        }
        assert_eq!((cat.state, cat.stage), (State::Loaf, Stage::Hold));
        let head = cat.drawing.head_center(&cat.bed, &snow).unwrap();
        assert!(
            head[1] > 324.0 - 22.0,
            "loaf head should sit lower: {head:?}"
        );
        snow.set_pointer(0.0, [head[0] + 150.0, head[1]]);
        cat.step(&snow, WORK, &visit, &plow);
        let mut loaf_blinks = 0usize;
        for i in 1..=30 {
            snow.set_pointer(i as f64 / 30.0, [head[0] + 45.0, head[1]]);
            let f = cat.step(&snow, WORK, &visit, &plow);
            if matches!(f.beat, Some((Beat::SlowBlink, ms)) if ms == 0.0) {
                loaf_blinks += 1;
            }
        }
        assert_eq!(loaf_blinks, 1);
    }

    #[test]
    fn the_first_reading_of_the_snow_under_her_does_not_undo_an_approach() {
        // Over the lifted head, and above it, where only the snow brings her within reach. The
        // last one is beside all of her too.
        for (deep, up, across) in [(10u32, 7.0, 0.0), (22, 42.0, 0.0), (22, 42.0, 70.0)] {
            let mut snow = Snow::new(576., 324., DENSITIES[0].1, 30.);
            let mut cat = Cat::new(17, &snow, quiet_timing());
            cat.set_frames(Some(testing::ginger_or_fixture()));
            let (visit, plow) = (Visit::default(), Plow::default());
            cat.step(&snow, WORK, &visit, &plow);
            let bare = cat.drawing.head_center(&cat.bed, &snow).unwrap();
            let away = (bare[0] - f64::from(cat.drawing.uniforms.anchor[0])).signum();
            snow.set_pointer(0.0, [bare[0] + 150.0, bare[1]]);
            cat.step(&snow, WORK, &visit, &plow);
            let rows = [[deep * crate::FIXED as u32; COLS], [0; COLS]];
            for i in 1..=25 {
                let at = [bare[0] + away * across, bare[1] - up];
                snow.set_pointer(f64::from(i) / 30.0, at);
                if i > 2 && cat.wants_bed() {
                    cat.set_bed(&rows, (&snow).into());
                }
                cat.step(&snow, WORK, &visit, &plow);
                cat.finish_frame(&snow, false);
            }
            let shown = cat.drawing.head_center(&cat.bed, &snow).unwrap();
            assert!(bare[1] - shown[1] > JITTER_RADIUS, "{bare:?} {shown:?}");
            assert!(cat.attention.cooldown_until.is_some(), "{deep} pt of snow");
        }
    }

    #[test]
    fn a_dock_that_has_sunk_a_little_does_not_keep_her_from_looking() {
        let mut snow = Snow::new(576., 324., DENSITIES[0].1, 30.);
        snow.set_dock(Some(Rect::new(60., 264., 456., 60.)));
        let mut cat = Cat::new(17, &snow, quiet_timing());
        cat.set_frames(Some(testing::ginger_or_fixture()));
        let (visit, plow) = (Visit::default(), Plow::default());
        cat.step(&snow, WORK, &visit, &plow);
        snow.set_dock(Some(Rect::new(60., 267.5, 456., 56.5)));
        cat.step(&snow, WORK, &visit, &plow);
        let head = cat.drawing.head_center(&cat.bed, &snow).unwrap();
        snow.set_pointer(0., [head[0] + 150., head[1]]);
        cat.step(&snow, WORK, &visit, &plow);
        let looks = (1..=30).filter(|&i| {
            snow.set_pointer(f64::from(i) / 30., head);
            matches!(cat.step(&snow, WORK, &visit, &plow).beat, Some((_, 0.)))
        });
        assert_eq!(looks.count(), 1);
    }

    #[test]
    fn a_pointer_on_the_display_below_is_out_of_her_reach() {
        for (y, greets) in [(323.0, true), (324.0, false)] {
            let mut snow = Snow::new(576., 324., DENSITIES[0].1, 30.);
            let mut cat = Cat::new(17, &snow, quiet_timing());
            cat.set_frames(Some(testing::ginger_or_fixture()));
            let (visit, plow) = (Visit::default(), Plow::default());
            cat.step(&snow, WORK, &visit, &plow);
            let head = cat.drawing.head_center(&cat.bed, &snow).unwrap();
            for i in 0..=25 {
                let across = if i == 0 { 150.0 } else { 48.0 };
                snow.set_pointer(f64::from(i) / 30.0, [head[0] + across, y]);
                cat.step(&snow, WORK, &visit, &plow);
            }
            assert_eq!(cat.attention.cooldown_until.is_some(), greets, "{y}");
        }
    }

    #[test]
    fn a_window_behind_the_front_cat_does_not_hide_the_pointer_from_her() {
        for (layer, notices) in [(ObjectLayer::Front, true), (ObjectLayer::Moving, false)] {
            let mut snow = Snow::new(576., 324., DENSITIES[0].1, 30.);
            let mut desk = Desk::new(576., 324., &[]);
            let mut cat = Cat::new(17, &snow, quiet_timing());
            cat.set_frames(Some(testing::ginger_or_fixture()));
            let mut step = |cat: &mut Cat, pointer: Option<(f64, [f64; 2])>, windows: &[Window]| {
                if let Some((at, p)) = pointer {
                    snow.set_pointer(at, p);
                }
                let now = cat.elapsed_ms / 1000.;
                let play = Play {
                    cat: &mut *cat,
                    idle: WORK,
                    visit: &Visit::default(),
                    plow: &Plow::default(),
                };
                snow.step_objects_with_cat(&mut desk, layer, windows, now, Some(0), Some(play));
                cat.drawing.head_center(&cat.bed, &snow).unwrap()
            };
            let head = step(&mut cat, None, &[]);
            let window = Window {
                id: 2,
                frame: Rect::new(head[0] - 20., head[1] - 20., 40., 40.),
                seen: 0.,
            };
            step(&mut cat, Some((0., [head[0] + 150., head[1]])), &[window]);
            for i in 1..=25 {
                let near = [head[0] + 48., head[1]];
                step(&mut cat, Some((f64::from(i) / 30., near)), &[window]);
            }
            assert_eq!(cat.attention.cooldown_until.is_some(), notices, "{layer:?}");
        }
    }

    #[test]
    fn cat_step_respects_snow_bed_lift_loading_reduce_motion_hesper_and_plow() {
        // Fresh snow bed lifts head center upward; hovering at the lifted y triggers, while
        // bare-floor-only y beyond lifted TARGET_Y stays outside.
        let mut snow = Snow::new(576., 324., DENSITIES[0].1, 30.);
        let mut cat = Cat::new(17, &snow, quiet_timing());
        cat.set_frames(Some(testing::ginger_or_fixture()));
        cat.step(&snow, WORK, &Visit::default(), &Plow::default());
        let bare = cat.drawing.head_center(&cat.bed, &snow).unwrap();
        let rows = [[20 * crate::FIXED as u32; COLS], [0; COLS]];
        cat.set_bed(&rows, (&snow).into());
        let lifted = cat.drawing.head_center(&cat.bed, &snow).unwrap();
        assert!(
            lifted[1] < bare[1] - 10.0,
            "bare={bare:?} lifted={lifted:?}"
        );
        snow.set_pointer(0.0, [lifted[0] + 140.0, lifted[1] - 32.0]);
        cat.step(&snow, WORK, &Visit::default(), &Plow::default());
        let mut triggered = false;
        for i in 1..=25 {
            snow.set_pointer(i as f64 / 30.0, [lifted[0] + 45.0, lifted[1] - 32.0]);
            let f = cat.step(&snow, WORK, &Visit::default(), &Plow::default());
            triggered |= matches!(f.beat, Some((Beat::HeadGlance, _)));
        }
        assert!(
            triggered,
            "hover relative to snow-lifted head should trigger"
        );

        // Missing frames, Reduce Motion, Hesper, and Plow all suppress attention.
        for case in 0..4 {
            let mut snow = Snow::new(576., 324., DENSITIES[0].1, 30.);
            let mut cat = Cat::new(17, &snow, quiet_timing());
            if case != 0 {
                cat.set_frames(Some(testing::ginger_or_fixture()));
            }
            if case == 1 {
                snow.set_reduce_motion(true);
            }
            let mut visit = Visit::default();
            let mut plow = Plow::default();
            cat.step(&snow, WORK, &visit, &plow);
            let head = cat
                .drawing
                .head_center(&cat.bed, &snow)
                .unwrap_or([f64::from(cat.drawing.uniforms.anchor[0]) + 9.0, 297.0]);
            if case == 2 {
                visit.start([576., 324.], None, &[]);
            } else if case == 3 {
                plow.start([576., 324.], None);
            }
            snow.set_pointer(0.0, [head[0] + 140.0, head[1]]);
            cat.step(&snow, WORK, &visit, &plow);
            for i in 1..=30 {
                snow.set_pointer(i as f64 / 30.0, [head[0] + 45.0, head[1]]);
                let f = cat.step(&snow, WORK, &visit, &plow);
                assert!(
                    f.beat.is_none(),
                    "case {case} must not trigger attention: {:?}",
                    f.beat
                );
            }
        }
    }

    #[test]
    fn play_path_supports_curiosity_and_blocks_window_drag_click_pet_and_freeze() {
        let mut snow = Snow::new(576., 324., DENSITIES[0].1, 30.);
        let mut desk = Desk::new(576., 324., &[]);
        let mut cat = Cat::new(17, &snow, quiet_timing());
        cat.set_frames(Some(testing::ginger_or_fixture()));
        let visit = Visit::default();
        let plow = Plow::default();

        let step_play = |snow: &mut Snow, desk: &mut Desk, cat: &mut Cat, windows: &[Window]| {
            let now = cat.elapsed_ms / 1000.0;
            snow.step_objects_with_cat(
                desk,
                ObjectLayer::Moving,
                windows,
                now,
                Some(0),
                Some(Play {
                    cat,
                    idle: WORK,
                    visit: &visit,
                    plow: &plow,
                }),
            );
        };

        step_play(&mut snow, &mut desk, &mut cat, &[]);
        let head = cat.drawing.head_center(&cat.bed, &snow).unwrap();
        let target = [head[0] + 48.0, head[1]];

        // Window over pointer blocks curiosity in Play.
        let cover_pointer = [Window {
            id: 1,
            frame: Rect::new(head[0] + 20.0, head[1] - 40.0, 100.0, 80.0),
            seen: 0.0,
        }];
        snow.set_pointer(0.0, [head[0] + 150.0, head[1]]);
        step_play(&mut snow, &mut desk, &mut cat, &cover_pointer);
        for i in 1..=25 {
            snow.set_pointer(i as f64 / 30.0, target);
            step_play(&mut snow, &mut desk, &mut cat, &cover_pointer);
            assert!(cat.attention.cooldown_until.is_none());
        }

        // Removing the window without moving the pointer must not trigger.
        for i in 26..=45 {
            snow.set_pointer(i as f64 / 30.0, target);
            step_play(&mut snow, &mut desk, &mut cat, &[]);
            assert!(cat.attention.cooldown_until.is_none());
        }

        // Window over the cat's head (even while pointer is clear beside it) blocks curiosity.
        let cover_head = [Window {
            id: 2,
            frame: Rect::new(head[0] - 20.0, head[1] - 20.0, 40.0, 40.0),
            seen: 0.0,
        }];
        snow.set_pointer(1.5, [head[0] + 150.0, head[1]]);
        step_play(&mut snow, &mut desk, &mut cat, &cover_head);
        for i in 1..=25 {
            snow.set_pointer(1.5 + i as f64 / 30.0, target);
            step_play(&mut snow, &mut desk, &mut cat, &cover_head);
            assert!(cat.attention.cooldown_until.is_none());
        }

        // Moving out and deliberately dwelling in Play triggers once.
        snow.set_pointer(1.6, [head[0] + 150.0, head[1]]);
        step_play(&mut snow, &mut desk, &mut cat, &[]);
        for i in 1..=25 {
            snow.set_pointer(1.6 + i as f64 / 30.0, target);
            step_play(&mut snow, &mut desk, &mut cat, &[]);
        }
        let first_cooldown = cat.attention.cooldown_until.expect("Play should trigger");

        // Advance past cooldown, test freeze() mid-dwell cancels and disarms.
        snow.set_pointer(6.0, [head[0] + 150.0, head[1]]);
        for _ in 0..130 {
            step_play(&mut snow, &mut desk, &mut cat, &[]);
        }
        for i in 1..=8 {
            snow.set_pointer(6.0 + i as f64 / 30.0, target);
            step_play(&mut snow, &mut desk, &mut cat, &[]);
        }
        cat.freeze(&mut desk);
        for i in 9..=30 {
            snow.set_pointer(6.0 + i as f64 / 30.0, target);
            step_play(&mut snow, &mut desk, &mut cat, &[]);
        }
        assert_eq!(cat.attention.cooldown_until, Some(first_cooldown));

        // Click / pet on the cat disarms and never triggers after Petted finishes.
        snow.set_pointer(8.0, [head[0] + 150.0, head[1]]);
        step_play(&mut snow, &mut desk, &mut cat, &[]);
        cat.set_bed(&[[0; COLS]; 2], (&snow).into());
        let hit = cat.hit_target(&snow, &[], &visit, &plow, None).unwrap();
        let [press_at, ..] = testing::parts(&cat, &hit);
        desk.set_cat(Some(hit));
        assert!(desk.grab(press_at, cat.elapsed_ms / 1000.0));
        snow.set_pointer(8.1, press_at);
        step_play(&mut snow, &mut desk, &mut cat, &[]);
        desk.release(cat.elapsed_ms / 1000.0);
        snow.set_pointer(8.2, press_at);
        step_play(&mut snow, &mut desk, &mut cat, &[]);
        assert_eq!(cat.state, State::Petted);
        for i in 1..=100 {
            snow.set_pointer(8.2 + i as f64 / 30.0, press_at);
            step_play(&mut snow, &mut desk, &mut cat, &[]);
        }
        assert_eq!(cat.attention.cooldown_until, Some(first_cooldown));
    }

    #[test]
    fn facing_left_emits_screen_direction_and_core_flips_glance() {
        let mut snow = Snow::new(576., 324., DENSITIES[0].1, 30.);
        let mut cat = Cat::new(17, &snow, quiet_timing());
        cat.set_frames(Some(testing::ginger_or_fixture()));
        let visit = Visit::default();
        let plow = Plow::default();

        // Turn the cat left via a brief BallNear behind it.
        cat.step(&snow, IDLE, &visit, &plow);
        let ball = effects_core::cat::Ball {
            id: 7,
            x: f64::from(cat.drawing.uniforms.anchor[0]) - 70.0,
            speed: 80.0,
            radius: 8.0,
            user_thrown: true,
        };
        let duration = cat
            .schedule
            .timing()
            .clip(State::Turn)
            .for_posture(true)
            .duration[0];
        let clear = effects_core::objects::play::View {
            windows: &[],
            dock: None,
            fade: None,
        };
        cat.step_at(
            (&snow).into(),
            IDLE,
            (&visit, &plow),
            50,
            &[effects_core::cat::Event::BallNear(ball)],
            clear,
        );
        cat.step_at(
            (&snow).into(),
            IDLE,
            (&visit, &plow),
            51,
            &[effects_core::cat::Event::BallGone(ball.id)],
            clear,
        );
        let turned = cat.step_at(
            (&snow).into(),
            IDLE,
            (&visit, &plow),
            50 + duration,
            &[],
            clear,
        );
        assert_eq!((turned.state, turned.facing), (State::Sit, Facing::Left));
        cat.elapsed_ms = (50 + duration + 33) as f64;
        cat.step(&snow, WORK, &visit, &plow);

        let head = cat.drawing.head_center(&cat.bed, &snow).unwrap();
        assert!(head[0] < f64::from(cat.drawing.uniforms.anchor[0]));
        snow.set_pointer(0.0, [head[0] - 140.0, head[1]]);
        cat.step(&snow, WORK, &visit, &plow);

        // Hover to the SCREEN LEFT of the left-facing head -> screen signal is negative,
        // and core converts facing=Left so rig-local glance is positive.
        let mut saw_glance = None;
        for i in 1..=25 {
            snow.set_pointer(i as f64 / 30.0, [head[0] - 48.0, head[1]]);
            let f = cat.step(&snow, WORK, &visit, &plow);
            if matches!(f.beat, Some((Beat::HeadGlance, ms)) if ms == 0.0) {
                saw_glance = Some(f.glance);
            }
        }
        assert!(
            saw_glance.is_some_and(|g| g >= MIN_GLANCE),
            "{saw_glance:?}"
        );
    }

    #[test]
    fn fast_path_preserves_first_frame_previous_pointer_outside_arming_and_head_clear() {
        let visit = Visit::default();
        let plow = Plow::default();

        // Frame 0 (waiting_first_frame) keeps Phase::Fresh and records previous pointer
        // so entering the target on frame 1 triggers without needing an extra outside frame.
        let mut snow = Snow::new(576., 324., DENSITIES[0].1, 30.);
        let mut cat = Cat::new(17, &snow, quiet_timing());
        cat.set_frames(Some(testing::ginger_or_fixture()));
        let outside = [
            f64::from(cat.drawing.uniforms.anchor[0]) + 150.0,
            f64::from(cat.drawing.uniforms.anchor[1]) - 27.0,
        ];
        snow.set_pointer(0.0, outside);
        cat.step(&snow, WORK, &visit, &plow);
        assert_eq!(cat.attention.phase, Phase::Fresh);
        assert_eq!(cat.attention.last_pointer, Some(outside));

        let head = cat.drawing.head_center(&cat.bed, &snow).unwrap();
        let target = [head[0] + 48.0, head[1]];
        let mut fired = 0usize;
        for i in 1..=25 {
            snow.set_pointer(i as f64 / 30.0, target);
            let f = cat.step(&snow, WORK, &visit, &plow);
            if matches!(f.beat, Some((Beat::HeadGlance, ms)) if ms == 0.0) {
                fired += 1;
            }
        }
        assert_eq!(fired, 1);

        // Ineligible on frame 0 (Reduce Motion) disarms Fresh -> NeedExit while still recording
        // last_pointer; re-enabling on frame 1 while inside target must not trigger.
        let mut snow = Snow::new(576., 324., DENSITIES[0].1, 30.);
        snow.set_reduce_motion(true);
        let mut cat = Cat::new(17, &snow, quiet_timing());
        cat.set_frames(Some(testing::ginger_or_fixture()));
        snow.set_pointer(0.0, outside);
        cat.step(&snow, WORK, &visit, &plow);
        assert_eq!(cat.attention.phase, Phase::NeedExit);
        assert_eq!(cat.attention.last_pointer, Some(outside));
        snow.set_reduce_motion(false);
        let head = cat.drawing.head_center(&cat.bed, &snow).unwrap();
        for i in 1..=25 {
            snow.set_pointer(i as f64 / 30.0, [head[0] + 48.0, head[1]]);
            let f = cat.step(&snow, WORK, &visit, &plow);
            assert!(f.beat.is_none());
        }

        // Outside pointer occluded by a window still arms Phase::Outside when head is clear,
        // while occluding the head while pointer is outside (inside EXIT_MARGIN) disarms to NeedExit.
        let mut snow = Snow::new(576., 324., DENSITIES[0].1, 30.);
        let mut desk = Desk::new(576., 324., &[]);
        let mut cat = Cat::new(17, &snow, quiet_timing());
        cat.set_frames(Some(testing::ginger_or_fixture()));
        let step_play = |snow: &mut Snow, desk: &mut Desk, cat: &mut Cat, windows: &[Window]| {
            let now = cat.elapsed_ms / 1000.0;
            snow.step_objects_with_cat(
                desk,
                ObjectLayer::Moving,
                windows,
                now,
                Some(0),
                Some(Play {
                    cat,
                    idle: WORK,
                    visit: &visit,
                    plow: &plow,
                }),
            );
        };
        step_play(&mut snow, &mut desk, &mut cat, &[]);
        let head = cat.drawing.head_center(&cat.bed, &snow).unwrap();
        let target = [head[0] + 48.0, head[1]];
        let far = [head[0] + 150.0, head[1]];
        let in_margin = [head[0] + TARGET_X + 5.0, head[1]];

        let cover_far = [Window {
            id: 1,
            frame: Rect::new(far[0] - 20.0, far[1] - 20.0, 40.0, 40.0),
            seen: 0.0,
        }];
        snow.set_pointer(0.0, far);
        step_play(&mut snow, &mut desk, &mut cat, &cover_far);
        assert!(matches!(cat.attention.phase, Phase::Outside { .. }));
        for i in 1..=25 {
            snow.set_pointer(i as f64 / 30.0, target);
            step_play(&mut snow, &mut desk, &mut cat, &cover_far);
        }
        let first_cd = cat
            .attention
            .cooldown_until
            .expect("occluded outside pointer should still arm");

        // Advance past cooldown, re-arm outside, step into exit margin, then briefly cover head.
        snow.set_pointer(6.0, far);
        for _ in 0..130 {
            step_play(&mut snow, &mut desk, &mut cat, &[]);
        }
        assert!(matches!(cat.attention.phase, Phase::Outside { .. }));
        snow.set_pointer(10.5, in_margin);
        step_play(&mut snow, &mut desk, &mut cat, &[]);
        assert!(matches!(cat.attention.phase, Phase::Outside { .. }));

        let cover_head = [Window {
            id: 2,
            frame: Rect::new(head[0] - 20.0, head[1] - 20.0, 40.0, 40.0),
            seen: 0.0,
        }];
        snow.set_pointer(10.6, in_margin);
        step_play(&mut snow, &mut desk, &mut cat, &cover_head);
        assert_eq!(cat.attention.phase, Phase::NeedExit);

        // Uncovering head while pointer remains inside EXIT_MARGIN keeps NeedExit and never fires.
        snow.set_pointer(10.7, in_margin);
        step_play(&mut snow, &mut desk, &mut cat, &[]);
        assert_eq!(cat.attention.phase, Phase::NeedExit);
        for i in 1..=25 {
            snow.set_pointer(10.7 + i as f64 / 30.0, target);
            step_play(&mut snow, &mut desk, &mut cat, &[]);
        }
        assert_eq!(cat.attention.cooldown_until, Some(first_cd));

        // Exiting past EXIT_MARGIN rearms cleanly and triggers once.
        snow.set_pointer(12.0, far);
        step_play(&mut snow, &mut desk, &mut cat, &[]);
        assert!(matches!(cat.attention.phase, Phase::Outside { .. }));
        for i in 1..=25 {
            snow.set_pointer(12.0 + i as f64 / 30.0, target);
            step_play(&mut snow, &mut desk, &mut cat, &[]);
        }
        assert!(cat.attention.cooldown_until > Some(first_cd));
    }
}
