use super::*;

/// Movements that go over into each other: a frame of one, a frame of the other, and whether she
/// faces the other way there.
const SEAMS: &[(&str, isize, &str, isize, bool)] = &[
    ("rest", 0, "shy", 0, false),
    ("stand", 0, "shy", -1, false),
    ("stand", 0, "rub", 0, false),
    ("stand", 0, "rub", -1, false),
    ("stand", 0, "peer", 0, false),
    ("peer", -1, "hop", 0, false),
    ("hop", -1, "settle", 0, false),
    ("settle", -1, "rest", 0, false),
    ("rest", 0, "hopOut", 0, false),
    ("hopOut", -1, "stand", 0, false),
    ("rest", 0, "loaf", 0, false),
    ("rest", 0, "wake", -1, false),
    ("rest", 0, "lift", 0, false),
    ("rest", 0, "wash", 0, false),
    ("rest", 0, "preen", 0, false),
    ("stand", 0, "rise", -1, false),
    ("stand", 0, "scoop", 0, false),
    ("walk", 0, "walk", -1, false),
    ("loaf", -1, "curl", 0, false),
    ("curl", -1, "sleep", 0, false),
    ("spring", -1, "cradle", 0, false),
    ("cradle", -1, "follow", 0, false),
    ("cradle", 90, "unclasp", 0, false),
    ("cradle", 150, "unclasp", 0, false),
    ("cradle", 210, "unclasp", 0, false),
    ("lower", -1, "absorb", 0, false),
    ("flakeLift", -1, "flake", 101, false),
    ("turn", -1, "turnOut", -1, true),
    ("sitTurn", -1, "sitTurnOut", -1, true),
    ("rest", 0, "alarm", 0, false),
    ("stand", 0, "alarmStand", 0, false),
    ("alarm", -1, "alarmStand", -1, false),
    ("alarm", -1, "spin", 0, false),
    ("spin", -1, "spinOut", -1, true),
    ("alarm", -1, "spinOut", 0, false),
    ("alarm", -1, "bolt", 0, false),
    ("bolt", -1, "dash", 0, false),
    ("sleep", 0, "jolt", 0, false),
    ("jolt", -1, "alarm", -1, false),
    ("loaf", -1, "perk", 0, false),
    ("perk", -1, "alarm", -1, false),
    ("alarm", -1, "burst", 0, false),
    ("burst", -1, "dash", 0, false),
    ("dash", -1, "dash", 0, false),
    ("dash", 0, "leap", 0, false),
    ("leap", -1, "climb", 0, false),
    ("climb", -1, "climb", 0, false),
    ("climb", 0, "settleOut", 0, false),
    ("climb", 0, "settleIn", 0, false),
    ("settleOut", -1, "clingOut", 0, false),
    ("settleIn", -1, "clingIn", 0, false),
    ("clingOut", -1, "clingOut", 0, false),
    ("clingIn", -1, "clingIn", 0, false),
    ("clingOut", 0, "passIn", 0, false),
    ("clingIn", 0, "passOut", 0, false),
    ("clingOut", 0, "slideOut", 0, false),
    ("clingIn", 0, "slideIn", 0, false),
    ("passIn", -1, "slideIn", 0, false),
    ("passOut", -1, "slideOut", 0, false),
    ("passIn", 38, "slideIn45", 0, false),
    ("passIn", 52, "slideIn62", 0, false),
    ("passIn", 66, "slideIn79", 0, false),
    ("passOut", 72, "slideOut86", 0, false),
    ("slideIn45", -1, "slideIn", 24, false),
    ("slideIn62", -1, "slideIn", 24, false),
    ("slideIn79", -1, "slideIn", 24, false),
    ("slideOut86", -1, "slideOut", 24, false),
    ("slideOut", -1, "alight", 0, false),
    ("slideIn", -1, "alight", 0, false),
    ("alight", -1, "alightOut", 0, true),
    ("alightOut", -1, "stand", 0, false),
];

/// How many frames in a row belong together in a track of many short movements.
fn row(track: &str) -> Option<usize> {
    match track {
        "plantStart" | "plantWalk" | "plantStop" => Some(PLANT_SAMPLES),
        "fallHang" => Some(HANG_STEPS),
        "fallLift" => Some(LIFT_STEPS),
        _ => fall::steps(track),
    }
}

impl FrameSet {
    pub(super) fn posed(&self, pose: Pose, raised: bool) -> Posed {
        let mut out = Posed::default();
        let cut = pose.0 == "cradle";
        self.model.pose(self.index(pose), 2., raised, cut, &mut out);
        out
    }

    /// The points that she covers as a whole.
    pub(in crate::cat) fn solid_points(&self, index: usize) -> [[bool; PICTURE[0]]; PICTURE[1]] {
        let mut runs = &self.solid[self.poses[index].solid..];
        let mut points = [[false; PICTURE[0]]; PICTURE[1]];
        for row in &mut points {
            let (&count, rest) = runs.split_first().unwrap();
            let (ends, rest) = rest.split_at(count.into());
            for ends in ends.chunks_exact(2) {
                row[ends[0].into()..ends[1].into()].fill(true);
            }
            runs = rest;
        }
        points
    }

    /// How many points only one of them covers.
    pub(super) fn outline_delta(&self, a: Pose, b: Pose) -> usize {
        let [a, b] = [a, b].map(|pose| self.solid_points(self.index(pose)));
        let pairs = a.as_flattened().iter().zip(b.as_flattened());
        pairs.filter(|(a, b)| a != b).count()
    }
}

#[test]
fn every_frame_is_whole_and_follows_from_the_one_before() {
    testing::require_cat_frames!();
    let mut set = testing::load_coat(CatCoat::Ginger);
    for &track in TRACKS {
        // In a gallop the paws pass the body faster than it moves.
        let limit = if running(track) { 8. } else { 4. };
        let grounded = !fall::airborne(track)
            && !matches!(
                track,
                "lift" | "hang" | "hangHalf" | "hangShut" | "lower" | "scoop" | "extend"
            );
        for (local, index) in set.tracks[track].clone().enumerate() {
            let name = format!("{track} {local}");
            set.select((track, set.poses[index].phase), false).unwrap();
            let c = &set.poses[index];
            if local > 0 && row(track).is_none_or(|n| local % n != 0) {
                let was = &set.poses[index - 1];
                for ([x, y], [u, v]) in c.feet.into_iter().zip(was.feet) {
                    let step = ((x - c.shift) - (u - was.shift)).hypot(y - v);
                    assert!(step < limit, "{name}: a paw jumps {step}");
                }
            }
            let solid = set.solid_points(index);
            let solid = solid.as_flattened().iter().filter(|&&on| on).count();
            assert!(solid > 250, "{name}: only {solid} points");

            let edges = &set.edges[index * HEIGHT * 2..][..HEIGHT * 2];
            let fur = |y: usize| {
                let [left, right] = [edges[2 * y], edges[2 * y + 1]].map(usize::from);
                (left < right).then_some([left, right])
            };
            let near = |x: usize, y: usize, by: usize| {
                let rows = y.saturating_sub(by)..HEIGHT.min(y + by + 1);
                rows.filter_map(fur)
                    .any(|[left, right]| x + by >= left && x < right + by)
            };
            for y in 0..HEIGHT {
                let inside = |[left, right]: [usize; 2]| left >= 2 && right <= WIDTH - 2;
                let whole = fur(y).is_none_or(|ends| inside(ends) && (2..HEIGHT - 2).contains(&y));
                assert!(whole, "{name}: cut off at the edge of the picture");
            }
            for ([x, y], weight) in c.feet.into_iter().zip(c.weights) {
                let [x, y] = [WIDTH as f32 / 2. + 2. * x, 2. * (BASE + y)].map(|v| v as usize);
                let planted = grounded && weight > 0.05;
                assert!(!planted || near(x, y, 1), "{name}: no paw at {x} {y}");
            }
            let snow = set.snow.chunks_exact(4).enumerate();
            for (i, _) in snow.filter(|(_, p)| p[3] >= 8) {
                let (x, y) = (i % WIDTH, i / WIDTH);
                assert!(near(x, y, 4), "{name}: snow beside her at {x} {y}");
            }
        }
    }
}

#[test]
fn movements_go_over_into_each_other() {
    testing::require_cat_frames!();
    let set = testing::load_coat(CatCoat::Ginger);
    for &(from, i, to, j, turned) in SEAMS {
        let [a, b] = [(from, i), (to, j)].map(|(track, i)| {
            let range = &set.tracks[track];
            let first = if i < 0 { range.end } else { range.start };
            first.checked_add_signed(i).unwrap()
        });
        let name = format!("{from} {i} -> {to} {j}");
        let sign = if turned { -1. } else { 1. };
        let [p, q] = [a, b].map(|i| &set.poses[i]);
        for ([x, y], [u, v]) in p.centers.into_iter().zip(q.centers) {
            let step = ((x - p.shift) - sign * (u - q.shift)).hypot(y - v);
            assert!(step < 0.5, "{name}: {step}");
        }
        let mut other = set.solid_points(b);
        if turned {
            other.iter_mut().for_each(|row| row.reverse());
        }
        let solid = set.solid_points(a);
        let pairs = solid.as_flattened().iter().zip(other.as_flattened());
        let differ = pairs.filter(|(a, b)| a != b).count();
        assert!(differ <= 8, "{name}: {differ} points");
    }
}

#[test]
fn the_cheek_reaches_the_snow_without_burying_the_face_or_ear() {
    use effects_core::objects::{Desk, Saved};
    testing::require_cat_frames!();
    let set = testing::load_coat(CatCoat::Ginger);
    let mut stacks = Vec::new();
    for r in 24..=30 {
        let r = f64::from(r);
        for radii in [vec![r, 1.], vec![r, r, r]] {
            let mut desk = Desk::new(600., 300., &[Saved { x: 300., radii }]);
            desk.step(2.);
            let man = desk
                .snowman(
                    [100., 300.],
                    effects_core::objects::play::View {
                        windows: &[],
                        dock: None,
                        fade: None,
                    },
                )
                .unwrap();
            stacks.push((man.distance(), desk.balls().take(2).collect::<Vec<_>>()));
        }
    }
    for (n, idx) in set.tracks["rub"].clone().enumerate() {
        let [hx, hy] = set.poses[idx].centers[0];
        let points = set.solid_points(idx);
        // The outside of the fur, including the ear. Mirroring reverses both x axes.
        let edge: Vec<_> = points
            .iter()
            .enumerate()
            .filter_map(|(row, points)| {
                let y = f64::from(BASE) - (row as f64 + 0.5);
                let x = points.iter().rposition(|&on| on)? as f64 + 0.5 - 0.5 * PICTURE[0] as f64;
                (x > f64::from(hx) && (y + f64::from(hy)).abs() < 17.).then_some([x, y])
            })
            .collect();
        for (distance, balls) in &stacks {
            for lift in [0., 4., 7.5] {
                for (j, b) in balls.iter().enumerate() {
                    let [rx, ry] = b.axes();
                    let gap = edge
                        .iter()
                        .map(|[x, y]| {
                            let dx = (distance - x) / rx;
                            let dy = (300. - b.center_y() - lift - y) / ry;
                            (dx.hypot(dy) - 1.) * rx
                        })
                        .fold(f64::INFINITY, f64::min);
                    let touches = j == 0 && (87..=157).contains(&n);
                    // A point reaches less far out than the fur does.
                    assert!(
                        gap >= -1.3 && (!touches || gap <= 1.),
                        "frame {n} base {} ball {j} lift {lift} gap {gap:.2}",
                        balls[0].r
                    );
                }
            }
        }
    }
}

#[test]
fn a_machine_without_a_graphics_card_draws_a_fifth_of_the_triangles() {
    use crate::cat::model::{Posed, Stroke};
    testing::require_cat_frames!();
    let set = testing::load_coat(CatCoat::Ginger);
    for pose in [("rest", 0.), ("walk", 0.3), ("yawn", 0.5), ("cradle", 0.5)] {
        let [all, lighter] = [false, true].map(|software| {
            let mut posed = Posed::new(software);
            set.model
                .pose(set.index(pose), 2., false, false, &mut posed);
            let drawn = posed.strokes(false).filter_map(|(_, stroke)| match stroke {
                Stroke::Run(run) => Some(run),
                Stroke::Quads(_) => None,
            });
            drawn
                .chain(posed.casters().iter().cloned())
                .map(|r| r.len())
                .sum::<usize>()
                / 3
        });
        assert!(lighter * 5 < all, "{pose:?}: {lighter} of {all}");
    }
}

#[test]
fn every_frame_can_be_handed_to_the_gpu() {
    use crate::cat::model::{Posed, TABLE_BYTES};
    use bytemuck::cast_slice;
    testing::require_cat_frames!();
    let set = testing::load_coat(CatCoat::Ginger);
    let mut posed = Posed::default();
    for index in 0..set.poses.len() {
        for raised in [false, true] {
            set.model.pose(index, 4., raised, raised, &mut posed);
            let tables: [&[u8]; 5] = [
                cast_slice(&posed.moves),
                cast_slice(&posed.blends),
                cast_slice(&posed.bones),
                cast_slice(&posed.turns),
                cast_slice(&posed.pads),
            ];
            let largest = tables.iter().map(|t| t.len()).max().unwrap();
            assert!(largest <= TABLE_BYTES, "frame {index}: {largest} bytes");
            let frames = [false, true]
                .into_iter()
                .filter_map(|front| posed.view(front));
            let numbers: [&[f32]; 3] = [
                cast_slice(&posed.bones),
                cast_slice(&posed.turns),
                cast_slice(&posed.pads),
            ];
            let mut numbers = frames
                .map(|f| cast_slice(std::slice::from_ref(f)))
                .chain(numbers)
                .flatten();
            assert!(numbers.all(|n: &f32| n.is_finite()), "frame {index}");
        }
    }
}
