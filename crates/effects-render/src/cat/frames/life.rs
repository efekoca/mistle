//! Short routes back to the seated pose in the existing 30 Hz captures.
use super::Pose;

pub(super) const MAX_MS: f64 = effects_core::cat::SEATED_RETREAT_MS as f64;
const SPLICE_MS: f64 = 28.;

// (Through capture, ms per step) at the idle pace. Give the fast arcs more
// time than the small changes at either end. These knots follow the projected
// paws and visible colour changes in MCAT3D10, shared across all four coats.
type Pace = &'static [(u8, u8)];
#[rustfmt::skip]
fn pace(track: &str) -> Pace {
    match track {
        "wash" => &[
            // Unfold the initial lift and give each tongue retraction the same time.
            (8, 7), (14, 12), (27, 15), (33, 10), (87, 8),
            // Cross the muzzle, wipe, then ease the head up as the paw lands.
            (93, 7), (105, 10), (110, 6), (163, 8), (187, 7), (200, 5),
            (205, 10), (219, 14), (223, 8), (228, 4),
        ],
        "scratch" => &[
            (12, 5), (18, 10), (27, 20), (34, 16), (39, 8), (91, 12),
            (96, 8), (104, 15), (114, 20), (121, 10), (132, 4),
        ],
        "preen" => &[
            (6, 5), (11, 15), (20, 24), (25, 13), (107, 8),
            (111, 10), (130, 18), (136, 10), (144, 4),
        ],
        "watch" => &[
            (24, 3), (33, 6), (60, 10), (67, 5), (88, 2), (94, 7),
            (107, 12), (114, 7), (133, 8), (151, 4), (156, 2),
        ],
        "shove" | "shoveNear" => &[
            // One paw after the other.
            (5, 4), (12, 10), (24, 14), (35, 16), (37, 6), (122, 8), (147, 1), (157, 14),
            (185, 14), (203, 6), (225, 6),
        ],
        _ => unreachable!(),
    }
}

// A cut is a pair of matching poses, never an interval to scrub through.
// Finish or retract only the current half-stroke before switching arcs.
fn splice(track: &str, i: u8) -> (u8, u8) {
    match (track, i) {
        // Retract to the nearer closed mouth. Through the first peak (42)
        // we can run straight back down the lift without a splice.
        ("wash", 43..=60) => (51, 33),
        ("wash", 61..=78) => (69, 33),
        ("wash", 79..=98) => (87, 33),
        // Finish a reach near the temple on the last wipe. Once descending,
        // go straight from cheek to landing. On the return arc (139..163)
        // use the nearer end, preferring the cheek at the midpoint.
        ("wash", 99..=110) => (110, 163),
        ("wash", 111..=151) => (139, 194),
        // At the top of each rake the hind toes are level with the ear.
        ("scratch", 45..=54) => (49, 91),
        ("scratch", 55..=64) => (59, 91),
        ("scratch", 65..=74) => (69, 91),
        ("scratch", 75..=85) => (80, 91),
        // Match the head pitch on either side of a comb.
        ("preen", 35..=45) => (41, 103),
        ("preen", 46..=52) => (49, 25),
        ("preen", 53..=59) => (56, 29),
        ("preen", 60..=67) => (64, 107),
        ("preen", 68..=74) => (71, 29),
        ("preen", 75..=83) => (79, 106),
        ("preen", 84..=96) => (92, 29),
        // Both paws against the ball as she first put them there.
        ("shove" | "shoveNear", 38..=53) => (38, 37),
        ("shove" | "shoveNear", 54..=69) => (68, 37),
        ("shove" | "shoveNear", 70..=85) => (70, 37),
        ("shove" | "shoveNear", 86..=102) => (101, 37),
        ("shove" | "shoveNear", 103..=121) => (103, 37),
        ("shove" | "shoveNear", 122..=156) => (157, 37),
        _ => (i, i),
    }
}

pub(super) struct Retreat {
    source: Pose,
    pace: Pace,
    start: f64,
    cut: f64,
    join: f64,
    end: f64,
}

impl Retreat {
    pub(super) fn new(source @ (track, at): Pose) -> Self {
        let pace = pace(track);
        let last = pace.last().unwrap().0;
        // Start at the same discrete sample FrameSet::index actually drew.
        let i = (at.clamp(0., 1.) * f64::from(last)).round() as u8;
        let (cut, join) = splice(track, i);
        let toward_start = join < last / 2;
        let time = |frame: u8| {
            let (mut from, mut ms) = (0, 0.);
            for &(to, step) in pace {
                ms += f64::from(to.min(frame) - from) * f64::from(step);
                if to >= frame {
                    break;
                }
                from = to;
            }
            ms
        };
        Self {
            source,
            pace,
            start: time(i),
            cut: time(cut),
            join: time(join),
            end: if toward_start { 0. } else { time(last) },
        }
    }

    fn approach(&self) -> f64 {
        // Allow a short beat across the splice, half on each side.
        (self.start - self.cut).abs() + if self.cut == self.join { 0. } else { SPLICE_MS }
    }

    pub(super) fn duration(&self) -> f64 {
        self.approach() + (self.join - self.end).abs()
    }

    pub(super) fn sample(&self, ms: f64) -> Pose {
        if ms <= 0. {
            return self.source;
        }
        let advance = |a: f64, b: f64, t: f64| a + (b - a).signum() * t.clamp(0., (b - a).abs());
        let mut time = if ms < self.approach() - SPLICE_MS / 2. {
            advance(self.start, self.cut, ms)
        } else {
            advance(self.join, self.end, ms - self.approach())
        };
        let mut from = 0;
        for &(to, step) in self.pace {
            let span = f64::from(to - from) * f64::from(step);
            if time <= span {
                let frame = f64::from(from) + time / f64::from(step);
                return (
                    self.source.0,
                    frame / f64::from(self.pace.last().unwrap().0),
                );
            }
            from = to;
            time -= span;
        }
        (self.source.0, 1.)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{FrameSet, HEIGHT, State, TIMING, WIDTH, life_duration, settle_gesture};
    use super::*;
    use crate::cat::testing;

    const TRACKS: [&str; 4] = ["wash", "scratch", "preen", "watch"];

    #[test]
    fn every_cut_leaves_the_stroke_once_and_reaches_neutral() {
        for track in TRACKS {
            let last = pace(track).last().unwrap().0;
            assert_eq!(f64::from(last) * 1000., life_duration(track).unwrap() * 30.);
            for i in 0..=last {
                let source = (track, f64::from(i) / f64::from(last));
                let retreat = Retreat::new(source);
                assert_eq!(retreat.sample(0.), source);
                assert!(retreat.duration() <= MAX_MS);
                let mut remaining = retreat.duration();
                let mut previous = i;
                let mut cuts = 0;
                let mut strokes = 0;
                // Sample faster than the shortest step. Count actual captures
                // inside the authored stroke windows, including any
                // traversed backwards, independently of the route clock.
                for ms in 1..=retreat.duration() as u32 {
                    let (id, at) = retreat.sample(f64::from(ms));
                    assert_eq!(id, track);
                    assert!((0. ..=1.).contains(&at));
                    let n = (at * f64::from(last)).round() as u8;
                    if n == previous {
                        continue;
                    }
                    if previous.abs_diff(n) > 1 {
                        cuts += 1;
                    }
                    match (track, n) {
                        ("wash", _) => {
                            strokes += usize::from(matches!(n, 34..=50 | 52..=68 | 70..=86));
                            // Every displayed frame has one way out, even on
                            // a second interruption. Only skip matching poses.
                            let next = match previous {
                                51 | 69 | 87 => 33,
                                110 => 163,
                                139 => 194,
                                // Retract an extending tongue, or back down
                                // the lower half of a reach to the temple.
                                1..=42 | 52..=60 | 70..=78 | 88..=98 | 140..=151 => previous - 1,
                                _ => previous + 1,
                            };
                            assert_eq!(n, next, "{source:?} after {previous}");
                            let resumed = Retreat::new((id, at));
                            assert!(resumed.duration() < remaining);
                            assert_eq!(resumed.sample(MAX_MS), retreat.sample(MAX_MS));
                            remaining = resumed.duration();
                        }
                        ("scratch", 39..=91) | ("preen", 29..=103) => strokes += 1,
                        ("watch", _) if i < last / 2 => assert!(n < previous),
                        ("watch", _) => assert!(n > previous),
                        _ => {}
                    }
                    previous = n;
                }
                assert!(previous == 0 || previous == last);
                assert!(cuts <= usize::from(track != "watch"));
                // Less than a complete stroke even at the fastest rhythm.
                let limit = match track {
                    "wash" => 8, // At most the interior of one 9-step half-lick.
                    "scratch" => 7,
                    "preen" => 10,
                    _ => 0,
                };
                assert!(strokes <= limit, "{source:?} crossed {strokes} samples");
            }
        }
    }

    #[test]
    fn actual_splices_match_both_the_rig_and_visible_pixels() {
        let dir = testing::require_cat_frames!();
        for coat in ["black", "white", "grey", "ginger"] {
            let mut set =
                FrameSet::parse(std::fs::read(dir.join(format!("{coat}.mcat"))).unwrap()).unwrap();
            assert_eq!(set.tracks.len(), 119, "{coat}");
            assert_eq!(set.poses.len(), 7656, "{coat}");
            for track in TRACKS.into_iter().chain(["shove", "shoveNear"]) {
                let last = pace(track).last().unwrap().0;
                assert_eq!(set.tracks[track].len(), usize::from(last) + 1);
                let pose = |i| (track, f64::from(i) / f64::from(last));
                let mut pairs = std::collections::BTreeSet::new();
                for i in 0..=last {
                    let (a, b) = splice(track, i);
                    if a != b {
                        pairs.insert((a, b));
                    }
                }
                let cuts = pairs.into_iter().map(|(a, b)| (pose(a), pose(b)));
                for (from, to) in cuts.chain([(pose(0), ("rest", 0.)), (pose(last), ("rest", 0.))])
                {
                    let a = &set.poses[set.index(from)];
                    let b = &set.poses[set.index(to)];
                    assert_eq!(a.shift, b.shift);
                    for ([x, y], [u, v]) in a
                        .feet
                        .into_iter()
                        .chain(a.centers)
                        .zip(b.feet.into_iter().chain(b.centers))
                    {
                        assert!((x - u).hypot(y - v) < 0.5, "{from:?} -> {to:?}");
                    }
                    // Only the premultiplied colour layer, not the snow mask.
                    set.select(from, false).unwrap();
                    let pixels = set.pixels[..WIDTH * HEIGHT * 4].to_vec();
                    set.select(to, false).unwrap();
                    let delta: u32 = pixels
                        .iter()
                        .zip(&set.pixels)
                        .map(|(a, b)| u32::from(a.abs_diff(*b)))
                        .sum();
                    let limit = if to.0 == "rest" { 0 } else { 180 * 4 * 255 };
                    assert!(delta <= limit, "{coat} {from:?} -> {to:?}: {delta}");
                }
            }
        }
    }

    #[test]
    fn each_paw_and_hit_region_stay_continuous_through_a_short_reaction() {
        use State::*;
        let dir = testing::require_cat_frames!();
        let set = testing::load_coat(&dir, effects_core::CatCoat::Black);
        for track in TRACKS {
            let captures = &set.poses[set.tracks[track].clone()];
            let last = (captures.len() - 1) as f64;
            for source in captures {
                let from = (track, source.phase);
                for (target, span, end) in [
                    ("pet", TIMING.clip(Petted).duration[0], 1.),
                    ("lift", TIMING.clip(Carried).duration[0], 1.),
                    ("swat", TIMING.clip(Bat).markers[0].0[0], 0.4),
                    ("stalk", TIMING.clip(Crouch).exit[0], 1.),
                    (
                        "sitTurn",
                        TIMING.clip(Turn).for_posture(true).markers[0].0[0],
                        1.,
                    ),
                ] {
                    for (hz, paw_limit, center_limit) in
                        [(15., 19., 2.2), (30., 10.5, 1.3), (60., 6.5, 0.8)]
                    {
                        let mut prior = source;
                        let mut descending = false;
                        for tick in 1.. {
                            let t = (f64::from(tick) * 1000. / (hz * span as f64)).min(1.);
                            let pose = settle_gesture(from, (target, t * end)).unwrap();
                            let current = &set.poses[set.index(pose)];
                            for ([x, y], [u, v]) in prior.feet.into_iter().zip(current.feet) {
                                let step = (x - prior.shift - u + current.shift).hypot(y - v);
                                assert!(
                                    step < paw_limit,
                                    "{hz}Hz {from:?} -> {target} at {pose:?}: {step}"
                                );
                            }
                            if pose.0 != track {
                                break;
                            }
                            // Only finish a reach already near the temple.
                            // A tick can cross its apex, but after the first
                            // downward step the paw must never rise again.
                            if track == "wash" {
                                let i = (prior.phase * last).round() as u8;
                                let dy = current.feet[0][1] - prior.feet[0][1];
                                assert!(
                                    dy >= 0. || (!descending && matches!(i, 99..=109 | 152..=162)),
                                    "{hz}Hz {from:?} -> {target}: paw rose at {pose:?}"
                                );
                                descending |= dy > 0.;
                            }
                            for ([x, y], [u, v]) in prior.centers.into_iter().zip(current.centers) {
                                let step = (x - prior.shift - u + current.shift).hypot(y - v);
                                assert!(
                                    step < center_limit,
                                    "{hz}Hz {from:?} -> {target} at {pose:?}: {step}"
                                );
                            }
                            assert!(t < 1.);
                            prior = current;
                        }
                    }
                }
            }
        }
    }

    fn furthest(from: &[[f32; 2]], to: &[[f32; 2]]) -> f32 {
        let steps = from.iter().zip(to);
        steps
            .map(|([x, y], [u, v])| (x - u).hypot(y - v))
            .fold(0., f32::max)
    }

    #[test]
    fn the_paws_come_off_a_big_ball_without_a_jump() {
        use State::*;
        const PUSHES: [&str; 2] = ["shove", "shoveNear"];
        let last = f64::from(pace("shove").last().unwrap().0);
        for track in PUSHES {
            for i in 0..=last as u8 {
                let retreat = Retreat::new((track, f64::from(i) / last));
                assert!(retreat.duration() <= MAX_MS, "{i}: {}", retreat.duration());
                let (_, end) = retreat.sample(MAX_MS);
                assert_eq!(end, if i < 157 { 0. } else { 1. }, "{track} {i}");
            }
        }
        let dir = testing::require_cat_frames!();
        let set = testing::load_coat(&dir, effects_core::CatCoat::Black);
        let [gather, _] = TIMING.gather;
        let targets = [
            ("pet", TIMING.clip(Petted).duration[0] + gather, 1.),
            ("lift", TIMING.clip(Carried).duration[0] + gather / 2, 1.2),
            (
                "alarm",
                TIMING.clip(Alarm).duration[0] + gather * 4 / 5,
                1.2,
            ),
        ];
        let rates = [(15., 15.5, 4.5), (30., 9.5, 3.), (60., 6., 1.9)];
        for track in PUSHES {
            for source in &set.poses[set.tracks[track].clone()] {
                let from = (track, source.phase);
                for (target, ms, haste) in targets {
                    for (hz, paw_limit, center_limit) in rates {
                        let mut prior = source;
                        for tick in 1.. {
                            let t = (f64::from(tick) * 1000. / (hz * ms as f64)).min(1.);
                            let pose = settle_gesture(from, (target, t)).unwrap();
                            if pose.0 != track {
                                break;
                            }
                            let current = &set.poses[set.index(pose)];
                            let paws = furthest(&prior.feet, &current.feet);
                            let body = furthest(&prior.centers, &current.centers);
                            assert!(
                                paws < haste * paw_limit && body < haste * center_limit,
                                "{hz}Hz {from:?} -> {target} at {pose:?}: {paws} {body}"
                            );
                            assert!(t < 1.);
                            prior = current;
                        }
                    }
                }
            }
        }
    }
}
