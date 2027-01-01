//! Hesper sets the lantern down, steps up to a cat that waits there and strokes its head. The way
//! back is the same one, so a cat that leaves only turns Hesper around.

use super::rig::*;
use super::{PARTS, Pose, breath};
use crate::rig::{Part, delta, lerp, transform};
use std::f32::consts::PI;

/// Seconds from the stand to the hand on the cat's head.
pub(crate) const TOUCH: f32 = 3.1;
/// Three strokes, each with the hand on the fur for the first part of it.
pub(crate) const STROKES: f32 = 2. * STROKE + DOWN;
const STROKE: f32 = 0.95;
const DOWN: f32 = 0.6;
/// When the face lights up, and when the hand has let go of the lantern.
const SMILE: f32 = 2.35;
const LET_GO: f32 = 1.1;
/// The raised hand is clear of the cat, on its way behind its head.
const REACH: f32 = 1.75;
/// The far boot goes first, then the near one.
const START: f32 = 1.55;
const STRIDE: f32 = 0.6;

/// Where the lantern stands, and how high its handle is over the ground there.
pub(crate) const LANTERN_AT: f32 = 20.;
const HANDLE: f32 = 21.7;
/// One step of the walk, and the middle of the near sole before it.
pub(crate) const STEP: f32 = CYCLE / 2.;
const NEAR: f32 = 6.8;
/// From the shoulder of the lantern arm to its hand.
const ARM: [f32; 2] = [21., -2.];
/// Hesper strokes the cheek of a larger cat, as its head is out of reach.
pub(crate) const HEAD_HIGH: f32 = 1.25;
/// From the top of its head.
const CHEEK: [f32; 2] = [-12., 14.5];
const CHIN: [f32; 2] = [-8.5, 18.];
/// How far its head and hat lean back for each time the cat is larger.
const LOOK: [f32; 2] = [32., 12.];
/// From the end of the sleeve to the middle of the hand.
const WRIST: f32 = 4.;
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
    /// How many times as large as in its rig the cat is.
    pub size: f32,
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
    let long = dx.hypot(dy);
    debug_assert!(long <= THIGH + SHIN, "{hip:?} {ankle:?} {long}");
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

/// The hips keep moving as the weight passes from one foot to the other.
pub(crate) fn stepped(approach: f32) -> f32 {
    2. * smooth((approach - START) / (2. * STRIDE))
}

/// Roll off the toe and land on the heel. The rear heel lifts again for the reach.
fn boot(hip: [f32; 2], phase: f32, from: f32, to: f32, heel: f32) -> [f32; 3] {
    let step = smooth(phase);
    let swing = PI * phase.clamp(0., 1.);
    let roll = swing.sin().powi(2) * swing.cos();
    let tilt = (41. + 11. * swing.cos()) * roll + heel;
    let pivot = if heel > 0. { TOE } else { mix(TOE, HEEL, step) };
    let at = [
        lerp(from, to, step) - SOLE[0] + pivot[0],
        -2.4 * (PI * step).sin(),
    ];
    leg(hip, ankle(at, pivot, tilt), tilt)
}

impl Pose {
    /// Draw the lantern arm in a little near the cat, until the lantern is set down.
    pub(crate) fn tuck(&mut self, distance: f32) {
        let joint = &JOINTS[LANTERN];
        let [x, _] = self.parts[LANTERN].point(joint, joint.pivot);
        let tuck = 3.5 * smooth((x - LANTERN_AT) / 9.) * (1. - smooth(distance.abs() / CYCLE));
        for part in [ARM_FAR, HAND, LANTERN, LIGHT] {
            self.parts[part].origin[0] -= tuck;
        }
    }
}

impl Petting {
    pub(super) fn smiles(&self) -> bool {
        self.approach > SMILE
    }

    pub(super) fn solve(self, reduced: bool) -> ([Part; PARTS], Option<Part>) {
        let along = |from: f32, to: f32| smooth((self.approach - from) / (to - from));
        let lower = along(0.25, 1.);
        let rise = along(1.15, 1.7);
        let phase = (self.approach - START) / STRIDE;
        let step = stepped(self.approach);
        let touch = along(2.65, TOUCH);
        let bend = lower * (1. - rise);
        let stride = (PI * smooth(phase.clamp(0., 2.).fract())).sin();
        let [s, press, clear] = stroke(self.stroke);

        let torso = breath(self.breath) + 7. * bend + (13. + 3. * s) * touch;
        let mut pose = RIG.stand();
        pose.root = [
            STEP * step + 1.4 * bend + (0.6 + 1.5 * s) * touch,
            1.2 * lower - 0.2 * rise - 0.85 * stride + (0.5 + 0.4 * s) * touch,
        ];
        let [root_x, root_y] = pose.root;
        let from_root = |at| {
            let [x, y] = delta(at, ANCHOR);
            [x + root_x, y + root_y]
        };

        let hip = from_root(JOINTS[THIGH_NEAR].pivot);
        let heel = (16. + 6. * s) * touch;
        let far = boot(hip, phase, -NEAR, 1.5 * STEP, heel);
        let near = boot(hip, phase - 1., NEAR, 2.5 * STEP, 0.);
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
        let high = self.size > HEAD_HIGH;
        let on_fur = if high {
            // From the cheek down to the chin.
            let chin = mix(CHEEK, CHIN, s).map(|v| v * self.size);
            [x + chin[0] - 4. * clear, y + chin[1] - 0.8 * press + clear]
        } else {
            [
                x + lerp(-1., 5., s),
                y - 3.4 + 0.8 * s + 0.6 * press - 2.8 * clear,
            ]
        };
        let handle = [LANTERN_AT, -HANDLE - self.ground];
        let arm = mix([torso, 0.], aim(shoulder, handle), lower);
        let arm = mix(arm, [-10. - 15. * step, 0.], rise);
        let [arm, out] = mix(arm, aim(shoulder, on_fur), touch);
        let hand = if high { arm + 12. * s } else { 8. + 18. * s };
        let hand = lerp(arm, hand, touch);
        let sway = if reduced { 0. } else { 2.5 };

        pose.angles[TORSO] = torso;
        // Hesper looks up at a larger cat on the way, so the brim of the hat stays off its face.
        let up = (self.size - HEAD_HIGH).max(0.) * along(START, START + 2. * STRIDE);
        pose.angles[HEAD] = 4. * bend - 9. * touch - LOOK[0] * up;
        pose.angles[HAT] = -1.5 * stride - 1.5 * bend - 7. * touch - LOOK[1] * up;
        pose.angles[CLOAK] = 3. * stride;
        pose.angles[SCARF_TAIL] = 5. * stride + 3. * bend;
        pose.angles[ARM_NEAR] = -12. * (PI * step).sin() - (14. + 3. * s) * touch;
        pose.angles[ARM_FAR] = arm - torso;
        pose.angles[HAND] = hand - arm;
        pose.angles[LANTERN] = sway * (2. * PI * lower).sin() - arm;

        let mut parts = RIG.solve(pose, None);
        let along = turn(arm + reach(ARM)[0]);
        let [cos, sin] = along;
        for part in [ARM_FAR, HAND, LANTERN, LIGHT] {
            let [x, y] = parts[part].origin;
            parts[part].origin = [x + out * cos, y + out * sin];
        }
        if high {
            // All of the arm is before the cat, so there the sleeve itself grows a little longer.
            let long = reach(ARM)[1] - WRIST;
            let grown = (long + out) / long;
            let arm = &mut parts[ARM_FAR];
            let joint = &JOINTS[ARM_FAR];
            let [cos, sin] = arm.rotation.map(|v| v * grown);
            let [x, y] = arm.point(joint, joint.pivot);
            let shoulder = [x - out * along[0], y - out * along[1]];
            arm.rotation = [cos, sin];
            arm.origin = transform(shoulder, arm.rotation, delta(joint.origin, joint.pivot));
        }
        let sleeve = (self.approach > REACH).then(|| {
            let mut sleeve = parts[ARM_FAR];
            if !high {
                let [x, y] = sleeve.origin;
                let back = 0.65 * out;
                sleeve.origin = [x - back * cos, y - back * sin];
            }
            sleeve
        });
        if self.approach > LET_GO {
            let held = parts[LANTERN].point(&JOINTS[LANTERN], JOINTS[LANTERN].pivot);
            let [dx, dy] = delta(handle, held);
            for part in [LANTERN, LIGHT] {
                let [x, y] = parts[part].origin;
                parts[part].origin = [x + dx, y + dy];
            }
        }
        (parts, sleeve)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::visit::{GAP, SCALE, gap};
    use crate::visitor::{Motion, sample};

    const FPS: usize = 240;

    fn pose(approach: f32, stroke: f32, ground: f32) -> Pose {
        pose_by(1., approach, stroke, ground)
    }

    fn pose_by(size: f64, approach: f32, stroke: f32, ground: f32) -> Pose {
        let petting = Petting {
            approach,
            stroke,
            crown: crown(size),
            size: size as f32,
            ground,
            breath: 0.,
        };
        sample(Motion::Pet(petting), false)
    }

    fn crown(size: f64) -> [f32; 2] {
        [(gap(size) - 8.5 * size) / SCALE, -39. * size].map(|v| v as f32)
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
            let same = |p| {
                for stroke in [0., STROKES] {
                    close(at(&pose(0., stroke, 3.), i, p), at(&stand, i, p));
                }
            };
            same(joint.origin);
            same([joint.origin[0] + 20., joint.origin[1] + 20.]);
        }
    }

    #[test]
    fn boots_leave_the_ground_only_to_take_their_step() {
        let middle = START + STRIDE;
        let mut poses: Vec<_> = times(0., TOUCH).map(|t| (t, pose(t, 0., 0.))).collect();
        poses.extend(times(0., STROKES).map(|s| (TOUCH, pose(TOUCH, s, 0.))));
        for (t, pose) in &poses {
            if *t <= middle {
                close(sole(pose, BOOT_NEAR, SOLE), [NEAR, 0.]);
            } else if *t >= middle + STRIDE {
                close(sole(pose, BOOT_NEAR, SOLE), [2.5 * STEP, 0.]);
            }
            if *t <= START {
                close(sole(pose, BOOT_FAR, SOLE), [-NEAR, 0.]);
            } else if *t >= middle {
                close(
                    sole(pose, BOOT_FAR, TOE),
                    [1.5 * STEP - SOLE[0] + TOE[0], 0.],
                );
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
    fn the_near_foot_leads_as_in_the_walk_and_the_lantern_stays_behind() {
        let end = pose(TOUCH, 0., 0.);
        let walk = sample(Motion::Walk { distance: CYCLE }, false);
        let lead = |p: &Pose| sole(p, BOOT_NEAR, SOLE)[0] - sole(p, BOOT_FAR, SOLE)[0];
        assert!(lead(&walk) > 0. && lead(&end) > 0.);
        let lantern = at(&end, LANTERN, JOINTS[LANTERN].pivot);
        assert!(lantern[0] <= sole(&end, BOOT_FAR, SOLE)[0]);
        assert_eq!(end.paint()[PARTS - 1].tile, LANTERN);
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
    fn the_lantern_and_the_cloak_stay_clear_of_the_cat() {
        let room = |pose: &Pose, part, point| GAP - SCALE * f64::from(at(pose, part, point)[0]);
        let lantern = |mut pose: Pose| {
            pose.tuck(0.);
            // The lip of the cap and the widest point of the glass, without the glow.
            for point in [[77.5, 42.5], [76., 48.], [75., 51.5]] {
                let clear = room(&pose, LANTERN, point) - 26.;
                assert!(clear >= 14., "{point:?} {clear}");
            }
        };
        for reduced in [false, true] {
            for seconds in times(0., 2.22) {
                lantern(sample(Motion::Lift { seconds }, reduced));
            }
            for walk in times(0., 1.) {
                lantern(sample(Motion::Blend { walk }, reduced));
            }
        }
        for t in times(0., TOUCH) {
            lantern(pose(t, 0., 0.));
        }
        for s in times(0., STROKES) {
            let pose = pose(TOUCH, s, 0.);
            // The cheek comes out further than the temple and ear.
            for (part, point, fur) in [
                (CLOAK, [55., 44.], 26.),
                (CLOAK, [53., 37.], 26.),
                (SCARF, [54., 24.5], 26.),
                (SCARF, [55., 29.], 26.),
                (HEAD, [54., 26.], 26.),
                (HEAD, [57.5, 22.], 22.),
                (HEAD, [57.5, 17.], 22.),
            ] {
                let clear = room(&pose, part, point) - fur;
                assert!(clear >= 2., "{s} {part} {point:?} {clear}");
            }
            let brim = at(&pose, HAT, [62., 16.]);
            assert!(-f64::from(brim[1]) * SCALE > 40.);
        }
    }

    #[test]
    fn each_stroke_runs_over_the_head_and_comes_back_above_it() {
        let hand = |s| delta(at(&pose(TOUCH, s, 0.), HAND, JOINTS[HAND].pivot), crown(1.));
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
                assert_eq!(behind.parts[ARM_FAR].opacity, 1.);
                for part in behind.parts.iter().filter(|p| p.opacity > 0.) {
                    assert_eq!(part.tile, ARM_FAR);
                }
                assert!(behind.behind().is_none());
            }
        }
        for size in [0.8, 1., 1.25] {
            for s in times(0., STROKES) {
                let pose = pose_by(size, TOUCH, s, 0.);
                let pivot = JOINTS[ARM_FAR].pivot;
                let sleeve = pose.behind().unwrap().parts[ARM_FAR];
                let [x, y] = delta(
                    sleeve.point(&JOINTS[ARM_FAR], pivot),
                    at(&pose, TORSO, pivot),
                );
                assert!(x.hypot(y) < 9.2, "{size} {s}: {}", x.hypot(y));
            }
        }
    }

    #[test]
    fn a_cat_whose_head_is_too_high_is_stroked_from_the_cheek_to_the_chin() {
        for size in [1.3, 1.45, 1.6, 1.8, 2.] {
            let hand = |s| at(&pose_by(size, TOUCH, s, 0.), HAND, JOINTS[HAND].pivot);
            for s in times(0., DOWN) {
                let [x, y] = delta(hand(s), crown(size)).map(|v| f64::from(v) / size);
                assert!((-12.1..=-8.4).contains(&x), "{size} {s} {x}");
                assert!((13.8..=18.1).contains(&y), "{size} {s} {y}");
            }
            // The brim of the hat stays off its face.
            let off = |pose: &Pose| {
                let brim = at(pose, HAT, [62., 16.]);
                gap(size) - 21.5 * size - SCALE * f64::from(brim[0])
            };
            for t in times(0., TOUCH) {
                let clear = off(&pose_by(size, t, 0., 0.));
                assert!(clear > 0., "{size} {t} {clear}");
            }
            for s in times(0., STROKES) {
                let pose = pose_by(size, TOUCH, s, 0.);
                let clear = off(&pose);
                assert!(clear > 0., "{size} {s} {clear}");
                // One sleeve reaches from the cloak to the hand and hardly grows.
                let sleeve = pose.behind().unwrap().parts[ARM_FAR];
                let [cos, sin] = sleeve.rotation;
                let grown = cos.hypot(sin);
                assert!((0.75..1.6).contains(&grown), "{size} {s} {grown}");
                let pivot = JOINTS[ARM_FAR].pivot;
                close(
                    sleeve.point(&JOINTS[ARM_FAR], pivot),
                    at(&pose, TORSO, pivot),
                );
                let cuff = sleeve.point(&JOINTS[ARM_FAR], [66.2, 32.3]);
                let hand = at(&pose, HAND, JOINTS[HAND].pivot);
                let [x, y] = delta(hand, cuff);
                assert!(x.hypot(y) < 5.5, "{size} {s} {}", x.hypot(y));
            }
        }
    }

    #[test]
    fn nothing_jumps_on_the_way_there_the_strokes_or_the_way_back() {
        let step = |a: [f32; 2], b| delta(a, b).map(|v| v * FPS as f32);
        for (size, ground) in [
            (1., -4.),
            (1., 0.),
            (1., 5.),
            (0.8, 0.),
            (1.3, 0.),
            (2., 0.),
        ] {
            let pose = |approach, stroke| pose_by(size, approach, stroke, ground);
            let there = times(0., TOUCH).map(|t| pose(t, 0.));
            let strokes = times(0., STROKES).map(|s| pose(TOUCH, s));
            let back = times(0., TOUCH).rev().map(|t| pose(t, STROKES));
            let mut poses: Vec<_> = there.chain(strokes.skip(1)).chain(back.skip(1)).collect();
            for pose in &mut poses {
                pose.tuck(0.);
            }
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
