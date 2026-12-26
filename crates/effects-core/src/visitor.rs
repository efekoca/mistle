//! Hesper's winter pose in points relative to the ground anchor. The caller supplies travel.

pub(crate) mod petting;
mod rig;

pub use crate::rig::Part;
use crate::rig::lerp;
pub use petting::Petting;
use rig::*;
pub(crate) use rig::{BREATH_PERIOD, RIG};
use std::f32::consts::TAU;

pub const PARTS: usize = 19;
const BLINK: usize = 19;
const HAPPY: usize = 20;
const STEADY: usize = 21;

#[derive(Clone, Copy, Debug)]
pub enum Motion {
    /// Distance travelled in points since the first near-foot contact.
    Walk { distance: f32 },
    /// Elapsed breath time. Blink scheduling belongs to the caller.
    Stand { seconds: f32, blink: bool },
    /// Elapsed lift time. Holds the neutral pose after the last key.
    Lift { seconds: f32 },
    /// Weight of the first walk pose, from 0 (standing) to 1 (walking).
    Blend { walk: f32 },
    /// With a cat ahead.
    Pet(Petting),
}

#[derive(Clone, Copy, Debug)]
pub struct Pose {
    /// In joint order, including the brim snow and the normally hidden glint.
    pub parts: [Part; PARTS],
    /// The far sleeve while it reaches around the cat.
    around: Option<Part>,
}

impl Pose {
    /// Hesper walks behind the lantern once it is on the ground.
    pub fn paint(mut self) -> [Part; PARTS] {
        if self.around.is_some() {
            self.parts[LIGHT..].rotate_left(2);
        }
        self.parts
    }

    /// What the cat is drawn over: the sleeve that reaches around it.
    pub fn behind(&self) -> Option<Self> {
        let around = self.around?;
        let mut parts = self.parts.map(|part| Part {
            opacity: 0.,
            ..part
        });
        parts[ARM_FAR] = around;
        // The cuff follows the hand, overlapping the sleeve at the shoulder.
        parts[HAND] = self.parts[ARM_FAR];
        parts[HAND].opacity = 1.;
        Some(Self {
            parts,
            around: None,
        })
    }

    pub(crate) fn blink(&mut self) {
        if self.parts[HEAD].tile == HEAD {
            self.parts[HEAD].tile = BLINK;
        }
    }
}

/// Sample local channels first so interpolation never separates a child from its socket.
pub fn sample(motion: Motion, reduced: bool) -> Pose {
    let mut face = HEAD;
    let mut glint = 0.;
    let mut around = None;
    let solve = |channels| RIG.solve(channels, reduced.then_some(LANTERN));
    let mut parts = match motion {
        Motion::Walk { distance } => solve(RIG.walk(distance)),
        Motion::Blend { walk } => solve(RIG.blend(walk)),
        Motion::Stand { seconds, blink } => {
            let mut stand = RIG.stand();
            stand.angles[TORSO] += breath(seconds);
            if blink {
                face = BLINK;
            }
            solve(stand)
        }
        Motion::Lift { seconds } => {
            let mut lift = RIG.stand();
            let ms = seconds.max(0.) * 1000. / if reduced { 1.5 } else { 1. };
            let next = LIFT.partition_point(|key| key.ms <= ms);
            if let Some(b) = LIFT.get(next) {
                let a = &LIFT[next - 1];
                let t = (ms - a.ms) / (b.ms - a.ms);
                lift.angles[ARM_FAR] += lerp(a.arm, b.arm, t);
                lift.angles[LANTERN] += lerp(a.lantern, b.lantern, t);
                lift.angles[HAT] += lerp(a.hat, b.hat, t);
                glint = lerp(a.glint, b.glint, t);
                if a.happy {
                    face = HAPPY;
                }
            }
            solve(lift)
        }
        Motion::Pet(petting) => {
            if petting.smiles() {
                face = HAPPY;
            }
            let (parts, sleeve) = petting.solve(reduced);
            around = sleeve;
            parts
        }
    };

    parts[HEAD].tile = face;
    parts[GLINT].opacity = if reduced { 0. } else { glint };
    if reduced {
        parts[LIGHT].tile = STEADY;
    }
    if around.is_some() {
        parts[ARM_FAR].opacity = 0.;
    }
    Pose { parts, around }
}

/// The turn of the torso, breathing for this long.
fn breath(seconds: f32) -> f32 {
    BREATH_DEG * (TAU * (seconds % BREATH_PERIOD) / BREATH_PERIOD).sin()
}

#[cfg(test)]
mod regression;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::sync::LazyLock;

    static ART: LazyLock<Value> = LazyLock::new(|| {
        serde_json::from_str(include_str!("../../../assets/art/visitor-parts.json")).unwrap()
    });
    const SVG: &str = include_str!("../../../assets/art/visitor.svg");
    const REST: Motion = Motion::Stand {
        seconds: 0.,
        blink: false,
    };

    fn number(v: &Value) -> f32 {
        v.as_f64().unwrap() as f32
    }

    fn xy(v: &Value) -> [f32; 2] {
        [number(&v[0]), number(&v[1])]
    }

    fn keys(v: &Value) -> [f32; 8] {
        serde_json::from_value(v.clone()).unwrap()
    }

    fn close(a: f32, b: f32) {
        assert!((a - b).abs() < 0.00005, "{a} != {b}");
    }

    fn check_box(symbol: &str, view_box: &Value) {
        let [x, y, w, h] = [0, 1, 2, 3].map(|i| &view_box[i]);
        let tag = format!(r#"<symbol id="{symbol}" viewBox="{x} {y} {w} {h}">"#);
        assert!(SVG.contains(&tag), "{tag}");
    }

    #[test]
    fn paint_order_parents_pivots_and_channels_match_the_art() {
        let order = ART["paintOrder"].as_array().unwrap();
        let walk = &ART["walk"];
        let stand = &ART["stand"];
        assert_eq!(order.len(), PARTS);
        assert_eq!(ART["parts"].as_object().unwrap().len(), PARTS);
        assert_eq!(ANCHOR, xy(&ART["anchor"]));
        assert_eq!(CYCLE, number(&walk["cycleDistance"]));
        assert_eq!(CYCLE, 2. * number(&walk["stepLength"]));
        assert_eq!(BOB.len(), walk["phaseCount"].as_u64().unwrap() as usize);
        assert_eq!(stand["root"]["dx"], 0);
        assert_eq!(stand["root"]["dy"], 0);
        assert_eq!(order[TORSO], stand["breath"]["channel"]);
        assert_eq!(BREATH_PERIOD * 1000., number(&stand["breath"]["periodMs"]));
        assert_eq!(BREATH_DEG, number(&stand["breath"]["amplitudeDeg"]));
        assert_eq!(keys(&walk["root"]["dx"]), [0.; 8]);
        assert_eq!(keys(&walk["root"]["dy"]), BOB);

        let mut solved = [false; PARTS];
        let pose = sample(REST, false);
        for i in ORDER {
            let name = order[i].as_str().unwrap();
            let part = &ART["parts"][name];
            let joint = JOINTS[i];
            assert!(!solved[i]);
            if joint.parent == ROOT {
                assert_eq!(part["parent"], "root");
            } else {
                assert!(solved[joint.parent]);
                assert_eq!(part["parent"], order[joint.parent]);
            }
            solved[i] = true;
            assert_eq!(part["paintOrder"], i);
            assert_eq!(pose.parts[i].tile, i);
            assert_eq!(pose.parts[i].opacity, if name == "glint" { 0. } else { 1. });
            assert_eq!(joint.pivot, xy(&part["pivot"]), "{name}");
            assert_eq!(joint.origin, xy(&part["viewBox"]), "{name}");
            assert_eq!(joint.stand, number(&stand["rotationDeg"][name]), "{name}");
            assert_eq!(joint.walk, keys(&walk["rotationDeg"][name]), "{name}");
            check_box(part["symbol"].as_str().unwrap(), &part["viewBox"]);
        }

        // The expression and light swaps share the original tile's frame.
        for (i, state, id) in [
            (HEAD, "blink", "vis-head-blink"),
            (HEAD, "happy", "vis-head-happy"),
            (LIGHT, "steady", "vis-light-steady"),
        ] {
            let part = &ART["parts"][order[i].as_str().unwrap()];
            assert_eq!(part["states"][state], id);
            check_box(id, &part["viewBox"]);
        }
    }

    fn point(pose: &Pose, i: usize, [x, y]: [f32; 2]) -> [f32; 2] {
        let [u, v] = JOINTS[i].origin;
        let Part {
            origin: [ox, oy],
            rotation: [c, s],
            ..
        } = pose.parts[i];
        [
            ox + (x - u) * c - (y - v) * s,
            oy + (x - u) * s + (y - v) * c,
        ]
    }

    fn degrees(part: Part) -> f32 {
        let [c, s] = part.rotation;
        s.atan2(c).to_degrees()
    }

    // Recover each local angle and socket from the final paint data.
    fn check_pose(pose: &Pose, bob: f32, angles: [f32; PARTS]) {
        for (i, j) in JOINTS.iter().enumerate() {
            let (socket, parent) = if j.parent == ROOT {
                ([j.pivot[0] - 40., j.pivot[1] - 64. + bob], 0.)
            } else {
                (
                    point(pose, j.parent, j.pivot),
                    degrees(pose.parts[j.parent]),
                )
            };
            let pivot = point(pose, i, j.pivot);
            close(pivot[0], socket[0]);
            close(pivot[1], socket[1]);
            let [c, s] = pose.parts[i].rotation;
            close(c.hypot(s), 1.);
            close(degrees(pose.parts[i]) - parent, angles[i]);
        }
    }

    fn same_pose(a: Pose, b: Pose) {
        for (a, b) in a.parts.into_iter().zip(b.parts) {
            assert_eq!(a.tile, b.tile);
            close(a.opacity, b.opacity);
            for k in 0..2 {
                close(a.origin[k], b.origin[k]);
                close(a.rotation[k], b.rotation[k]);
            }
        }
    }

    fn walk(distance: f32) -> Pose {
        sample(Motion::Walk { distance }, false)
    }

    #[test]
    fn all_eight_walk_poses_join_smoothly_across_the_loop() {
        for (i, bob) in BOB.into_iter().enumerate() {
            let distance = i as f32 * 3.75;
            let pose = walk(distance);
            check_pose(&pose, bob, JOINTS.map(|j| j.walk[i]));
            same_pose(walk(distance - 0.625), walk(distance - 0.625 + CYCLE));
            let before = walk(distance - 0.002);
            let after = walk(distance + 0.002);
            for j in 0..PARTS {
                for k in 0..2 {
                    close(
                        before.parts[j].origin[k] + after.parts[j].origin[k],
                        2. * pose.parts[j].origin[k],
                    );
                    close(
                        before.parts[j].rotation[k] + after.parts[j].rotation[k],
                        2. * pose.parts[j].rotation[k],
                    );
                }
            }
        }
    }

    #[test]
    fn both_soles_reproduce_the_authored_slip_and_clearance() {
        let verification = &ART["verification"];
        let samples = verification["samplesPerCycle"].as_u64().unwrap() as usize;
        for name in ["bootNear", "bootFar"] {
            let part = &ART["parts"][name];
            let boot = part["paintOrder"].as_u64().unwrap() as usize;
            let start = number(&ART["walk"]["stance"][name][0]) * CYCLE / 8.;
            let center = xy(&part["contactPoint"]);
            let x0 = point(&walk(start), boot, center)[0];
            let mut slip = 0_f32;
            let mut clearance = 0_f32;
            let mut edge_clearance = 0_f32;
            let mut stance = [f32::INFINITY, f32::NEG_INFINITY];
            let mut edges = stance;
            for n in 0..samples {
                let distance = CYCLE * n as f32 / samples as f32;
                let pose = walk(start + distance);
                let [x, y] = point(&pose, boot, center);
                let [heel, toe] = [0, 1].map(|i| point(&pose, boot, xy(&part["sole"][i]))[1]);
                if n <= samples / 2 {
                    slip = slip.max((distance + x - x0).abs());
                    stance = [stance[0].min(y), stance[1].max(y)];
                    edges = [edges[0].min(heel.min(toe)), edges[1].max(heel.max(toe))];
                } else {
                    clearance = clearance.max(-y);
                    edge_clearance = edge_clearance.max(-heel.max(toe));
                }
            }
            let expected = &verification[name];
            close(slip, number(&expected["maxSlip"]));
            close(clearance, number(&expected["swingClearance"]));
            close(
                edge_clearance,
                number(&expected["swingClearanceAtLowestSoleEdge"]),
            );
            for i in 0..2 {
                close(stance[i] + 64., number(&expected["stanceY"][i]));
                close(edges[i] + 64., number(&expected["stanceEdgeY"][i]));
            }
        }
    }

    #[test]
    fn blend_uses_local_channels_and_keeps_both_feet_planted() {
        let blend = |walk| sample(Motion::Blend { walk }, false);
        same_pose(blend(0.), sample(REST, false));
        same_pose(blend(1.), walk(0.));
        let [low, high] = xy(&ART["verification"]["blend"]["soleY"]);
        for n in 1..=5 {
            let t = n as f32 / 6.;
            let pose = blend(t);
            check_pose(
                &pose,
                t * BOB[0],
                JOINTS.map(|j| j.stand + (j.walk[0] - j.stand) * t),
            );
            for boot in [BOOT_FAR, BOOT_NEAR] {
                let y = point(&pose, boot, [40., 65.])[1] + 64.;
                assert!((low - 0.00005..=high + 0.00005).contains(&y), "{y}");
            }
        }
    }

    #[test]
    fn breath_pivots_at_the_hip_and_blink_only_changes_the_mask() {
        for (seconds, angle) in [(0., 0.), (0.95, 1.), (2.85, -1.), (3.8, 0.)] {
            let stand = |blink| sample(Motion::Stand { seconds, blink }, false);
            let mut pose = stand(false);
            let mut angles = JOINTS.map(|j| j.stand);
            angles[TORSO] = angle;
            check_pose(&pose, 0., angles);
            assert_eq!(pose.parts[HEAD].tile, 14);
            pose.parts[HEAD].tile = 19;
            same_pose(pose, stand(true));
        }
    }

    #[test]
    fn lift_matches_every_key_interpolates_offsets_and_holds_the_face() {
        let lift = &ART["lift"];
        let keys = lift["keyframes"].as_array().unwrap();
        assert_eq!(keys.len(), LIFT.len());
        assert_eq!(number(&lift["durationMs"]), LIFT.last().unwrap().ms);
        for (i, key) in keys.iter().enumerate() {
            assert_eq!(LIFT[i].ms, number(&key["ms"]));
            let next = keys.get(i + 1).unwrap_or(key);
            for t in [0., 0.5] {
                let interpolated = |field: &str| {
                    let a = number(&key[field]);
                    a + (number(&next[field]) - a) * t
                };
                let mut angles = JOINTS.map(|j| j.stand);
                angles[ARM_FAR] += interpolated("armFar");
                angles[LANTERN] += interpolated("lantern");
                angles[HAT] += interpolated("hat");
                let seconds = interpolated("ms") / 1000.;
                let pose = sample(Motion::Lift { seconds }, false);
                check_pose(&pose, 0., angles);
                close(pose.parts[GLINT].opacity, interpolated("glintOpacity"));
                assert_eq!(
                    pose.parts[HEAD].tile,
                    if key["face"] == "happy" { 20 } else { 14 }
                );
                assert_eq!(pose.parts[LIGHT].tile, 2);
                assert_eq!(pose.parts[SNOW].opacity, 1.);
            }
        }
        for (reduced, duration) in [(false, 1.48), (true, 2.22)] {
            for seconds in [-0.1, 0., duration, duration + 0.5, 10.] {
                same_pose(
                    sample(Motion::Lift { seconds }, reduced),
                    sample(REST, reduced),
                );
            }
        }
    }

    #[test]
    fn reduced_motion_stretches_the_lift_and_keeps_a_steady_vertical_light() {
        for n in 0..=256 {
            let t = n as f32 / 256.;
            for motion in [
                Motion::Walk {
                    distance: CYCLE * t,
                },
                Motion::Stand {
                    seconds: BREATH_PERIOD * t,
                    blink: true,
                },
                Motion::Blend { walk: t },
                Motion::Lift { seconds: 2.22 * t },
            ] {
                let pose = sample(motion, true);
                assert_eq!(pose.parts[LIGHT].tile, 21);
                assert_eq!(pose.parts[LIGHT].opacity, 1.);
                assert_eq!(pose.parts[LIGHT].rotation, [1., 0.]);
                assert_eq!(pose.parts[LANTERN].rotation, [1., 0.]);
                assert_eq!(pose.parts[GLINT].opacity, 0.);
                assert_eq!(pose.parts[SNOW].opacity, 1.);
                let hand = point(&pose, ARM_FAR, [70., 33.]);
                let lens = point(&pose, LIGHT, [70., 48.]);
                close(lens[0], hand[0]);
                close(lens[1], hand[1] + 15.);
                if let Motion::Lift { .. } = motion {
                    let normal = sample(Motion::Lift { seconds: 1.48 * t }, false);
                    close(degrees(pose.parts[ARM_FAR]), degrees(normal.parts[ARM_FAR]));
                    close(degrees(pose.parts[HAT]), degrees(normal.parts[HAT]));
                    assert_eq!(pose.parts[HEAD].tile, normal.parts[HEAD].tile);
                }
            }
        }
    }
}
