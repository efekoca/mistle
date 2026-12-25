//! Hesper sets the lantern down, steps up to a cat that waits there and strokes its head. The way
//! back is the same one, so a cat that leaves only turns Hesper around.

use super::rig::*;
use super::{PARTS, breath};
use crate::rig::{Part, delta, lerp, transform};
use std::f32::consts::PI;

/// Seconds from the stand to the hand on the cat's head.
pub(crate) const TOUCH: f32 = 2.35;
/// Three strokes, each with the hand on the fur for the first part of it.
pub(crate) const STROKES: f32 = 2. * STROKE + DOWN;
const STROKE: f32 = 0.95;
const DOWN: f32 = 0.6;
/// When the face lights up, and when the hand has let go of the lantern.
const SMILE: f32 = 1.8;
const LET_GO: f32 = 1.1;
/// The raised hand is clear of the cat, on its way behind its head.
const REACH: f32 = 1.55;
/// When the far foot takes its step.
const STRIDE: [f32; 2] = [1.4, 2.];

/// Where the lantern stands, and how high its handle is over the ground there.
pub(crate) const LANTERN_AT: f32 = 32.;
const HANDLE: f32 = 21.7;
/// One step of the walk, and the middle of the near sole before it.
const STEP: f32 = CYCLE / 2.;
const NEAR: f32 = 6.8;
/// From the shoulder of the lantern arm to its hand.
const ARM: [f32; 2] = [21., -2.];
const THIGH: f32 = 11.;
const SHIN: f32 = 15.;
/// From the ankle to the middle, the heel and the toe of a sole.
const SOLE: [f32; 2] = [1.5, 5.5];
const HEEL: [f32; 2] = [-3., 5.5];
const TOE: [f32; 2] = [6., 5.5];

#[derive(Clone, Copy, Debug)]
pub struct Petting {
    /// Seconds along the way to the cat, up to `TOUCH`.
    pub approach: f32,
    /// Seconds of stroking.
    pub stroke: f32,
    /// The top of the cat's head, from the ground anchor.
    pub crown: [f32; 2],
    /// How much higher the ground is where the lantern goes.
    pub ground: f32,
    /// Breath time, as in a stand.
    pub breath: f32,
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn turn(degrees: f32) -> [f32; 2] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    [cos, sin]
}

/// Where the hand is on the head, from its front at 0 to its back at 1, how hard it presses and
/// how far it is off the fur on its way to the next stroke.
fn stroke(seconds: f32) -> [f32; 3] {
    let u = seconds % STROKE;
    if u <= DOWN {
        let s = smooth(u / DOWN);
        [s, (PI * s).sin(), 0.]
    } else {
        let s = smooth((u - DOWN) / (STROKE - DOWN));
        [1. - s, 0., (PI * s).sin()]
    }
}

/// The ankle over a boot that is turned about a point of its sole.
fn ankle(at: [f32; 2], sole: [f32; 2], tilt: f32) -> [f32; 2] {
    delta(at, transform([0.; 2], turn(tilt), sole))
}

/// The angles from the hip to an ankle, with the knee ahead, and to a boot turned by `tilt`.
fn leg(hip: [f32; 2], ankle: [f32; 2], tilt: f32) -> [f32; 3] {
    let [dx, dy] = delta(ankle, hip);
    let long = dx.hypot(dy).min(THIGH + SHIN);
    let bend = (THIGH * THIGH + long * long - SHIN * SHIN) / (2. * THIGH * long);
    let thigh = (-dx).atan2(dy) - bend.min(1.).acos();
    let knee = [hip[0] - thigh.sin() * THIGH, hip[1] + thigh.cos() * THIGH];
    let shin = (knee[0] - ankle[0]).atan2(ankle[1] - knee[1]);
    let (thigh, shin) = (thigh.to_degrees(), shin.to_degrees());
    [thigh, shin - thigh, tilt - shin]
}

/// The direction from the shoulder of the lantern arm to its hand, and how far that is.
fn reach([dx, dy]: [f32; 2]) -> [f32; 2] {
    [dy.atan2(dx).to_degrees(), dx.hypot(dy)]
}

/// The turn of the lantern arm at `shoulder` and how far it comes out of the cloak, for a hand
/// at `to`.
fn aim(shoulder: [f32; 2], to: [f32; 2]) -> [f32; 2] {
    delta(reach(delta(to, shoulder)), reach(ARM))
}

fn mix([a, b]: [f32; 2], [c, d]: [f32; 2], t: f32) -> [f32; 2] {
    [lerp(a, c, t), lerp(b, d, t)]
}

/// How much of the step up to the cat is done.
pub(crate) fn stepped(approach: f32) -> f32 {
    let [from, to] = STRIDE;
    smooth((approach - from) / (to - from))
}

impl Petting {
    pub(super) fn smiles(&self) -> bool {
        self.approach > SMILE
    }

    /// The sleeve goes around behind the cat's head, and the hand comes over the top.
    pub(super) fn reaches(&self) -> bool {
        self.approach > REACH
    }

    pub(super) fn solve(self, reduced: bool) -> [Part; PARTS] {
        let along = |from: f32, to: f32| smooth((self.approach - from) / (to - from));
        let lower = along(0.25, 1.);
        let rise = along(1.15, 1.7);
        let step = stepped(self.approach);
        let touch = along(1.9, TOUCH);
        let bend = lower * (1. - rise);
        let stride = (PI * step).sin();
        let [s, press, clear] = stroke(self.stroke);

        let torso = breath(self.breath) + 7. * bend + (1. + 1.2 * s) * touch;
        let mut pose = RIG.stand();
        pose.root = [
            STEP * step + 1.4 * bend + (1.8 + 2.4 * s) * touch,
            1.2 * bend + 0.5 * step + 0.3 * stride + (0.7 + 0.3 * s) * touch,
        ];
        let [root_x, root_y] = pose.root;
        let from_root = |at| {
            let [x, y] = delta(at, ANCHOR);
            [x + root_x, y + root_y]
        };

        let hip = from_root(JOINTS[THIGH_NEAR].pivot);
        // The near toes stay where they are and the heel comes up as Hesper leans over.
        let heel = (16. + 6. * s) * touch;
        let toes = [NEAR - SOLE[0] + TOE[0], 0.];
        let near = leg(hip, ankle(toes, TOE, heel), heel);
        // The far foot rolls off its toes and comes down on its heel, where the walk goes on.
        let [from, to] = STRIDE;
        let swing = PI * ((self.approach - from) / (to - from)).clamp(0., 1.);
        let roll = swing.sin().powi(2) * swing.cos();
        let tilt = (41. + 11. * swing.cos()) * roll;
        let from = -NEAR - SOLE[0] + TOE[0];
        let to = 1.5 * STEP - SOLE[0] + HEEL[0];
        let foot = ankle(
            [lerp(from, to, step), -2.4 * stride],
            mix(TOE, HEEL, step),
            tilt,
        );
        let far = leg(hip, foot, tilt);
        for (joints, angles) in [
            ([THIGH_NEAR, SHIN_NEAR, BOOT_NEAR], near),
            ([THIGH_FAR, SHIN_FAR, BOOT_FAR], far),
        ] {
            for (joint, angle) in joints.into_iter().zip(angles) {
                pose.angles[joint] = angle;
            }
        }

        let shoulder = delta(JOINTS[ARM_FAR].pivot, JOINTS[TORSO].pivot);
        let shoulder = transform(hip, turn(torso), shoulder);
        let [x, y] = self.crown;
        let on_head = [
            x + lerp(-1., 5., s),
            y - 3.4 + 0.8 * s + 0.6 * press - 2.8 * clear,
        ];
        let handle = [LANTERN_AT, -HANDLE - self.ground];
        let arm = mix([torso, 0.], aim(shoulder, handle), lower);
        let arm = mix(arm, [-36., 1.5], rise);
        let [arm, out] = mix(arm, aim(shoulder, on_head), touch);
        let hand = lerp(arm, 8. + 18. * s, touch);
        let sway = if reduced { 0. } else { 2.5 };

        pose.angles[TORSO] = torso;
        pose.angles[HEAD] = 4. * bend + (3. + 2. * s) * touch;
        pose.angles[HAT] = -1.5 * stride - 1.5 * bend;
        pose.angles[CLOAK] = 3. * stride;
        pose.angles[SCARF_TAIL] = 5. * stride + 3. * bend;
        pose.angles[ARM_NEAR] = -14. * step - 3. * s * touch;
        pose.angles[ARM_FAR] = arm - torso;
        pose.angles[HAND] = hand - arm;
        pose.angles[LANTERN] = sway * (2. * PI * lower).sin() - arm;

        let mut parts = RIG.solve(pose, None);
        let [cos, sin] = turn(arm + reach(ARM)[0]);
        for part in [ARM_FAR, HAND, LANTERN, LIGHT] {
            let [x, y] = parts[part].origin;
            parts[part].origin = [x + out * cos, y + out * sin];
        }
        if self.approach > LET_GO {
            let held = parts[LANTERN].point(&JOINTS[LANTERN], JOINTS[LANTERN].pivot);
            let [dx, dy] = delta(handle, held);
            for part in [LANTERN, LIGHT] {
                let [x, y] = parts[part].origin;
                parts[part].origin = [x + dx, y + dy];
            }
        }
        parts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::visitor::{Motion, Pose, sample};

    const CROWN: [f32; 2] = [48.4, -39.];
    const FPS: usize = 240;

    fn pose(approach: f32, stroke: f32, ground: f32) -> Pose {
        let petting = Petting {
            approach,
            stroke,
            crown: CROWN,
            ground,
            breath: 0.,
        };
        sample(Motion::Pet(petting), false)
    }

    fn at(pose: &Pose, part: usize, point: [f32; 2]) -> [f32; 2] {
        pose.parts[part].point(&JOINTS[part], point)
    }

    fn sole(pose: &Pose, boot: usize, [x, y]: [f32; 2]) -> [f32; 2] {
        let [u, v] = JOINTS[boot].pivot;
        at(pose, boot, [u + x, v + y])
    }

    fn close(a: [f32; 2], b: [f32; 2]) {
        assert!((0..2).all(|i| (a[i] - b[i]).abs() < 0.01), "{a:?} {b:?}");
    }

    fn times(from: f32, to: f32) -> impl DoubleEndedIterator<Item = f32> {
        let n = ((to - from) * FPS as f32) as usize;
        (0..=n).map(move |i| from + i as f32 / FPS as f32)
    }

    #[test]
    fn hesper_stands_as_usual_before_and_after() {
        let stand = Motion::Stand {
            seconds: 0.,
            blink: false,
        };
        let stand = sample(stand, false);
        for (i, joint) in JOINTS.iter().enumerate() {
            let same = |p| close(at(&pose(0., 0., 3.), i, p), at(&stand, i, p));
            same(joint.origin);
            same([joint.origin[0] + 20., joint.origin[1] + 20.]);
        }
    }

    #[test]
    fn boots_leave_the_ground_only_to_take_the_step() {
        let from = [-NEAR, 0.];
        let to = [1.5 * STEP, 0.];
        let mut poses: Vec<_> = times(0., TOUCH).map(|t| (t, pose(t, 0., 0.))).collect();
        poses.extend(times(0., STROKES).map(|s| (TOUCH, pose(TOUCH, s, 0.))));
        for (t, pose) in &poses {
            close(sole(pose, BOOT_NEAR, TOE), [NEAR - SOLE[0] + TOE[0], 0.]);
            if *t <= STRIDE[0] {
                close(sole(pose, BOOT_FAR, SOLE), from);
            } else if *t >= STRIDE[1] {
                close(sole(pose, BOOT_FAR, SOLE), to);
            }
            for boot in [BOOT_NEAR, BOOT_FAR] {
                for part in [HEEL, TOE] {
                    let [_, y] = sole(pose, boot, part);
                    assert!((-6.5..0.05).contains(&y), "{t} {boot} {y}");
                }
            }
        }
    }

    #[test]
    fn the_lantern_stands_where_the_hand_has_left_it() {
        for ground in [-4., 0., 5.] {
            for t in times(LET_GO + 0.01, TOUCH) {
                let pose = pose(t, 0., ground);
                let handle = at(&pose, LANTERN, JOINTS[LANTERN].pivot);
                close(handle, [LANTERN_AT, -HANDLE - ground]);
                close(pose.parts[LANTERN].rotation, [1., 0.]);
            }
            let hand = at(&pose(LET_GO, 0., ground), HAND, JOINTS[HAND].pivot);
            close(hand, [LANTERN_AT, -HANDLE - ground]);
        }
    }

    #[test]
    fn each_stroke_runs_over_the_head_and_comes_back_above_it() {
        let hand = |s| delta(at(&pose(TOUCH, s, 0.), HAND, JOINTS[HAND].pivot), CROWN);
        for n in 0..3 {
            let start = n as f32 * STROKE;
            close(hand(start), hand(0.));
            let mut last = f32::MIN;
            for s in times(0., DOWN) {
                let [x, y] = hand(start + s);
                assert!(x >= last && (-1.01..=5.01).contains(&x), "{x}");
                assert!((-3.5..=-2.).contains(&y), "{y}");
                last = x;
            }
            if n < 2 {
                let [_, y] = hand(start + 0.5 * (DOWN + STROKE));
                assert!(y < -5., "{y}");
            }
        }
    }

    #[test]
    fn the_sleeve_goes_behind_the_cat_and_never_comes_out_of_the_cloak() {
        for t in times(0., TOUCH) {
            let pose = pose(t, 0., 0.);
            let behind = pose.behind();
            assert_eq!(behind.is_some(), t > REACH);
            assert_eq!(pose.parts[ARM_FAR].opacity, f32::from(u8::from(t <= REACH)));
            if let Some(behind) = behind {
                let shown = |i: &usize| behind.parts[*i].opacity > 0.;
                assert_eq!((0..PARTS).filter(shown).collect::<Vec<_>>(), [ARM_FAR]);
                assert!(behind.behind().is_none());
            }
        }
        for s in times(0., STROKES) {
            let pose = pose(TOUCH, s, 0.);
            let pivot = JOINTS[ARM_FAR].pivot;
            let sleeve = pose.behind().unwrap().parts[ARM_FAR].point(&JOINTS[ARM_FAR], pivot);
            let [x, y] = delta(sleeve, at(&pose, TORSO, pivot));
            assert!(x.hypot(y) < 9.2, "{s}: {}", x.hypot(y));
        }
    }

    #[test]
    fn nothing_jumps_on_the_way_there_or_during_the_strokes() {
        let step = |a: [f32; 2], b| delta(a, b).map(|v| v * FPS as f32);
        for ground in [-4., 0., 5.] {
            let there = times(0., TOUCH).map(|t| pose(t, 0., ground));
            let strokes = times(0., STROKES).map(|s| pose(TOUCH, s, ground));
            let poses: Vec<_> = there.chain(strokes.skip(1)).collect();
            for (i, joint) in JOINTS.iter().enumerate() {
                let [x, y] = joint.origin;
                for corner in [[x, y], [x + 24., y + 16.]] {
                    let mut last = [0.; 2];
                    for pair in poses.windows(2) {
                        let speed = step(at(&pair[1], i, corner), at(&pair[0], i, corner));
                        let [dx, dy] = delta(speed, last);
                        assert!(speed[0].hypot(speed[1]) < 135., "{i} {speed:?}");
                        assert!(dx.hypot(dy) < 16., "{i} {speed:?} {last:?}");
                        last = speed;
                    }
                }
            }
        }
    }
}
