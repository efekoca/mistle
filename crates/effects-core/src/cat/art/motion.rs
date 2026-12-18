use super::*;
use crate::cat::{CatTiming, State::*};
use std::{collections::BTreeMap, io::Cursor, sync::LazyLock};

const STEP: f64 = 1000. / 30.;
const GROUND: f32 = 0.75;
const SLIP: f32 = 0.75;

static PIXELS: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let bytes = include_bytes!("../../../../../assets/art/Cat-ginger.png");
    let mut reader = png::Decoder::new(Cursor::new(bytes)).read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    assert_eq!(info.color_type, png::ColorType::Rgba);
    pixels
});

// The lower silhouette matters even when the paws are tucked inside the body.
static OUTLINES: LazyLock<Vec<Vec<[f32; 2]>>> = LazyLock::new(|| {
    let pixels = &*PIXELS;
    TILES
        .iter()
        .map(|tile| {
            let [x, y, w, h] = tile.map(|v| v as usize * 3);
            let mut points = Vec::new();
            for i in 0..w {
                let mut column =
                    (0..h).filter(|j| pixels[4 * ((y + j) * ATLAS_SIZE[0] + x + i) + 3] >= 128);
                if let Some(first) = column.next() {
                    let last = column.next_back().unwrap_or(first);
                    for j in [first, last] {
                        points.push([(i as f32 + 0.5) / 3., (j as f32 + 0.5) / 3.]);
                    }
                }
            }
            points
        })
        .collect()
});

fn bottom(p: &Part) -> f32 {
    let [c, s] = p.rotation;
    p.origin[1]
        + OUTLINES[p.tile]
            .iter()
            .map(|[x, y]| s * x + c * y)
            .fold(f32::NEG_INFINITY, f32::max)
}

fn center(p: &Part) -> [f32; 2] {
    let [_, _, w, h] = TILES[p.tile];
    let [c, s] = p.rotation;
    [
        p.origin[0] + (w * c - h * s) / 2.,
        p.origin[1] + (w * s + h * c) / 2.,
    ]
}

#[derive(Default)]
struct Report {
    label: String,
    frame: usize,
    failures: BTreeMap<String, BTreeMap<usize, f32>>,
}

impl Report {
    fn check(&mut self, name: &str, rule: &str, value: f32, limit: f32) {
        if !value.is_finite() || value > limit {
            self.failures
                .entry(format!("{} {name} {rule}", self.label))
                .or_default()
                .entry(self.frame)
                .and_modify(|peak| *peak = peak.max(value))
                .or_insert(value);
        }
    }

    fn finish(self) {
        let listing: String = self
            .failures
            .iter()
            .map(|(label, errors)| {
                let frames: String = errors
                    .iter()
                    .map(|(frame, value)| format!(" {frame}={value:.3}"))
                    .collect();
                format!("{label}{frames}\n")
            })
            .collect();
        assert!(listing.is_empty(), "Motion findings:\n{listing}");
    }
}

fn frame(
    clip: Clip,
    facing: Facing,
    reduced: bool,
    seated: bool,
    stage: Stage,
    ms: f64,
) -> Frame<'static> {
    let mode = reduced as usize;
    let stride = if clip.state == Walk {
        ms * CYCLE / clip.duration[mode] as f64
    } else {
        0.
    };
    Frame {
        state: clip.state,
        stage,
        local_ms: ms,
        facing: if clip.state == Turn && ms >= clip.markers[0].0[mode] as f64 {
            facing.reverse()
        } else {
            facing
        },
        seated_turn: seated,
        travel: stride,
        stride,
        root_scale: 1.,
        glance: 1.,
        x: stride * facing.sign(),
        on_dock: false,
        reduced,
        beat: None,
        next_change_ms: None,
        events: &[],
    }
}

fn airborne(f: &Frame<'_>, clip: Clip) -> bool {
    match f.state {
        Carried | Dangle | Pounce => true,
        Land => f.local_ms < clip.markers[0].0[f.reduced as usize] as f64,
        Startled if !f.reduced => set(f.facing).local(f).unwrap().channels.root[1] < 0.,
        _ => false,
    }
}

static ART: LazyLock<serde_json::Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../../assets/art/cat-parts.json")).unwrap()
});

fn swinging(f: &Frame<'_>, clip: Clip, name: &str) -> bool {
    match (f.state, name) {
        // The hind pair touches down after the fore pair.
        (Land, "hind-near-paw" | "hind-far-paw") => {
            let rear = clip.markers.iter().find(|m| m.1 == Cue::LandHind).unwrap();
            f.local_ms < rear.0[f.reduced as usize] as f64
        }
        // Only the reach and return steps leave the ground. The bow stays planted.
        (Stretch, "fore-near-paw" | "fore-far-paw") => {
            let s = &ART["states"]["stretch"];
            let s = if f.reduced { &s["reduceMotion"] } else { s };
            let [start, end] = [0, 1].map(|i| s["frontPlantMs"][i].as_f64().unwrap());
            if (start..=end).contains(&f.local_ms) {
                return false;
            }
            s["swingMs"][name].as_array().unwrap().iter().any(|span| {
                let [up, down] = [0, 1].map(|i| span[i].as_f64().unwrap());
                up < f.local_ms && f.local_ms < down
            })
        }
        _ => false,
    }
}

// Near and far denote paint depth. Across a view cut, track the same physical
// paw (and attached limb) by screen side, keeping its original stance anchor.
fn previous_part(a: &Pose, b: &Pose, name: &'static str, state: State) -> &'static str {
    if std::ptr::eq(a.body, b.body)
        || !matches!(
            state,
            Turn | StandToSit | SitToStand | SitFront | Carried | LieDown | WakeUp
        )
    {
        return name;
    }
    // The head leads the turn. Depth labels on the limbs and ears change
    // with the torso layout, even when the head has already turned.
    if matches!(state, SitFront | Carried | LieDown | WakeUp)
        && a.part("hips").map(|p| p.tile) == b.part("hips").map(|p| p.tile)
    {
        return name;
    }
    // The broad back is painted by hips in the tuck and by chest in the curl.
    // Match it to the back (and the smaller bib to the fold) only at that cut.
    if matches!(state, LieDown | WakeUp) && matches!(name, "chest" | "hips") {
        let back = |p: &Pose| {
            let tile = p.part("chest")?.tile;
            ART["atlas"]["tileOrder"][tile].as_str()
        };
        if matches!(
            (back(a), back(b)),
            (
                Some("cat-sleep-back"),
                Some("cat-tuck-bib" | "cat-left-tuck-bib")
            ) | (
                Some("cat-tuck-bib" | "cat-left-tuck-bib"),
                Some("cat-sleep-back")
            )
        ) {
            return if name == "chest" { "hips" } else { "chest" };
        }
    }
    let (near, far) = if name.starts_with("fore-") {
        ("fore-near-paw", "fore-far-paw")
    } else if name.starts_with("hind-") {
        ("hind-near-paw", "hind-far-paw")
    } else if name.starts_with("ear-")
        && matches!(state, Turn | SitFront | Carried | LieDown | WakeUp)
    {
        ("ear-near", "ear-far")
    } else {
        return name;
    };
    let order = |p: &Pose| Some(center(p.part(near)?)[0] < center(p.part(far)?)[0]);
    if !matches!((order(a), order(b)), (Some(x), Some(y)) if x != y) {
        return name;
    }
    let other = if name.contains("near") {
        name.replace("near", "far")
    } else {
        name.replace("far", "near")
    };
    NAMES.into_iter().find(|&n| n == other).unwrap()
}

fn stance(f: &Frame<'_>, name: &str) -> Option<f32> {
    let walk = &ART["walk"];
    let walk = if f.reduced {
        &walk["reduceMotion"]
    } else {
        walk
    };
    let [start, end] = [0, 1].map(|i| walk["stance"][name][i].as_f64().unwrap());
    let phase = f.stride / CYCLE * 8.;
    let since = (phase - start).rem_euclid(8.);
    if since > end - start {
        return None;
    }
    let stride = start * CYCLE / 8.;
    let touchdown = sample(&Frame { stride, ..*f }, 0.).unwrap();
    let &(_, pt) = touchdown
        .body
        .contacts
        .iter()
        .find(|(i, _)| NAMES[touchdown.body.paint[*i].0] == name)
        .unwrap();
    Some(
        touchdown.point(name, pt).unwrap()[0] + (f.x - since * CYCLE / 8. * f.facing.sign()) as f32,
    )
}

// Test the actual snow fringe against the fur, independent of foreground flakes.
fn back_contact(pose: &Pose) -> bool {
    let snow = pose.part("snow-back").unwrap();
    let [c, s] = snow.rotation;
    OUTLINES[snow.tile].iter().any(|&[x, y]| {
        let u = snow.origin[0] + c * x - s * y;
        let v = snow.origin[1] + s * x + c * y;
        ["hips", "chest", "hind-near-thigh"]
            .into_iter()
            .any(|name| {
                let Some(p) = pose.part(name) else {
                    return false;
                };
                let [c, s] = p.rotation;
                let dx = u - p.origin[0];
                let dy = v - p.origin[1];
                let [left, top, w, h] = TILES[p.tile];
                let x = c * dx + s * dy;
                let y = c * dy - s * dx;
                if !(0.0..w).contains(&x) || !(0.0..h).contains(&y) {
                    return false;
                }
                let col = ((left + x) * 3.) as usize;
                let row = ((top + y) * 3.) as usize;
                p.opacity >= 0.5 && PIXELS[4 * (row * ATLAS_SIZE[0] + col) + 3] >= 128
            })
    })
}

fn ground(
    report: &mut Report,
    f: &Frame<'_>,
    clip: Clip,
    pose: &Pose,
    last: Option<&Pose>,
    feet: &mut [Option<f32>; PARTS],
) {
    if airborne(f, clip) {
        feet.fill(None);
        return;
    }
    if matches!(f.state, Loaf | LieDown | WakeUp) && !back_contact(pose) {
        report.check("snow-back", "detached", 1., 0.);
    }
    let mut lowest = f32::NEG_INFINITY;
    for (&(id, _), p) in pose.body.paint.iter().zip(pose.parts()) {
        if p.opacity < 0.5 || SNOW.contains(&id) {
            continue;
        }
        let y = bottom(p);
        report.check(NAMES[id], "burial", y, GROUND);
        if !NAMES[id].starts_with("tail") {
            lowest = lowest.max(y);
        }
    }
    report.check("body", "float", -lowest, GROUND);
    if matches!(f.state, Stand | Land) {
        report.check(
            "body",
            "missing-paws",
            4. - pose.contacts().count() as f32,
            0.,
        );
    }
    let previous = *feet;
    feet.fill(None);
    for &(i, point) in pose.body.contacts {
        let id = pose.body.paint[i].0;
        let name = NAMES[id];
        if pose.parts[i].opacity < 0.5 {
            continue;
        }
        let [x, y] = pose.point(name, point).unwrap();
        report.check(name, "sole-depth", y, GROUND);
        let touchdown = if f.state == Walk {
            stance(f, name)
        } else {
            None
        };
        let braced = name == "fore-near-paw"
            && matches!(
                f.state,
                Sit | SitToStand | StandToSit | Yawn | Petted | Shake
            );
        if braced
            || (matches!(f.state, Stand | Stretch | Land) && !swinging(f, clip, name))
            || touchdown.is_some()
        {
            report.check(
                name,
                "sole-gap",
                -y,
                if f.state == Walk { 0.5 } else { GROUND },
            );
        }
        if y.abs() <= GROUND && (f.state != Walk || touchdown.is_some()) {
            let x = x + f.x as f32;
            let prev = last.map_or(name, |p| previous_part(p, pose, name, f.state));
            let prev_id = NAMES.iter().position(|&n| n == prev).unwrap();
            let anchor = touchdown.or(previous[prev_id]).unwrap_or(x);
            feet[id] = Some(anchor);
            report.check(name, "slip", (x - anchor).abs(), SLIP);
        }
    }
}

fn speed(state: State, name: &str) -> (f32, f32) {
    match state {
        // Ballistic travel, recoil, the batting foreleg and the head oscillation have short impulses.
        Pounce => (9., 45.),
        Startled => (6., 35.),
        Bat if name.starts_with("fore-near") => (10., 55.),
        Shake
            if matches!(
                name,
                "head" | "neck" | "face" | "bell" | "ear-near" | "ear-far" | "snow"
            ) =>
        {
            (7., 45.)
        }
        _ => (4.25, 25.),
    }
}

// Yaw in drawing steps from the front. A bridge has two adjacent samples.
const YAW: [&str; 17] = [
    "left90", "left78", "left67", "left56", "left45", "left33", "left22", "left11", "front",
    "right11", "right22", "right33", "right45", "right56", "right67", "right78", "right90",
];

fn angles(tags: &[&str]) -> Option<u32> {
    let index = |tag: &str| YAW.iter().position(|&v| v == tag);
    match tags {
        ["prone" | "supine"] => Some(0),
        [a] => Some(1 << index(a)?),
        [a, b] if index(a)?.abs_diff(index(b)?) == 1 => Some(1 << index(a)? | 1 << index(b)?),
        _ => None,
    }
}

// Only these small, separately articulated details have no fixed torso yaw.
// Ears still have a handed silhouette. The other details are bilateral.
const FREE: &[&str] = &[
    "cat-ear-far",
    "cat-ear-near",
    "cat-left-ear-far",
    "cat-left-ear-near",
    "cat-fore-far-paw",
    "cat-fore-near-paw",
    "cat-bell",
    "cat-snow-back",
    "cat-snow",
    "cat-flake-2",
    "cat-flake-3",
    "cat-flake-4",
    "cat-flake-5",
];

// These drawings have the same projection from the other side at the SAME
// angle. Unlike FREE, they cannot move along the angular scale.
const BILATERAL: &[&str] = &[
    "cat-hind-far-hip",
    "cat-hind-far-shin",
    "cat-fore-far-shoulder",
    "cat-fore-far-upper",
    "cat-fore-far-fore",
    "cat-hind-near-hip",
    "cat-fore-near-shoulder",
    "cat-hind-near-shin",
    "cat-fore-near-upper",
    "cat-fore-near-fore",
    "cat-sit-chest",
    "cat-sit-neck",
    "cat-sit-collar",
    "cat-sit-hind-near-shin",
    "cat-sit-fore-near-upper",
    "cat-sit-fore-near-fore",
    "cat-sit-fore-far-upper",
    "cat-sit-fore-far-fore",
    "cat-stride",
    "cat-shadow-stride",
    "cat-sit-shoulder",
    "cat-sit-elbow",
    "cat-sit-arm",
    "cat-sit-wrist",
    "cat-sit-ankle",
    "cat-sit-cuff",
    "cat-sit-far-wrist",
];

static VIEW_SETS: LazyLock<Vec<u32>> = LazyLock::new(|| {
    let atlas = &ART["atlas"];
    assert_eq!(atlas["viewSets"].as_object().unwrap().len(), TILES.len());
    atlas["tileOrder"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| {
            let id = id.as_str().unwrap();
            let tags: Vec<_> = atlas["viewSets"][id]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap())
                .collect();
            let mask = angles(&tags).unwrap_or_else(|| panic!("invalid views for {id}: {tags:?}"));
            if FREE.contains(&id) {
                match id {
                    "cat-ear-near" | "cat-ear-far" => 0x1ff00,
                    "cat-left-ear-near" | "cat-left-ear-far" => 0x001ff,
                    _ => 0x1ffff,
                }
            } else if BILATERAL.contains(&id) {
                mask | (mask.reverse_bits() >> (32 - YAW.len()))
            } else {
                mask
            }
        })
        .collect()
});

#[test]
fn views_are_fixed_angles_or_two_adjacent_samples() {
    assert_eq!(VIEW_SETS.len(), TILES.len());
    assert!(angles(&["front", "left11"]).is_some());
    for tags in [
        &[][..],
        &["right84"],
        &["turn-right-01"],
        &["sit-12"],
        &["shared45"],
        &["right90", "right67"],
        &["left45", "right45"],
        &["front", "front"],
        &["front", "left11", "left22"],
        &["prone", "supine"],
    ] {
        assert_eq!(angles(tags), None, "{tags:?}");
    }
}

fn adjacent(mask: u32) -> u32 {
    mask | mask << 1 | mask >> 1
}

fn consistent_view(pose: &Pose) -> bool {
    // A step (~11 degrees) allows the head to lead. Limit the entire bend to
    // two steps so a chain of small local turns cannot join front to profile.
    // Carry reachable angles forward, so a bridge must make ONE consistent
    // choice for both neighbours. An absent neck is represented by the collar.
    (0..YAW.len() - 2).any(|i| {
        let window = 0b111 << i;
        let mut chain = [window; 7];
        let mut present = [false; 7];
        for (&(id, _), part) in pose.body.paint.iter().zip(pose.parts()) {
            if part.opacity <= 0. {
                continue;
            }
            let name = NAMES[id];
            let views = VIEW_SETS[part.tile] & window;
            let (joint, attachment) = match name {
                "head" | "face" | "ear-near" | "ear-far" | "snow" => (0, false),
                "neck" | "collar" | "bell" => (1, false),
                "chest" => (2, false),
                "hips" | "snow-back" => (3, false),
                "tail-1" => (4, false),
                "tail-2" => (5, false),
                "tail-3" => (6, false),
                name if name.starts_with("fore-") => (2, true),
                name if name.starts_with("hind-") || name == "haunch" => (3, true),
                _ => panic!("unclassified part {name}"),
            };
            present[joint] = true;
            chain[joint] &= if attachment { adjacent(views) } else { views };
        }
        let mut reachable = window;
        for (views, visible) in chain.into_iter().zip(present) {
            if visible {
                reachable = adjacent(reachable) & views;
            }
        }
        reachable != 0
    })
}

#[test]
fn bilateral_drawings_are_shared_by_both_facings_of_the_same_layout() {
    let order = ART["atlas"]["tileOrder"].as_array().unwrap();
    let left = set(Facing::Left).bodies;
    let right = set(Facing::Right).bodies;
    for &id in BILATERAL {
        let tile = order.iter().position(|v| v == id).unwrap();
        assert!(!FREE.contains(&id));
        // Small shoulder and hip caps trade joints in the opposite profile.
        let uses = |body: &Body| body.paint.iter().any(|&(_, t)| t == tile);
        assert!(
            left.iter().zip(right).any(|(l, r)| uses(l) && uses(r)),
            "{id}"
        );
    }
}

#[test]
fn turning_legs_and_tail_must_follow_the_body() {
    let clip = *CatTiming::default().clip(Turn);
    let at = |ms| {
        sample(
            &frame(clip, Facing::Right, false, false, Stage::Clip, ms),
            1.,
        )
        .unwrap()
    };
    let profile = at(0.);
    let front = at(500.);
    let quarter = at(400.);
    for (pose, foreign, name) in [
        (front, profile, "fore-near-fore"),
        (front, quarter, "hind-far-thigh"),
        (quarter, profile, "tail-2"),
        (profile, quarter, "chest"),
    ] {
        assert!(consistent_view(&pose));
        let mut mixed = pose;
        mixed.parts[mixed.position(name).unwrap()].tile = foreign.part(name).unwrap().tile;
        assert!(!consistent_view(&mixed), "{name}");
    }
}

fn checks_view(f: &Frame<'_>) -> bool {
    matches!(f.state, Stand | Sit | StandToSit | SitToStand) || (f.state == Turn && !f.seated_turn)
}

#[test]
fn resting_views_accept_their_expressions_and_reject_a_foreign_head() {
    let timing = CatTiming::default();
    for facing in [Facing::Left, Facing::Right] {
        for reduced in [false, true] {
            let rest = |state| {
                let f = frame(*timing.clip(state), facing, reduced, false, Stage::Hold, 0.);
                sample(&f, 1.).unwrap()
            };
            for (state, other) in [(Stand, Sit), (Sit, Stand)] {
                let mut pose = rest(state);
                assert!(consistent_view(&pose));
                for &(face, _, _) in pose.body.faces {
                    assert!(pose.expression(face));
                    assert!(consistent_view(&pose), "{state:?} {}", FACES[face]);
                }
                let head = pose.position("head").unwrap();
                pose.parts[head].tile = rest(other).part("head").unwrap().tile;
                assert!(!consistent_view(&pose));
                pose.parts[head].opacity = 0.;
                assert!(consistent_view(&pose));
            }
        }
    }
}

fn compare(report: &mut Report, a: &Pose, b: &Pose, dx: f32, state: Option<State>) {
    for name in NAMES {
        let visible = |p: &&Part| p.opacity > 0.;
        let old = a
            .part(state.map_or(name, |s| previous_part(a, b, name, s)))
            .filter(visible);
        let new = b.part(name).filter(visible);
        let (Some(u), Some(v)) = (old, new) else {
            if state.is_none() && old.is_some() != new.is_some() {
                report.check(name, "visibility", 1., 0.);
            }
            continue;
        };
        let [x, y] = center(u);
        let [s, t] = center(v);
        let [c1, s1] = u.rotation;
        let [c2, s2] = v.rotation;
        let angle = (s1 * c2 - s2 * c1)
            .atan2(c1 * c2 + s1 * s2)
            .to_degrees()
            .abs();
        let (distance, degrees) = state.map_or((0.05, 0.1), |s| speed(s, name));
        report.check(name, "pt", (x - s - dx).hypot(y - t), distance);
        report.check(name, "deg", angle, degrees);
        if state.is_none() && u.tile != v.tile {
            report.check(name, "tile", v.tile as f32 + 1., 0.);
        }
    }
}

fn trace(report: &mut Report, clip: Clip, start: Frame<'static>, duration: Ms) {
    let mut previous: Option<(Pose, f64)> = None;
    let mut feet = [None; PARTS];
    let mut layout_frames = 1;
    for i in 0..=(duration * 30).div_ceil(1000) {
        report.frame = i as usize;
        let ms = (i as f64 * STEP).min(duration as f64);
        let f = frame(
            clip,
            start.facing,
            start.reduced,
            start.seated_turn,
            start.stage,
            ms,
        );
        let pose = sample(&f, 1.).unwrap();
        if checks_view(&f) && !consistent_view(&pose) {
            report.check("view", "mixed", 1., 0.);
        }
        ground(
            report,
            &f,
            clip,
            &pose,
            previous.as_ref().map(|p| &p.0),
            &mut feet,
        );
        if let Some((last, x)) = previous {
            if matches!(f.state, StandToSit | SitToStand) || (f.state == Turn && !f.seated_turn) {
                layout_frames = if std::ptr::eq(last.body, pose.body) {
                    layout_frames + 1
                } else {
                    1
                };
                report.check("body", "held-frames", layout_frames as f32, 3.);
            }
            compare(report, &last, &pose, (f.x - x) as f32, Some(f.state));
        }
        previous = Some((pose, f.x));
    }
    // Two changes can fit between display samples. Bound each actual cut too.
    let Some(animation) = set(start.facing).animation(&start) else {
        return;
    };
    let mode = start.reduced as usize;
    let keys = match start.stage {
        Stage::Clip => animation.entry[mode],
        Stage::Exit => animation.exit[mode],
        _ => return,
    };
    let cuts = keys
        .iter()
        .filter(|k| k.ms > 0. && k.changes.iter().any(|c| matches!(c, Change::Body(_))))
        .map(|k| f64::from(k.ms));
    let swap = (clip.state == Turn).then(|| clip.markers[0].0[mode] as f64);
    for ms in cuts.chain(swap) {
        let [a, b] = [ms - 1., ms].map(|at| {
            let f = frame(
                clip,
                start.facing,
                start.reduced,
                start.seated_turn,
                start.stage,
                at,
            );
            sample(&f, 1.).unwrap()
        });
        report.frame = (ms / STEP).ceil() as usize;
        if checks_view(&start) && (!consistent_view(&a) || !consistent_view(&b)) {
            report.check("view", "mixed", 1., 0.);
        }
        compare(report, &a, &b, 0., Some(clip.state));
    }
}

fn boundary(
    report: &mut Report,
    before: Clip,
    after: Clip,
    facing: Facing,
    reduced: bool,
    seated: bool,
) {
    let mode = reduced as usize;
    // These two zero-length tracks describe the approach pose only. The
    // scheduler plays the declared bat fallback from crouch in reduced mode.
    // Check its actual exit against sit, including part visibility and tiles.
    let before = if reduced && after.state == Sit && matches!(before.state, Pounce | Hug) {
        let id = if before.state == Pounce {
            "pounce"
        } else {
            "hug"
        };
        let fallback = &ART["states"][id]["reduceMotion"];
        assert_eq!(fallback["disabled"], true);
        assert_eq!(before.duration[1], 0);
        assert_eq!(fallback["fallbackState"], "bat");
        *CatTiming::default().clip(Bat)
    } else {
        before
    };
    let mut stage = Stage::Clip;
    let mut end = before.duration[mode];
    let mut dx = 0.;
    match (before.state, after.state) {
        (Pounce | Hug, _) if reduced => {}
        (Pounce, Hug) => {
            end = before
                .markers
                .iter()
                .find(|m| m.1 == Cue::HugBranch)
                .unwrap()
                .0[mode];
            dx = BRANCH_DX;
        }
        (Pounce, _) => dx = JUMP,
        (Startled, _) if !reduced => dx = STARTLE_DX,
        (Crouch, Bat) => end = CROUCH_HOLD[mode],
        (SitFront | Crouch | Loaf | Petted, Sit) | (Petted, Loaf) => {
            stage = Stage::Exit;
            end = before.exit[mode];
        }
        _ => {}
    }
    let a = frame(before, facing, reduced, seated, stage, end as f64);
    let b = frame(after, a.facing, reduced, seated, Stage::Clip, 0.);
    let left = sample(&a, 0.).unwrap();
    // An interruptible entry starts with the last presented pose, not the destination's base tile.
    let mut player = Player::default();
    player.sample(&a, 0.).unwrap();
    let right = player.sample(&b, 0.).unwrap();
    report.frame = (end * 30).div_ceil(1000) as usize;
    compare(report, &left, &right, (dx * facing.sign()) as f32, None);
}

// Smooth clips change the drawn cat by a similar amount on every display
// frame, as the walk does: no frame jumps and no frame stalls mid-motion.
const SMOOTH: &[State] = &[Walk, Turn, StandToSit, SitToStand];
const SPIKE: f32 = 1.6;
const STALL: f32 = 0.15;

// Composite the fur in anchor space on a half-point grid.
fn render(pose: &Pose) -> Vec<[f32; 4]> {
    const SIDE: usize = 256;
    let world = |i: usize| (i as f32 + 0.5 - SIDE as f32 / 2.) * 0.5;
    let mut out = vec![[0.; 4]; SIDE * SIDE];
    for (p, snow) in pose.layers() {
        if snow || p.opacity <= 0. {
            continue;
        }
        let [left, top, w, h] = TILES[p.tile];
        let [c, s] = p.rotation;
        let [x, y] = center(&p);
        let reach = 2. * w.hypot(h);
        let span = |m: f32| {
            let mid = 2. * m + SIDE as f32 / 2.;
            (mid - reach).max(0.) as usize..((mid + reach) as usize).min(SIDE)
        };
        for j in span(y) {
            for i in span(x) {
                let dx = world(i) - p.origin[0];
                let dy = world(j) - p.origin[1];
                let u = c * dx + s * dy;
                let v = c * dy - s * dx;
                if !(0.0..w).contains(&u) || !(0.0..h).contains(&v) {
                    continue;
                }
                let k =
                    4 * (((top + v) * 3.) as usize * ATLAS_SIZE[0] + ((left + u) * 3.) as usize);
                let a = f32::from(PIXELS[k + 3]) / 255. * p.opacity;
                let d = &mut out[j * SIDE + i];
                for ch in 0..3 {
                    d[ch] = f32::from(PIXELS[k + ch]) / 255. * a + d[ch] * (1. - a);
                }
                d[3] = a + d[3] * (1. - a);
            }
        }
    }
    out
}

// Colour change per pixel of fur, in percent.
fn change(a: &[[f32; 4]], b: &[[f32; 4]]) -> f32 {
    let (mut diff, mut area) = (0., 0.);
    for (l, r) in a.iter().zip(b) {
        area += (l[3] + r[3]) / 2.;
        diff += (0..4).map(|c| (l[c] - r[c]).abs()).sum::<f32>();
    }
    100. * diff / area
}

fn smoothness(report: &mut Report, clip: Clip, facing: Facing, reduced: bool, hz: u32) {
    let duration = clip.duration[reduced as usize] as f64;
    let step = 1000. / f64::from(hz);
    let images: Vec<_> = (0..=(duration / step).ceil() as usize)
        .map(|i| {
            let ms = (i as f64 * step).min(duration);
            let f = frame(clip, facing, reduced, false, Stage::Clip, ms);
            render(&sample(&f, 1.).unwrap())
        })
        .collect();
    let changes: Vec<f32> = images.windows(2).map(|w| change(&w[0], &w[1])).collect();
    let peak = changes.iter().copied().fold(0., f32::max);
    let moving = |i: &usize| changes[*i] > STALL * peak;
    let first = (0..changes.len()).find(moving).unwrap();
    let last = (0..changes.len()).rfind(moving).unwrap();
    let mut sorted = changes[first..=last].to_vec();
    sorted.sort_by(f32::total_cmp);
    let median = sorted[sorted.len() / 2];
    for (i, &c) in changes.iter().enumerate().take(last + 1).skip(first) {
        report.frame = i + 1;
        report.check("jump", &format!("{hz}Hz"), c / median, SPIKE);
        report.check(
            "stall",
            &format!("{hz}Hz"),
            STALL * median / c.max(f32::EPSILON),
            1.,
        );
    }
}

#[test]
fn contact_speed_and_every_allowed_join_at_30_hz() {
    let t = CatTiming::default();
    let mut report = Report::default();
    for facing in [Facing::Left, Facing::Right] {
        for reduced in [false, true] {
            let mode = reduced as usize;
            let motion = if reduced { "reduced" } else { "normal" };
            for clip in t.clips {
                for seated in [false, true] {
                    let clip = clip.for_posture(seated);
                    let suffix = if seated { "-seated" } else { "" };
                    if !seated || clip.state == Turn {
                        let hold = match clip.state {
                            Stand => BREATH_CYCLE[mode].0 as Ms,
                            Petted => t.pet_sway,
                            _ => 0,
                        };
                        for (stage, duration) in [
                            (Stage::Clip, clip.duration[mode]),
                            (Stage::Hold, hold),
                            (Stage::Exit, clip.exit[mode]),
                        ] {
                            if duration == 0 && stage != Stage::Clip {
                                continue;
                            }
                            report.label =
                                format!("{facing:?} {motion} {:?}{suffix} {stage:?}", clip.state);
                            trace(
                                &mut report,
                                clip,
                                frame(clip, facing, reduced, seated, stage, 0.),
                                duration,
                            );
                        }
                    }
                    for &from in clip.from {
                        let posture = match (from, clip.state) {
                            (Turn, Sit) | (Sit, Turn) => Some(true),
                            (Turn, Stand) | (Stand, Turn) => Some(false),
                            (Turn, _) => None,
                            _ => Some(false),
                        };
                        if posture.is_some_and(|p| p != seated) {
                            continue;
                        }
                        report.label = format!(
                            "{facing:?} {motion} {from:?}->{:?}{suffix} Join",
                            clip.state
                        );
                        boundary(
                            &mut report,
                            t.clip(from).for_posture(seated),
                            clip,
                            facing,
                            reduced,
                            seated,
                        );
                    }
                }
            }
        }
    }
    for facing in [Facing::Left, Facing::Right] {
        for reduced in [false, true] {
            for &state in SMOOTH {
                let motion = if reduced { "reduced" } else { "normal" };
                report.label = format!("{facing:?} {motion} {state:?} smooth");
                for hz in [30, 15] {
                    smoothness(&mut report, *t.clip(state), facing, reduced, hz);
                }
            }
        }
    }
    report.finish();
}

mod continuity;
