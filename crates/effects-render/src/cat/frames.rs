//! The poses of the 3D rig. The live schedule, not a video clock, selects one. Each holds its own support and hit
//! data, so that nothing has to look at the picture.
use super::model::{Mesh, Model, Posed, floats, inflate, take, uint};
use super::*;
use effects_core::{
    cat::{BOUND_MS, BURST_MS, Beat, Cue, STROKE_MS, bolt_phase, rouse},
    objects::{Outline, PICTURE},
};
use std::{
    collections::BTreeMap,
    ops::{Deref, Range},
    sync::LazyLock,
};

mod breath;
pub(super) mod codec;
pub(super) mod fall;
#[cfg(test)]
mod inspect;
mod life;
#[cfg(test)]
mod soak;

static TIMING: LazyLock<CatTiming> = LazyLock::new(CatTiming::desktop);
pub(super) const WIDTH: usize = 224;
pub(super) const HEIGHT: usize = 144;
pub(super) const BASE: f32 = 55.;
/// The cover of snow: when each grain of it arrives, in two pixels for each point.
const BYTES: usize = WIDTH * HEIGHT * 4;
/// Numbers that each frame holds besides its movement.
const METADATA: usize = 37;
pub(super) const TRACKS: &[&str] = &[
    "rest",
    "front",
    "pet",
    "loaf",
    "curl",
    "sleep",
    "dream",
    "wake",
    "yawn",
    "quietYawn",
    "shake",
    "rise",
    "stand",
    "stretch",
    "start",
    "walk",
    "stop",
    "sit",
    "turn",
    "turnOut",
    "sitTurn",
    "sitTurnOut",
    "lift",
    "hang",
    "hangHalf",
    "hangShut",
    "lower",
    "fallHang",
    "fallLift",
    "absorb",
    "softLand",
    "scoop",
    "extend",
    "cushion",
    "land",
    "stalk",
    "standStalk",
    "ready",
    "spring",
    "miss",
    "swat",
    "lowSwat",
    "cradle",
    "follow",
    "unclasp",
    "flinch",
    "quietFlinch",
    "flake",
    "flakeLift",
    "blink",
    "slowBlink",
    "twitch",
    "swish",
    "lookLeft",
    "lookRight",
    "sitSigh",
    "frontBlink",
    "frontSlow",
    "frontTwitch",
    "frontSwish",
    "frontLeft",
    "frontRight",
    "loafBlink",
    "loafSlow",
    "loafTwitch",
    "loafSigh",
    "sleepSigh",
    "tailTip",
    "stalkTwitch",
    "frontRest",
    "loafRest",
    "standRest",
    "petLean",
    "quietSwish",
    "quietFront",
    "quietSigh",
    "quietLoaf",
    "quietSleep",
    "plantStart",
    "plantWalk",
    "plantStop",
    "wash",
    "scratch",
    "preen",
    "watch",
    "reachWalk",
    "reachStep",
    "reachBody",
    "reachTurn",
    "reachPivot",
    "reachRest",
    "reachLife",
    "brace",
    "reachWall",
    "reachDash",
    "alarm",
    "alarmStand",
    "spin",
    "spinOut",
    "bolt",
    "dash",
    "leap",
    "climb",
    "settleOut",
    "settleIn",
    "clingOut",
    "clingIn",
    "passIn",
    "passOut",
    "slideOut",
    "slideIn",
    "alight",
    "alightOut",
    "slideIn45",
    "slideIn62",
    "slideIn79",
    "slideOut86",
    "shove",
    "shoveNear",
    "shy",
    "peer",
    "settle",
    "hop",
    "hopOut",
    "jolt",
    "perk",
    "burst",
    "rub",
    "purr",
    "purrAsleep",
];

/// Tracks in which all four paws can be off the ground.
fn running(id: &str) -> bool {
    matches!(
        id,
        "spin" | "spinOut" | "bolt" | "burst" | "dash" | "leap" | "shy" | "hop" | "hopOut"
    ) || upright(id)
}

/// Tracks up on an edge and off it again.
fn upright(id: &str) -> bool {
    matches!(
        id,
        "climb"
            | "settleOut"
            | "settleIn"
            | "clingOut"
            | "clingIn"
            | "passIn"
            | "passOut"
            | "slideOut"
            | "slideIn"
            | "alight"
            | "alightOut"
            | "slideIn45"
            | "slideIn62"
            | "slideIn79"
            | "slideOut86"
    )
}

struct Capture {
    phase: f64,
    feet: [[f32; 2]; 4],
    weights: [f32; 4],
    centers: [[f32; 2]; 3],
    fit: [f32; 3],
    shift: f32,
    travel: f32,
    socket: [f32; 2],
    /// Fur next to the floor: its left and right in pixels, and how high it ends in points.
    crest: [[f32; 3]; 4],
    /// Where the runs of its solid points begin.
    solid: usize,
    reference: usize,
    stream: Range<usize>,
}

impl Capture {
    /// The head, chest and hips for where their centers are drawn.
    fn parts(&self, centers: [[f32; 2]; 3]) -> [Part; 3] {
        std::array::from_fn(|i| Part {
            center: centers[i].map(f64::from),
            axes: [[12., 9.], [7., 7.], [8., 7.]][i].map(|r| r * f64::from(self.fit[i])),
        })
    }

    /// Where the pose turns, seen from its anchor.
    fn chest(&self, sign: f32) -> [f32; 2] {
        let [x, y] = self.centers[1];
        [(x - self.shift) * sign, y]
    }

    /// What a jump moves along its path: the chest on the way up, the whole body on the way down.
    fn middle(&self, sign: f32, state: State) -> [f32; 2] {
        let [x, y] = self.chest(sign);
        if state != State::Alight {
            return [x, y];
        }
        let [_, chest, hips] = self.centers;
        [
            x + 0.5 * sign * (hips[0] - chest[0]),
            y + 0.5 * (hips[1] - chest[1]),
        ]
    }
}

/// The whole cat, either read into memory or mapped by the platform.
pub type Bytes = Box<dyn Deref<Target = [u8]> + Send>;

pub struct FrameSet {
    pub(super) source: Option<&'static Captures>,
    bytes: Bytes,
    tracks: BTreeMap<&'static str, Range<usize>>,
    poses: Vec<Capture>,
    /// For each row of points the number of edges, then where the solid runs begin and end.
    solid: Vec<u8>,
    /// Where the fur begins and ends on each row of pixels.
    edges: Vec<u8>,
    pub(super) model: Model,
    /// Until the platform has it on the GPU.
    pub(super) mesh: Option<Mesh>,
    decoder: codec::Decoder,
    snow: Vec<u8>,
    current: Option<usize>,
    motion: Motion,
}

impl FrameSet {
    pub(super) const MAX_BYTES: usize = 32 << 20;
    pub(super) const MIN_BYTES: usize = 4 << 10;
    /// The cover of snow in pixels.
    pub const SIZE: [usize; 2] = [WIDTH, HEIGHT];
    pub const SIGNATURE: &[u8; 8] = b"MCAT3D21";

    pub fn parse(bytes: impl Deref<Target = [u8]> + Send + 'static, coat: CatCoat) -> Option<Self> {
        Self::open(Box::new(bytes), coat)
    }

    /// Each seek needs at most one independent cover of snow and one delta, even when playing backwards.
    pub(super) fn open(bytes: Bytes, coat: CatCoat) -> Option<Self> {
        if !(Self::MIN_BYTES..=Self::MAX_BYTES).contains(&bytes.len()) {
            return None;
        }
        let mut input = bytes.strip_prefix(Self::SIGNATURE)?;
        let list = inflate(&mut input, TRACKS.len() * 16)?;
        let mut tracks = BTreeMap::new();
        let mut frames = 0;
        for (&name, mut entry) in TRACKS.iter().zip(list.chunks_exact(16)) {
            let label = take(&mut entry, 12)?;
            let count = uint(&mut entry)?;
            if !label.starts_with(name.as_bytes())
                || label[name.len()..].iter().any(|&b| b != 0)
                || !(1..=512).contains(&count)
            {
                return None;
            }
            tracks.insert(name, frames..frames + count);
            frames += count;
        }
        let metadata = inflate(&mut input, frames * METADATA * 4)?;
        let solid = inflate(&mut input, frames * PICTURE[1] * (PICTURE[0] + 2))?;
        let edges = inflate(&mut input, frames * HEIGHT * 2)?;
        let ordered = |pair: &[u8]| pair[0] <= pair[1] && usize::from(pair[1]) <= WIDTH;
        if tracks.len() != TRACKS.len()
            || metadata.len() != frames * METADATA * 4
            || edges.len() != frames * HEIGHT * 2
            || !edges.chunks_exact(2).all(ordered)
        {
            return None;
        }
        let track = |id: &str| tracks.get(id).cloned().unwrap_or_default();
        let lengths = TRACKS.iter().map(|&id| track(id).len());
        let (model, mesh) = Model::read(&mut input, coat, frames, track, lengths)?;

        let sizes = inflate(&mut input, frames * 4)?;
        let mut sizes = sizes.as_slice();
        let mut metadata = metadata.as_slice();
        let mut runs = solid.as_slice();
        let mut poses: Vec<Capture> = Vec::with_capacity(frames);
        for &name in TRACKS {
            let range = track(name);
            for index in 0..range.len() {
                let m: [f32; METADATA] = floats(&mut metadata)?;
                let (body, crest) = m.split_at(25);
                let weights: [f32; 4] = m[8..12].try_into().ok()?;
                let fit: [f32; 3] = m[18..21].try_into().ok()?;
                let load: f32 = weights.iter().sum();
                let floating = load <= 1e-5 && (fall::airborne(name) || running(name));
                let standing = (load - 1.).abs() <= 1e-5 && !fall::airborne(name);
                if body.iter().any(|v| v.abs() > 64.)
                    || crest.iter().any(|v| !(0. ..=WIDTH as f32).contains(v))
                    || weights.iter().any(|&v| v < 0.)
                    || !(floating || standing)
                    || fit.iter().any(|v| !(0.5..=1.).contains(v))
                    || !(0. ..=9.).contains(&m[21])
                    || !(0. ..=1.).contains(&m[22])
                {
                    return None;
                }
                let first = solid.len() - runs.len();
                for _ in 0..PICTURE[1] {
                    let count = usize::from(take(&mut runs, 1)?[0]);
                    let ends = take(&mut runs, count)?;
                    if count % 2 != 0
                        || !ends.is_sorted()
                        || ends.last().is_some_and(|&x| usize::from(x) > PICTURE[0])
                    {
                        return None;
                    }
                }
                let size = uint(&mut sizes)?;
                if !(codec::MIN_STREAM..=BYTES).contains(&size) {
                    return None;
                }
                let start = bytes.len() - input.len();
                // The reference byte addresses the current block of 256 frames.
                let reference = index / 256 * 256 + usize::from(take(&mut input, size)?[0]);
                if reference >= range.len() {
                    return None;
                }
                poses.push(Capture {
                    phase: index as f64 / (range.len() - 1).max(1) as f64,
                    feet: std::array::from_fn(|i| [m[2 * i], m[2 * i + 1]]),
                    weights,
                    centers: std::array::from_fn(|i| [m[12 + 2 * i], m[13 + 2 * i]]),
                    fit,
                    shift: m[21],
                    travel: m[22],
                    socket: [m[23], m[24]],
                    crest: std::array::from_fn(|i| std::array::from_fn(|k| crest[3 * i + k])),
                    solid: first,
                    reference: range.start + reference,
                    stream: start..start + size,
                });
            }
            // A group may refer forward to its middle frame, but chains
            // and cycles would invalidate the constant-time seek bound.
            for pose in &poses[range] {
                if poses[pose.reference].reference != pose.reference {
                    return None;
                }
            }
        }
        if !(input.is_empty() && sizes.is_empty() && runs.is_empty()) {
            return None;
        }
        Some(Self {
            source: None,
            bytes,
            tracks,
            poses,
            solid,
            edges,
            model,
            mesh: Some(mesh),
            decoder: codec::Decoder::new(),
            snow: vec![0; BYTES],
            current: None,
            motion: Motion::default(),
        })
    }

    /// Works out the picture of a pose that nothing plays. Tells how far its middle is from her anchor.
    #[cfg(feature = "test-support")]
    pub fn still(&self, pose: (&'static str, f64), density: f32, out: &mut Posed) -> f32 {
        let index = self.index(pose);
        self.model
            .pose(index, density, false, pose.0 == "cradle", out);
        self.poses[index].shift
    }

    /// Where her fur begins and ends there, on each row of a picture with two pixels for each point.
    #[cfg(feature = "test-support")]
    pub fn outline(&self, pose: (&'static str, f64)) -> impl Iterator<Item = [usize; 2]> {
        let ends = &self.edges[self.index(pose) * HEIGHT * 2..][..HEIGHT * 2];
        ends.chunks_exact(2).map(|p| [p[0], p[1]].map(usize::from))
    }

    #[cfg(feature = "test-support")]
    pub fn tracks(&self) -> impl Iterator<Item = (&'static str, usize)> {
        TRACKS.iter().map(|&id| (id, self.tracks[id].len()))
    }

    #[cfg(feature = "test-support")]
    pub fn mesh(&self) -> Option<&Mesh> {
        self.mesh.as_ref()
    }

    // The painted pose already contains the weight shift. Over a drift,
    // applying the instantaneous load again to the entire rigid image
    // would lift the head by half the height of the drift in one frame.
    // Move four ground probes between the two support footprints instead.
    // Sort in ground order so a crossing leg cannot drag a probe back.
    fn support(&self, (track, t): Pose) -> Option<([f32; 4], [f32; 4])> {
        let (from, to, t) = match track {
            "shy" => {
                let range = &self.tracks[track];
                (
                    &self.poses[range.start],
                    &self.poses[range.end - 1],
                    (t * 2600. - 130.) / 290.,
                )
            }
            "bolt" => {
                let alarm = &self.tracks["alarm"];
                (
                    &self.poses[alarm.end - 1],
                    &self.poses[self.tracks["stand"].start],
                    t,
                )
            }
            "spin" | "spinOut" | "hop" => {
                let coil = if track == "hop" { "peer" } else { "alarm" };
                let coil = &self.poses[self.tracks[coil].end - 1];
                return Some((coil.feet.map(|p| p[0] - coil.shift), coil.weights));
            }
            _ if fall::airborne(track)
                || running(track)
                || matches!(
                    track,
                    "absorb" | "softLand" | "fallHang" | "fallLift" | "lower" | "extend"
                ) =>
            {
                // Sample the final footprint for the entire descent. The
                // shader blends into it as gravity brings the paws down.
                let stand = &self.poses[self.tracks["stand"].start];
                return Some((stand.feet.map(|p| p[0]), stand.weights));
            }
            "wash" | "scratch" | "preen" | "watch" | "shove" | "shoveNear" => {
                // Lifting a forepaw (wash) or hind paw (scratch) shifts the
                // captured contact weights without moving the grounded seat.
                // Keep the stationary sitting footprint so snow drifts never
                // bounce the body mid-gesture.
                let rest = &self.poses[self.tracks["rest"].start];
                return Some((rest.feet.map(|p| p[0] - rest.shift), rest.weights));
            }
            "plantStart" | "plantWalk" | "plantStop" => {
                // A foot in the air must not raise the body before landing.
                // Use the actual last stride, including unequal loads, across
                // a second interruption (e.g. a pickup and immediate drop).
                let i = self.index((track, t)) - self.tracks[track].start;
                let u = (i % PLANT_SAMPLES + 1) as f64 / (PLANT_SAMPLES + 1) as f64;
                (
                    &self.poses[self.index(self.motion.last_stride?)],
                    &self.poses[self.tracks["stand"].start],
                    u,
                )
            }
            "front" | "turn" | "turnOut" | "sitTurn" | "sitTurnOut" | "rise" | "sit"
            | "stretch" | "loaf" | "curl" | "wake" | "dream" | "scoop" | "land" | "alarm"
            | "alarmStand" | "peer" | "jolt" | "perk" | "rub" => {
                let range = &self.tracks[track];
                (&self.poses[range.start], &self.poses[range.end - 1], t)
            }
            _ => return None,
        };
        let footprint = |p: &Capture| {
            let mut probes: [_; 4] =
                std::array::from_fn(|i| (p.feet[i][0] - p.shift, p.weights[i]));
            probes.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            probes
        };
        let start = footprint(from);
        let end = footprint(to);
        let t = t.clamp(0., 1.) as f32;
        let u = t * t * (3. - 2. * t);
        let mix = |a: f32, b: f32| a + (b - a) * u;
        Some((
            std::array::from_fn(|i| mix(start[i].0, end[i].0)),
            std::array::from_fn(|i| mix(start[i].1, end[i].1)),
        ))
    }

    fn index(&self, (track, t): Pose) -> usize {
        let range = &self.tracks[track];
        range.start + ((range.len() - 1) as f64 * t.clamp(0., 1.)).round() as usize
    }

    fn select(&mut self, pose @ (track, _): Pose, raised: bool) -> Option<&Capture> {
        let index = self.index(pose);
        let capture = &self.poses[index];
        // A grounded pose can also be the first part of an interrupted
        // stride in the air. Give it a separate key in the Metal ring.
        let lift_shadow = raised
            && !fall::airborne(track)
            && !matches!(
                track,
                "lift"
                    | "hang"
                    | "hangHalf"
                    | "hangShut"
                    | "lower"
                    | "fallHang"
                    | "fallLift"
                    | "scoop"
                    | "extend"
            );
        let key = if lift_shadow {
            index + self.poses.len()
        } else {
            index
        };
        // Without its shadow it lies under the same snow.
        if self.current.map(|key| key % self.poses.len()) != Some(index) {
            self.current = None;
            self.decoder
                .decode(&self.bytes, &self.poses, index, &mut self.snow)?;
        }
        self.current = Some(key);
        Some(capture)
    }
}

pub(super) type Pose = (&'static str, f64);

// Leave the snow behind on a direct interaction. Before contact the empty
// reach can unwind. After contact follow the lowering wrist forward so the
// ice never re-forms or flies up. Keep the real ball impact at phase 0.4.
fn withdraw_flake((track, at): Pose, (next, t): Pose) -> Pose {
    const TOUCH: f64 = 202. / 512.;
    const LOWER: f64 = 438. / 512.;
    let (budget, end) = match next {
        "swat" => (0.16, 0.4),
        "rest" => (0.90, 1.),
        "pet" | "lift" | "land" | "flinch" | "quietFlinch" | "alarm" | "stalk" | "front"
        | "sitTurn" | "loaf" | "yawn" | "quietYawn" | "rise" | "shake" => (0.38, 1.),
        _ => return (next, t),
    };
    if t <= 0. {
        return (track, at);
    }
    if t >= end {
        return (next, if next == "rest" { 0. } else { t.clamp(0., 1.) });
    }
    let (clip, start, finish, amount) = if track == "flakeLift" || at < TOUCH {
        let raised = if track == "flakeLift" { at } else { at / TOUCH };
        ("flakeLift", raised, 0., raised)
    } else {
        let start = at.max(LOWER);
        ("flake", start, 1., (1. - start) / (1. - LOWER))
    };
    let split = budget * amount;
    if t < split {
        (clip, start + (finish - start) * t / split)
    } else if next == "rest" {
        ("rest", 0.)
    } else {
        (next, end * (t - split) / (end - split))
    }
}

const LIFT: usize = 22;
const HANG: usize = 12;
const LIFT_STEPS: usize = 10;
const HANG_STEPS: usize = 13;

// desktop-carry.js stores only the interior samples of each fall.
// The source is the actual grip at release. All rows arrive on the
// same two forepaws and the weight transfers to the heels afterwards.
fn release(source: Pose, t: f64) -> Pose {
    let (track, phase) = source;
    let (id, row, count, steps) = if track == "lift" && phase < 1. - 0.5 / LIFT as f64 {
        (
            "fallLift",
            (phase * LIFT as f64).round() as usize,
            LIFT,
            LIFT_STEPS,
        )
    } else {
        let start = if track == "lift" {
            0
        } else {
            (phase * HANG as f64).round() as usize % HANG
        };
        ("fallHang", start, HANG, HANG_STEPS)
    };
    let step = (t * (steps + 1) as f64).round() as usize;
    if step == 0 {
        return source;
    }
    if step > steps {
        return ("lower", 1.);
    }
    // The zero sway phase doubles as the complete reference descent.
    let skip = usize::from(id == "fallHang");
    if row < skip {
        return ("lower", t);
    }
    let index = (row - skip) * steps + step - 1;
    (id, index as f64 / ((count - skip) * steps - 1) as f64)
}

// The last sample of every descent meets both absorb and extend. Finish
// only the remaining part of this row before lifting into the new grip.
fn resume_descent(source: Pose, (next, t): Pose) -> Pose {
    if next == "land" {
        return ("absorb", t);
    }
    if t == 0. {
        return source;
    }
    let (rows, steps) = match source.0 {
        "fallLift" => (LIFT, LIFT_STEPS),
        "fallHang" => (HANG - 1, HANG_STEPS),
        _ => (1, 1),
    };
    let last = (rows * steps - 1) as f64;
    let index = (source.1 * last).round() as usize;
    let left = steps - index % steps;
    let remaining = if source.0 == "lower" {
        1. - source.1
    } else {
        left as f64 / (steps + 1) as f64
    };
    let split = if next == "lift" { 0.5 * remaining } else { 1. };
    if t >= split {
        return ("extend", (t - split) / (1. - split));
    }
    if source.0 == "lower" {
        return ("lower", source.1 + remaining * t / split);
    }
    let step = (left as f64 * t / split).round() as usize;
    if step >= left {
        return ("lower", 1.);
    }
    (source.0, (index + step) as f64 / last)
}

// A quick release or a moving Dock can start a fall before the legs
// are out. Never insert the dangling pose into that short descent.
fn grounded_target((next, u): Pose) -> Pose {
    const TOUCHDOWN: f64 = 0.24;
    match next {
        "lower" => ("land", TOUCHDOWN * u),
        "land" => ("land", TOUCHDOWN + (1. - TOUCHDOWN) * u),
        _ => (next, u),
    }
}

// Start a lift from standing without passing through a seated pose in
// midair. "scoop" and "extend" meet with the hind toes just off the floor.
fn standing_action(target: Pose, u: f64) -> Option<Pose> {
    match target {
        ("lift", _) if u < 0.44 => Some(("scoop", u / 0.44)),
        ("lift", _) if u < 1. => Some(("extend", (u - 0.44) / 0.56)),
        ("lift", _) => Some(("lift", 1.)),
        ("lower", _) => Some(("stand", 0.)),
        ("land", t) => Some(("cushion", t.min(u))),
        ("alarm", _) => Some(("alarmStand", u.min(1.))),
        _ => None,
    }
}

// Return to the support on the current side of the swap. Before the
// marker this unwinds the pivot. After it the last steps continue forward.
fn settle_turn((track, at): Pose, target: Pose) -> Pose {
    let (next, t) = grounded_target(target);
    if t <= 0. {
        return (track, at);
    }
    let standing = matches!(track, "turn" | "turnOut");
    let at = at.clamp(0., 1.);
    let pivot = if standing { 0.35 } else { 0.59 };
    let end = pivot * at;
    if t < end {
        return (track, at - t / pivot);
    }
    if standing && let Some(action) = standing_action(target, (t - end) / (1. - end)) {
        return action;
    }
    let sit = if standing { 0.36 } else { 0. };
    if t < end + sit {
        return ("sit", (t - end) / sit);
    }
    (next, (t - (end + sit)) / (1. - (end + sit)))
}

const PLANT_SAMPLES: usize = 7;

/// How long it takes to stop in the middle of a step.
const HALT_MS: f64 = 320.;

// Each row of seven in-betweens in desktop-walk.js links one gait phase
// to standing. The first frame is the exact last frame on screen. A
// quick release during that handoff continues along the very same row.
fn plant_row((track, at): Pose) -> (&'static str, usize, usize, usize) {
    let (plant, rows) = match track {
        "start" | "plantStart" => ("plantStart", 12),
        "walk" | "plantWalk" => ("plantWalk", 24),
        "stop" | "plantStop" => ("plantStop", 12),
        _ => unreachable!(),
    };
    let last = rows * PLANT_SAMPLES - 1;
    if track == plant {
        let index = (at * last as f64).round() as usize;
        (
            plant,
            last,
            index / PLANT_SAMPLES,
            index % PLANT_SAMPLES + 1,
        )
    } else {
        let row = (at * rows as f64).floor() as usize;
        (plant, last, row.min(rows - 1), 0)
    }
}

/// The pose this many in-betweens further on the way to standing.
fn plant(source: Pose, steps: usize) -> Pose {
    if steps == 0 {
        return source;
    }
    let (track, last, row, done) = plant_row(source);
    let step = done + steps;
    if step > PLANT_SAMPLES {
        return ("stand", 0.);
    }
    (track, (row * PLANT_SAMPLES + step - 1) as f64 / last as f64)
}

fn gather_step(source: Pose, target: Pose) -> Pose {
    const STEP: f64 = 0.26 / (PLANT_SAMPLES + 1) as f64;
    let (track, at) = source;
    let (next, t) = grounded_target(target);
    if t <= 0. {
        return source;
    }
    if t >= 1. {
        return (next, 1.);
    }
    let at = at.clamp(0., 1.);
    let mut lead = 0.;
    let mut seated = 0.;
    match track {
        "stand" | "standRest" => {}
        "land" | "cushion" | "absorb" | "softLand" => {
            lead = 0.25 * (1. - at);
            if t < lead {
                return (track, at + (1. - at) * t / lead);
            }
        }
        "shy" => {
            // Compress the long crouch tenfold without skipping a pose on pickup.
            let shorten = |ms: f64| ms - 0.9 * (ms - 620.).clamp(0., 1080.);
            let start = shorten(at * 2600.);
            let speed = shorten(2600.) / 0.55;
            lead = (shorten(2600.) - start) / speed;
            if t < lead {
                let ms = start + t * speed;
                return (track, (ms + 9. * (ms - 620.).clamp(0., 108.)) / 2600.);
            }
        }
        "alarmStand" | "peer" => {
            lead = 0.25 * at;
            if t < lead {
                return (track, at * (1. - t / lead));
            }
        }
        "sit" => seated = at,
        "stretch" | "rub" => {
            // Both ends of the take are standing. Return to the nearer one.
            let end = if at < 0.5 { 0. } else { 1. };
            lead = 0.76 * (end - at).abs();
            if t < lead {
                return (track, at + (end - at) * t / lead);
            }
        }
        _ => {
            let (.., done) = plant_row((track, at));
            lead = (PLANT_SAMPLES + 1 - done) as f64 * STEP;
            if t < lead {
                return plant(source, (t / STEP).round() as usize);
            }
        }
    }
    if seated == 0.
        && let Some(action) = standing_action(target, (t - lead) / (1. - lead))
    {
        return action;
    }
    let end = lead + 0.39 * (1. - seated);
    if t < end {
        ("sit", seated + (t - lead) / 0.39)
    } else {
        (next, (t - end) / (1. - end))
    }
}

// Both paths pass through the seated rest pose. If the cheek isn't down
// yet, retrace only the turn already made, then unfold the forelegs. Once
// asleep use the authored forward wake instead, so the eyes open first.
fn unfold((track, at): Pose, target: Pose) -> Pose {
    const TURN: f64 = 0.43;
    const FOLD: f64 = 0.28;
    const WAKE: f64 = 0.67;
    let (next, t) = grounded_target(target);
    let at = at.clamp(0., 1.);
    let (turn, fold, start) = match track {
        "loaf" => (0., at, 1.),
        "curl" => (at, 1., 1.),
        "wake" => (0., 0., at),
        "sleep" => (0., 0., 0.),
        _ => unreachable!(),
    };
    // Divide the available time in proportion to the remaining travel.
    // A tiny interruption should not take as long as a complete unroll.
    let lead = TURN * turn;
    let end = lead + FOLD * fold + WAKE * (1. - start);
    if t < lead {
        ("curl", turn - t / TURN)
    } else if t < end && fold > 0. {
        ("loaf", fold - (t - lead) / FOLD)
    } else if t < end {
        ("wake", start + t / WAKE)
    } else {
        (next, (t - end) / (1. - end))
    }
}

// From a nap into the coil, each part at a pace of its own. The schedule leaves as long for it.
fn spring_up((track, at): Pose, (_, t): Pose) -> Pose {
    use rouse::*;
    let at = at.clamp(0., 1.);
    let (lead, last, next, length) = match track {
        "sleep" => (0., 0., "jolt", JOLT),
        "curl" => (UNCURL * at, 0., "perk", PERK),
        "loaf" if at == 1. => (0., 0., "perk", PERK),
        "loaf" => (UNFOLD * at, 0., "alarm", COIL),
        "wake" => (WAKE * (1. - at), 1., "alarm", COIL),
        _ => unreachable!(),
    };
    let ms = t * (lead + length);
    if ms < lead {
        (track, at + (last - at) * ms / lead)
    } else {
        (next, (ms - lead) / length)
    }
}

// All the way into the coil, and from that up to sitting.
fn uncoil((track, at): Pose, target: Pose) -> Pose {
    const COIL: f64 = 0.25;
    const SIT: f64 = 0.3;
    let (next, t) = grounded_target(target);
    let lead = COIL * (1. - at);
    let end = lead + SIT;
    if t < lead {
        (track, at + (1. - at) * t / lead)
    } else if t < end {
        ("alarm", 1. - (t - lead) / SIT)
    } else {
        (next, (t - end) / (1. - end))
    }
}

// Up from the low crouch in the box before anything else.
fn sit_up((track, at): Pose, target: Pose) -> Pose {
    let (next, t) = grounded_target(target);
    let lead = 0.5 * (1. - at);
    if t < lead {
        (track, at + (1. - at) * t / lead)
    } else {
        (next, (t - lead) / (1. - lead))
    }
}

fn life_duration(track: &str) -> Option<f64> {
    let beat = match track {
        "wash" => Beat::Wash,
        "scratch" => Beat::Scratch,
        "preen" => Beat::Preen,
        "watch" => Beat::Watch,
        "shove" | "shoveNear" => return Some(TIMING.clip(State::Shove).duration[0] as f64),
        _ => return None,
    };
    Some(TIMING.beats[beat as usize].duration[0] as f64)
}

// Out of the coil the hind legs are on their way already.
fn spring_phase(t: f64) -> f64 {
    const PUSH: f64 = 0.3;
    t + 0.125 * (1. - t / PUSH).max(0.)
}

// A startle is a reflex: the recoil is over within an eighth of a second. The
// rest of the clip, where the cat works out what happened, takes its time.
fn startle_phase(ms: f64, duration: f64) -> f64 {
    const RECOIL: f64 = 0.19;
    const REFLEX_MS: f64 = 125.;
    if ms < REFLEX_MS {
        RECOIL * ms / REFLEX_MS
    } else {
        RECOIL + (1. - RECOIL) * (ms - REFLEX_MS) / (duration - REFLEX_MS)
    }
}

// The leaps over the rim of the Cozy Box hold 40 poses a second, and 60 in the quick one.
fn leap_phase(ms: f64, quick: f64, duration: u64) -> f64 {
    let pose = |ms: f64| 2. * ms + (ms - quick).clamp(0., 1000.);
    pose(ms) / pose(duration as f64)
}

/// The rest of a breath in the seat, over within the first part of the time.
fn breathe_out((track, at): Pose, t: f64) -> Option<Pose> {
    let end = breath::seated_end(at);
    let lead = 1.2 * (at - end).abs();
    (t < lead).then_some((track, at + (end - at) * t / lead))
}

// Retract a gesture from its last displayed sample. Each optional second
// clip starts at a matching pose, including the quiet ones of the hug.
fn settle_gesture(source: Pose, target: Pose) -> Option<Pose> {
    let (track, at) = source;
    let (next, t) = grounded_target(target);
    let nearest = if at < 0.5 { 0. } else { 1. };
    if life_duration(track).is_some() {
        // Reserve the rest of the clip for the new action, including its
        // contact or facing cue. A small movement needs less of this budget.
        let (budget, limit) = match next {
            "swat" => (0.50, 0.4),
            "pet" => (0.60, 1.),
            "stalk" | "land" => (0.46, 1.),
            "rest" => (0.90, 1.),
            "loaf" | "yawn" | "quietYawn" => (0.22, 1.),
            "lift" | "flinch" | "quietFlinch" | "alarm" | "front" | "sitTurn" | "rise"
            | "shake" => (0.38, 1.),
            _ => return None,
        };
        if t <= 0. {
            return Some(source);
        }
        if t >= limit {
            return Some((next, if next == "rest" { 0. } else { t.clamp(0., 1.) }));
        }
        let retreat = life::Retreat::new(source);
        let duration = retreat.duration();
        let first = limit * budget * (duration / life::MAX_MS).min(1.).sqrt();
        return Some(if t < first {
            retreat.sample(duration * t / first)
        } else if next == "rest" {
            ("rest", 0.)
        } else {
            (next, limit * (t - first) / (limit - first))
        });
    }
    if track == "pet" && next == "pet" {
        return Some(("pet", at + (1. - at) * t.clamp(0., 1.)));
    }
    if track == "purr" && next == "pet" {
        return Some(breathe_out(source, t).unwrap_or(("pet", 1.)));
    }
    if track == "swat" && next == "swat" {
        if t <= 0. {
            return Some(source);
        }
        if t >= 0.4 {
            return Some(("swat", t.clamp(0., 1.)));
        }
        if at <= 0.4 {
            return Some(("swat", at + (0.4 - at) * t / 0.4));
        }
        let split = 0.2 * ((1. - at) / 0.6);
        return Some(if t < split {
            ("swat", at + (1. - at) * t / split)
        } else {
            ("swat", 0.4 * (t - split) / (0.4 - split))
        });
    }
    let (end, rate, via, span) = match track {
        "flinch" | "quietFlinch" | "slowBlink" if matches!(next, "lift" | "alarm") => {
            (nearest, 0.25, None, 0.)
        }
        "alarm" => (0., 0.3, None, 0.),
        "pet" => (0., 0.27, None, 0.),
        "petLean" => (nearest, 0.23, Some(("pet", 1.)), 0.27),
        "purr" => (breath::seated_end(at), 0.46, Some(("pet", 1.)), 0.27),
        "shake" | "yawn" | "quietYawn" => (nearest, 0.66, None, 0.),
        "stalk" => (0., 0.55, None, 0.),
        "ready" => (0., 0.21, Some(("stalk", 1.)), 0.52),
        "standStalk" if at < 0.6 => (0., 0.54, Some(("sit", 0.)), 0.37),
        "standStalk" => (1., 0.53, Some(("stalk", 1.)), 0.52),
        "swat" => (nearest, 0.77, None, 0.),
        "lowSwat" if at < 0.25 => (0., 0.8, Some(("stalk", 1.)), 0.53),
        "lowSwat" => (1., 0.8, None, 0.),
        "cradle" if at < 40. / 252. => (0., 1.45, Some(("miss", 0.)), 0.19),
        "cradle" if at < 218. / 252. => {
            // A cat with nowhere to go takes its time to sit up.
            let span = if next == "rest" { 0.5 } else { 0.42 };
            let sample = [90., 150., 210.]
                .into_iter()
                .min_by(|a, b| (at * 252. - a).abs().total_cmp(&(at * 252. - b).abs()))?;
            (sample / 252., 1.47, Some(("unclasp", 0.)), span)
        }
        "cradle" => (1., 2.6, Some(("follow", 0.)), 0.49),
        "follow" => (1., 0.49, None, 0.),
        "unclasp" => (1., 0.42, None, 0.),
        "miss" => (1., 0.19, None, 0.),
        _ => return None,
    };
    if t <= 0. {
        return Some(source);
    }
    let first = (at - end).abs() * rate;
    let exit = first + span;
    let limit = if next == "swat" && exit < 0.32 {
        0.4
    } else {
        1.
    };
    if t >= limit {
        return Some((next, if next == "rest" { 0. } else { t.clamp(0., 1.) }));
    }
    if t < first {
        return Some((track, at + (end - at) * t / first));
    }
    if let Some((id, start)) = via
        && t < exit
    {
        let phase = (t - first) / span;
        return Some((id, if start == 0. { phase } else { 1. - phase }));
    }
    Some(if next == "rest" {
        ("rest", 0.)
    } else {
        (next, limit * (t - exit) / (limit - exit))
    })
}

#[derive(Default)]
struct Motion {
    last: Option<(State, Stage, Pose)>,
    last_ms: Option<f64>,
    last_reduced: bool,
    last_stride: Option<Pose>,
    from: Option<Pose>,
    interrupted_look: Option<Pose>,
    seated_unwind: Option<(Pose, f64)>,
    tilt: f32,
    entry_tilt: f32,
    gentle_drop: bool,
    reach: Option<fall::Reach>,
    pending_sigh: bool,
    breath_origin: f64,
    /// The pose up on an edge.
    hanging: Option<Pose>,
}

impl Motion {
    fn entering(&self, f: &Frame<'_>) -> bool {
        // A new stroke or landing can arrive before a single exit frame
        // is drawn. The clock also retimes in place on Reduce Motion changes.
        let raw_ms = f.local_ms;
        let restarted = f.stage == Stage::Clip
            && !matches!(f.state, State::Walk | State::Dangle)
            && f.reduced == self.last_reduced
            && self.last_ms.is_some_and(|ms| raw_ms + 1e-6 < ms);
        self.last
            .is_none_or(|(state, stage, _)| state != f.state || stage != f.stage || restarted)
    }

    // Hold the interrupted pose fixed as a source. Recomputing it on each
    // sample would make a quick pickup or a stroke depend on display rate.
    fn advance(&mut self, f: &Frame<'_>, swing: f32) -> (Pose, f32) {
        let raw_ms = f.local_ms;
        let entering = self.entering(f);
        self.last_reduced = f.reduced;
        if entering {
            self.entry_tilt = self.tilt;
            if f.state != State::Land {
                self.reach = None;
            }
            self.pending_sigh = false;
            self.breath_origin = 0.;
            self.seated_unwind = None;
            self.interrupted_look = self.last.and_then(|(_, _, pose)| match pose.0 {
                "lookLeft" | "lookRight" | "frontLeft" | "frontRight" => Some(pose),
                _ => None,
            });
            // A local gesture changes neither the support pose nor the
            // height from which a swat, pickup or startled rise begins.
            self.from = self
                .last
                .map(|(state, stage, pose)| match (state, stage, pose.0) {
                    // A pickup can be the first draw after the scheduler flipped
                    // the basis. Anchor the interruption at the shared crossing.
                    (State::Turn, _, "turn")
                        if f.events.iter().any(|e| e.cue == Cue::SwapFacing) =>
                    {
                        ("turnOut", 1.)
                    }
                    (State::Turn, _, "sitTurn")
                        if f.events.iter().any(|e| e.cue == Cue::SwapFacing) =>
                    {
                        ("sitTurnOut", 1.)
                    }
                    (_, _, "frontLeft" | "frontRight") => ("front", 1.),
                    (_, _, "lookLeft" | "lookRight") => ("rest", 0.),
                    (State::Loaf, Stage::Hold, _) => ("loaf", 1.),
                    (State::SitFront, Stage::Hold, _) => ("front", 1.),
                    (State::Crouch, Stage::Hold, _) => ("stalk", 1.),
                    (State::Sleep, Stage::Hold, _) if pose.0 != "curl" => ("sleep", 0.),
                    (State::Stand, Stage::Hold, "standRest") => ("stand", 0.),
                    _ if f.state == State::Carried => fall::grabbed(pose),
                    _ => pose,
                });
        }
        // Settle a turned head before changing posture. Catch up to the
        // schedule before the first contact or facing change, never after it.
        let mut local = *f;
        if self.reach.is_none()
            && let Some((look, amount)) = self.interrupted_look
            && (matches!(f.stage, Stage::Clip | Stage::Exit | Stage::ClearSnow)
                || f.state == State::Sit
                    && f.stage == Stage::Hold
                    && matches!(look, "lookLeft" | "lookRight"))
        {
            let end = match f.state {
                State::Turn => {
                    TIMING.clip(f.state).for_posture(f.seated_turn).duration[f.reduced as usize]
                        as f64
                        / 2.
                }
                State::Land => TIMING.clip(State::Land).markers[0].0[f.reduced as usize] as f64,
                State::Sit if f.stage == Stage::ClearSnow => TIMING.snow_clear as f64,
                _ => 320.,
            };
            let settle = (end * 0.36).min(118.) * amount;
            if f.local_ms < settle {
                let pose = (look, amount * (1. - f.local_ms / settle));
                self.last = Some((f.state, f.stage, pose));
                self.last_ms = Some(f.local_ms);
                let angle = if f.state == State::Land {
                    let contact = TIMING.clip(State::Land).markers[0].0[f.reduced as usize];
                    let u = (f.local_ms / contact as f64).clamp(0., 1.) as f32;
                    self.tilt * (1. - u * u * (3. - 2. * u))
                } else {
                    self.tilt = if f.state == State::Carried { 0. } else { swing };
                    self.tilt
                };
                return (pose, angle);
            }
            if f.stage != Stage::Hold && f.local_ms < end {
                local.local_ms = end * (f.local_ms - settle) / (end - settle);
            }
        }
        let f = &local;
        let mut pose = self.hanging.take().unwrap_or_else(|| sample(f));
        let mut angle = swing;

        // A seated life gesture or flake reach can be cancelled without leaving
        // Sit/Hold (pointer press, work activity, Reduce Motion, or a passing plow).
        // Use the same route as a direct interaction, at an unhurried pace.
        if f.state == State::Sit && f.stage == Stage::Hold {
            if self.seated_unwind.is_none()
                && let Some((prev_state, prev_stage, (track, at))) = self.last
                && pose.0 != track
                && let Some(clip_ms) = life_duration(track).or_else(|| {
                    matches!(track, "flake" | "flakeLift")
                        .then_some(TIMING.beats[Beat::CatchFlake as usize].duration[0] as f64)
                })
            {
                let at = at.clamp(0., 1.);
                let finished = prev_state == State::Sit
                    && prev_stage == Stage::Hold
                    && track != "flakeLift"
                    && at >= 0.5
                    && self.last_ms.is_some_and(|prev| {
                        (1. - at) * clip_ms <= (f.local_ms - prev).max(0.) + 1e-6
                    });
                if !finished && at > 0. && at < 1. {
                    self.seated_unwind = Some(((track, at), f.local_ms));
                }
            }
            if let Some((source, origin)) = self.seated_unwind {
                let origin = origin.min(f.local_ms);
                self.seated_unwind = Some((source, origin));
                let elapsed = f.local_ms - origin;
                if matches!(source.0, "flake" | "flakeLift") {
                    const FLAKE_UNWIND_MS: f64 = 450.;
                    if elapsed == 0. || elapsed < FLAKE_UNWIND_MS {
                        pose = withdraw_flake(source, ("rest", elapsed / FLAKE_UNWIND_MS));
                        if pose.0 == "rest" {
                            self.seated_unwind = None;
                        }
                    } else {
                        self.seated_unwind = None;
                    }
                } else {
                    let retreat = life::Retreat::new(source);
                    if elapsed == 0. || elapsed < retreat.duration() {
                        pose = retreat.sample(elapsed);
                    } else {
                        self.seated_unwind = None;
                    }
                }
            }
        } else {
            self.seated_unwind = None;
        }

        match (f.state, f.stage, self.from) {
            _ if self.seated_unwind.is_some() => {}
            (State::Land, _, _) if self.reach.is_some() => {
                pose = self.reach.as_mut().unwrap().sample(pose, f.reduced);
            }
            (
                State::Carried | State::Land,
                _,
                Some(source @ ("fallLift" | "fallHang" | "lower", _)),
            ) => {
                pose = resume_descent(source, pose);
            }
            (State::Carried, _, Some(grip @ ("lift" | "hang" | "hangHalf" | "hangShut", _))) => {
                pose = if pose.1 < 0.5 {
                    release(grip, pose.1 * 2.)
                } else {
                    ("extend", pose.1 * 2. - 1.)
                };
            }
            (State::Carried, _, Some((part @ ("scoop" | "extend"), at))) => {
                let start = if part == "scoop" {
                    0.44 * at
                } else {
                    0.44 + 0.56 * at
                };
                pose = standing_action(pose, start + (1. - start) * pose.1).unwrap();
            }
            (State::Carried | State::Land, _, Some(source)) if fall::airborne(source.0) => {
                let t = pose.1;
                pose = match pose.0 {
                    "land" => ("absorb", t),
                    "lift" if t >= 0.4 => ("extend", (t - 0.4) / 0.6),
                    _ => fall::interrupt(source, if pose.0 == "lift" { t / 0.4 } else { t }),
                };
            }
            (_, Stage::Clip, Some(source @ ("flake" | "flakeLift", _)))
                if f.state != State::Turn
                    || f.local_ms
                        < TIMING.clip(State::Turn).for_posture(true).duration[f.reduced as usize]
                            as f64
                            / 2. =>
            {
                pose = withdraw_flake(source, grounded_target(pose));
            }
            (_, Stage::Clip, Some(source)) if life_duration(source.0).is_some() => {
                pose = settle_gesture(source, pose).unwrap_or(pose);
            }
            (State::Sit, Stage::ClearSnow, Some(source @ ("flake" | "flakeLift", _))) => {
                let t = (f.local_ms / TIMING.snow_clear.max(1) as f64).clamp(0., 1.);
                pose = withdraw_flake(source, ("rest", t));
            }
            (State::Sit, Stage::ClearSnow, Some(source)) if life_duration(source.0).is_some() => {
                let t = (f.local_ms / TIMING.snow_clear.max(1) as f64).clamp(0., 1.);
                pose = settle_gesture(source, ("rest", t)).unwrap_or(pose);
            }
            (
                State::Crouch,
                Stage::Clip,
                Some((
                    "stand" | "standRest" | "turn" | "turnOut" | "stop" | "land" | "cushion"
                    | "absorb" | "softLand",
                    _,
                )),
            ) if pose.0 == "stalk" => {
                pose.0 = "standStalk";
            }
            // If the landing is taken, unwind the crouch and the look before sitting.
            (State::Stand, Stage::Hold, Some((track @ ("peer" | "hop"), at))) => {
                let back = f.local_ms / 300.;
                if track == "hop" && back < at {
                    pose = ("hop", at - back);
                } else {
                    let left = at + f64::from(track == "hop") - back;
                    if left > 0. {
                        pose = ("peer", left);
                    }
                }
            }
            // A ball stopped her in the middle of a step.
            (State::Stand, Stage::Hold, Some(source))
                if f.local_ms < HALT_MS
                    && matches!(source, ("start" | "walk", _) | ("stop", ..0.9)) =>
            {
                let step = f.local_ms / HALT_MS * (PLANT_SAMPLES + 1) as f64;
                pose = plant(source, step.round() as usize);
            }
            // Losing the target mid-fold must not complete the entire
            // crouch in one frame. Unwind only the part already played.
            (
                State::Loaf | State::SitFront | State::Crouch | State::Petted,
                Stage::Exit,
                Some((track, amount)),
            ) if track == pose.0 => {
                pose.1 *= amount;
            }
            (State::Petted, Stage::Exit, Some(source @ ("purr", at))) => {
                let t = 1. - pose.1;
                let lead = 1.2 * (at - breath::seated_end(at)).abs();
                pose = breathe_out(source, t).unwrap_or(("pet", 1. - (t - lead) / (1. - lead)));
            }
            (State::Crouch, Stage::Exit, Some(("standStalk", amount))) if amount < 0.82 => {
                let t = 1. - pose.1;
                let split = 0.45 * amount;
                pose = if t < split {
                    ("standStalk", amount * (1. - t / split))
                } else {
                    ("sit", (t - split) / (1. - split))
                };
            }
            (State::Crouch, Stage::Exit, Some(("ready", amount))) => {
                let t = 1. - pose.1;
                let split = 0.35 * amount;
                pose = if t < split {
                    ("ready", amount * (1. - t / split))
                } else {
                    ("stalk", (1. - t) / (1. - split))
                };
            }
            (
                State::Loaf | State::SitFront | State::Crouch | State::Petted,
                Stage::Exit,
                Some(source),
            ) if life_duration(source.0).is_some()
                || matches!(source.0, "flake" | "flakeLift" | "pet")
                || (source.0 == "rest" && self.interrupted_look.is_some()) =>
            {
                // Only rewind an unfinished gesture. A fresh draw during a
                // normal exit must yield the scheduled pose, even from rest.
                let t = (1. - pose.1).clamp(0., 1.);
                pose = match source.0 {
                    "flake" | "flakeLift" => withdraw_flake(source, ("rest", t)),
                    "rest" => ("rest", 0.),
                    _ => settle_gesture(source, ("rest", t)).unwrap_or(pose),
                };
            }
            (State::Bat, _, Some(("stalk" | "standStalk", at))) if at >= 0.82 => {
                pose.0 = "lowSwat";
            }
            (State::Bat, _, Some(("ready", _))) => {
                pose.0 = "lowSwat";
            }
            (
                State::Startled | State::Alarm | State::Carried | State::Petted | State::Land,
                Stage::Clip,
                Some(source @ ("sitTurn" | "sitTurnOut" | "turn" | "turnOut" | "front", _)),
            ) => {
                pose = settle_turn(source, pose);
            }
            (
                State::Startled | State::Alarm | State::Carried | State::Petted | State::Land,
                Stage::Clip,
                Some(
                    source @ (
                        "stand" | "standRest" | "start" | "walk" | "stop" | "plantStart"
                        | "plantWalk" | "plantStop" | "sit" | "stretch" | "land" | "cushion"
                        | "absorb" | "softLand" | "alarmStand" | "shy" | "peer" | "rub",
                        _,
                    ),
                ),
            ) => {
                pose = gather_step(source, pose);
            }
            (State::Alarm, Stage::Clip, Some(source @ ("loaf" | "curl" | "sleep" | "wake", _))) => {
                pose = spring_up(source, pose);
            }
            (
                State::Startled | State::Carried | State::Petted | State::Land,
                Stage::Clip,
                Some(source @ ("loaf" | "curl" | "sleep" | "wake", _)),
            ) => {
                pose = unfold(source, pose);
            }
            (
                State::Startled | State::Carried | State::Land,
                Stage::Clip,
                Some(source @ ("jolt" | "perk", _)),
            ) => {
                pose = uncoil(source, pose);
            }
            (
                State::Startled | State::Alarm | State::Carried | State::Petted | State::Land,
                Stage::Clip,
                Some(source @ ("settle", _)),
            ) => {
                pose = sit_up(source, pose);
            }
            (State::Sit, Stage::Hold, Some(source)) if f.local_ms < 1280. => {
                // Mouse-down cancels play before the drag threshold. Restore
                // balance while the now independent ball drops to the snow.
                if matches!(
                    source.0,
                    "cradle" | "follow" | "swat" | "lowSwat" | "miss" | "unclasp"
                ) {
                    pose = settle_gesture(source, ("rest", f.local_ms / 1280.)).unwrap_or(pose);
                }
            }
            // Almost up already: finish the rise and coil from there.
            (State::Alarm, _, Some(("rise", amount))) if amount >= 0.5 => {
                let split = 0.55 * (1. - amount);
                pose = if pose.1 < split {
                    ("rise", amount + (1. - amount) * pose.1 / split)
                } else {
                    ("alarmStand", (pose.1 - split) / (1. - split))
                };
            }
            (
                State::Petted | State::Carried | State::Startled | State::Alarm,
                Stage::Clip,
                Some(("rise", amount)),
            ) => {
                let split = 0.55 * amount;
                if pose.1 < split {
                    pose = ("rise", amount * (1. - pose.1 / split));
                } else {
                    pose.1 = (pose.1 - split) / (1. - split);
                }
            }
            (
                State::Petted | State::Carried | State::Startled | State::Alarm,
                Stage::Clip,
                Some(source),
            ) => {
                pose = settle_gesture(source, pose).unwrap_or(pose);
            }
            (
                State::Bat
                | State::Turn
                | State::Crouch
                | State::SitFront
                | State::Shake
                | State::Loaf,
                Stage::Clip,
                Some(source),
            ) if matches!(
                pose.0,
                "swat" | "sitTurn" | "stalk" | "front" | "shake" | "loaf"
            ) =>
            {
                pose = settle_gesture(source, pose).unwrap_or(pose);
            }
            // A stroke can signal Sleep before the cheek reaches the paw.
            // Finish the fold, then play the whole sigh from its first sample.
            (State::Sleep, _, Some(("curl", start))) => {
                let duration = TIMING.clip(State::LieDown).duration[f.reduced as usize] as f64;
                let settled = f.local_ms - (1. - start) * duration;
                if settled < 0. {
                    self.pending_sigh |= matches!(f.beat, Some((Beat::SleepSigh, _)));
                    pose = ("curl", start + f.local_ms / duration);
                } else if self.pending_sigh {
                    let sigh = TIMING.beats[Beat::SleepSigh as usize].duration[f.reduced as usize];
                    if settled < sigh as f64 && matches!(f.beat, None | Some((Beat::SleepSigh, _)))
                    {
                        pose = (
                            if f.reduced { "quietSleep" } else { "sleepSigh" },
                            settled / sigh as f64,
                        );
                    } else {
                        self.pending_sigh = false;
                    }
                }
            }
            (State::Land, _, Some(("rise", amount))) => {
                let (_, t) = grounded_target(pose);
                let split = 0.43 * amount;
                pose = if t < split {
                    ("rise", amount - t / 0.43)
                } else {
                    ("land", (t - split) / (1. - split))
                };
            }
            (State::Land, _, Some((part @ ("scoop" | "extend"), at))) => {
                // A short tug can end on either side of the common pose.
                let planted = part == "scoop" && at < 0.5;
                let t = pose.1;
                pose = if pose.0 == "lower" {
                    let end = if planted || part == "extend" { 0. } else { 1. };
                    (part, at + (end - at) * t)
                } else if planted {
                    ("cushion", t)
                } else {
                    ("absorb", t)
                };
            }
            (State::Land, _, Some(("rest", _)) | None) => {
                // A grab and release can fit between draws. There was no
                // visible lift, so rise from sitting after touching down.
                if pose.0 == "lower" {
                    pose = ("rest", 0.);
                }
            }
            (State::Land, _, Some(grip @ ("lift" | "hang" | "hangHalf" | "hangShut", _))) => {
                pose = if pose.0 == "lower" {
                    release(grip, pose.1)
                } else {
                    ("absorb", pose.1)
                };
            }
            (State::Land, _, Some(source)) => {
                pose = settle_gesture(source, pose).unwrap_or_else(|| grounded_target(pose));
            }
            _ => {}
        }
        if f.state == State::Carried {
            // The pointer may already be moving when the paws leave the
            // ground. Take up the swing during the lift, not in one frame.
            let u = match pose {
                ("lift", t) => t,
                ("scoop", t) => t * 0.44,
                ("extend", t) => 0.44 + 0.56 * t,
                _ => 0.,
            } as f32;
            angle *= u * u * (3. - 2. * u);
            let t = (f.local_ms / 240.).min(1.) as f32;
            if self.entry_tilt != 0. {
                angle = self.entry_tilt + (angle - self.entry_tilt) * t * t * (3. - 2. * t);
            }
        }
        if f.state == State::Land {
            let contact = TIMING.clip(State::Land).markers[0].0[f.reduced as usize];
            let u = (f.local_ms / contact as f64).clamp(0., 1.) as f32;
            angle = self.entry_tilt * (1. - u * u * (3. - 2. * u));
            if pose.0 == "absorb" {
                // Once the paws have touched, finish the same bend even
                // if Reduce Motion changes during the recovery.
                pose.0 = match self.last {
                    Some((State::Land, _, (id @ ("softLand" | "absorb"), _))) => id,
                    _ if self.gentle_drop || f.reduced => "softLand",
                    _ => "absorb",
                };
            }
        }
        self.tilt = angle;
        // All of the local gestures settle on the same neutral breath. Resume
        // there, even if a stroke arrived halfway through an earlier cycle.
        if self.reach.is_none()
            && matches!(
                pose.0,
                "rest" | "sleep" | "loafRest" | "frontRest" | "standRest"
            )
            && !f.reduced
        {
            const PERIOD: f64 = breath::PERIOD_MS;
            let last = self
                .last
                .filter(|last| (last.0, last.1) == (f.state, f.stage));
            let breathing = last
                .map(|(_, _, pose)| pose)
                .filter(|last| last.0 == pose.0 || last.0 == "purrAsleep");
            if last.is_some() && breathing.is_none() {
                self.breath_origin = f.local_ms;
            }
            pose.1 = ((f.local_ms - self.breath_origin).max(0.) % PERIOD) / PERIOD;
            if let ("sleep", Some(last)) = (pose.0, breathing) {
                let ms = raw_ms - self.last_ms.unwrap_or(raw_ms);
                pose = breath::asleep(last, pose.1, ms, f.purr);
                self.breath_origin = f.local_ms - breath::plain(pose) * PERIOD;
            }
        }
        if matches!(pose.0, "start" | "walk" | "stop") {
            self.last_stride = Some(pose);
        }
        self.last = Some((f.state, f.stage, pose));
        self.last_ms = Some(raw_ms);
        (pose, angle)
    }
}

fn hang_phase(f: &Frame<'_>) -> f64 {
    if f.reduced {
        return 0.;
    }
    let lead = if f.stage == Stage::Hold {
        TIMING.clip(State::Dangle).duration[0] as f64
    } else {
        0.
    };
    ((f.local_ms + lead) % 5370.) / 5370.
}

fn reaction(f: &Frame<'_>) -> Option<Pose> {
    use State::*;
    let (beat, ms) = f.beat?;
    let duration = TIMING.beats[beat as usize].duration[f.reduced as usize];
    if f.stage != Stage::Hold || duration == 0 {
        return None;
    }
    let mut u = (ms / duration as f64).clamp(0., 1.);
    if f.reduced && beat == Beat::EarTwitch {
        // Only the shallow first half of the flick, without the rebound.
        u = 0.145 * (1. - (2. * u - 1.).abs());
    }
    let track = match (f.state, beat) {
        (Sit, Beat::CatchFlake) => "flake",
        (Sit, Beat::Wash) if !f.reduced => "wash",
        (Sit, Beat::Scratch) if !f.reduced => "scratch",
        (Sit, Beat::Preen) if !f.reduced => "preen",
        (Sit, Beat::Watch) if !f.reduced => "watch",
        (Sit, Beat::LookBack) if ms < 600. => return Some(("rest", 0.)),
        (Sit, Beat::LookBack) if ms < 1900. => {
            let turn = ((ms - 600.) / 400.).min((1900. - ms) / 400.);
            return Some(("lookRight", turn.min(1.)));
        }
        (Sit, Beat::LookBack) => return Some(("slowBlink", (ms - 1900.) / 1050.)),
        (Sit, Beat::Blink) => "blink",
        (Sit, Beat::SlowBlink) => "slowBlink",
        (Sit, Beat::EarTwitch) => "twitch",
        (Sit, Beat::TailSwish) => {
            if f.reduced {
                "quietSwish"
            } else {
                "swish"
            }
        }
        (Sit, Beat::SitSigh) => {
            if f.reduced {
                "quietSigh"
            } else {
                "sitSigh"
            }
        }
        (SitFront, Beat::Blink) => "frontBlink",
        (SitFront, Beat::SlowBlink) => "frontSlow",
        (SitFront, Beat::EarTwitch) => "frontTwitch",
        (SitFront, Beat::TailSwish) => {
            if f.reduced {
                "quietFront"
            } else {
                "frontSwish"
            }
        }
        (Sit | SitFront, Beat::HeadGlance) => {
            let side = match (f.state == SitFront, f.glance < 0.) {
                (false, true) => "lookLeft",
                (false, false) => "lookRight",
                (true, true) => "frontLeft",
                (true, false) => "frontRight",
            };
            // Lead with the eyes, watch briefly, then ease back a little slower.
            let t = (u / 0.36).min((1. - u) / 0.48).min(1.);
            let range = if f.reduced { 0.5 } else { 1. };
            return Some((side, t * range * f64::from(f.glance.abs().min(1.))));
        }
        (Loaf, Beat::Blink) => "loafBlink",
        (Loaf, Beat::SlowBlink) => "loafSlow",
        (Loaf, Beat::EarTwitch) => "loafTwitch",
        (Loaf, Beat::SitSigh) => {
            if f.reduced {
                "quietLoaf"
            } else {
                "loafSigh"
            }
        }
        (Sleep, Beat::SleepSigh) => {
            if f.reduced {
                "quietSleep"
            } else {
                "sleepSigh"
            }
        }
        (Sleep, Beat::DreamTwitch) => "dream",
        (Crouch, Beat::TailTip) => "tailTip",
        (Crouch, Beat::EarTwitch) => "stalkTwitch",
        (Dangle, Beat::Blink) => {
            // Each lid position has the same body samples. Follow the sway
            // clock even when a blink spans the end of the hanging loop.
            let track = if (0.20..0.65).contains(&u) {
                "hangShut"
            } else if (0.1..0.84).contains(&u) {
                "hangHalf"
            } else {
                "hang"
            };
            return Some((track, hang_phase(f)));
        }
        _ => return None,
    };
    Some((track, u))
}

fn sample(f: &Frame<'_>) -> Pose {
    use State::*;
    if let Some(pose) = reaction(f) {
        return pose;
    }
    let clip = TIMING.clip(f.state).for_posture(f.seated_turn);
    let mode = f.reduced as usize;
    let t = f.local_ms / clip.duration[mode].max(1) as f64;
    let envelope = || match f.stage {
        Stage::Clip => t,
        Stage::Exit => 1. - f.local_ms / clip.exit[mode].max(1) as f64,
        _ => 1.,
    };
    match f.state {
        Sit => ("rest", 0.),
        SitFront if f.stage == Stage::Hold => ("frontRest", 0.),
        SitFront => ("front", envelope()),
        Petted if f.stage == Stage::Hold && !f.reduced => f.purr.map_or(
            ("petLean", (f.local_ms / TIMING.pet_sway as f64) % 1.),
            breath::seated,
        ),
        Petted => ("pet", envelope()),
        Loaf if f.stage == Stage::Hold => ("loafRest", 0.),
        Loaf => ("loaf", envelope()),
        LieDown => ("curl", t),
        Sleep => ("sleep", 0.),
        WakeUp => ("wake", t),
        Yawn => (if f.reduced { "quietYawn" } else { "yawn" }, t),
        Shake => ("shake", t),
        SitToStand => ("rise", t),
        Stand => ("standRest", 0.),
        Stretch => ("stretch", t),
        Start => ("start", t),
        Walk => ("walk", t),
        Stop => ("stop", t),
        StandToSit => ("sit", t),
        Turn => {
            // Each half is indexed from the corresponding rest pose to
            // the swap. The outgoing take has its own footfalls and lag.
            let swap = clip.markers[0].0[mode] as f64;
            if f.local_ms < swap {
                (
                    if f.seated_turn { "sitTurn" } else { "turn" },
                    f.local_ms / swap,
                )
            } else {
                let left = clip.duration[mode] as f64 - f.local_ms;
                (
                    if f.seated_turn {
                        "sitTurnOut"
                    } else {
                        "turnOut"
                    },
                    left / (clip.duration[mode] as f64 - swap),
                )
            }
        }
        Carried => ("lift", t),
        Dangle => ("hang", hang_phase(f)),
        Land => {
            let contact = clip.markers[0].0[mode] as f64;
            if f.local_ms < contact {
                ("lower", f.local_ms / contact)
            } else {
                (
                    "land",
                    (f.local_ms - contact) / (clip.duration[mode] as f64 - contact),
                )
            }
        }
        Crouch => {
            let down = clip.exit[mode] as f64;
            match f.stage {
                Stage::Exit => ("stalk", envelope()),
                Stage::Clip if f.local_ms > down && !f.reduced => (
                    "ready",
                    (f.local_ms - down) / (clip.duration[mode] as f64 - down),
                ),
                Stage::Clip => ("stalk", f.local_ms / down),
                _ => ("stalk", 1.),
            }
        }
        Bat => {
            let hit = clip.markers[0].0[mode] as f64;
            let phase = if f.local_ms <= hit {
                0.4 * f.local_ms / hit
            } else {
                0.4 + 0.6 * (f.local_ms - hit) / (clip.duration[mode] as f64 - hit)
            };
            ("swat", phase)
        }
        Pounce | Hug => {
            // Either action can be interrupted. Only the scheduler decides
            // whether the real ball is close enough for the hug branch.
            let (before, after) = if f.state == Pounce {
                ("spring", "miss")
            } else {
                ("cradle", "follow")
            };
            let cut = clip.markers.last().unwrap().0[0] as f64;
            if f.local_ms <= cut {
                (before, f.local_ms / cut)
            } else {
                (after, (f.local_ms - cut) / (clip.duration[0] as f64 - cut))
            }
        }
        Shy => ("shy", t),
        Peer => ("peer", t),
        Rub => ("rub", t),
        Vault => {
            let (state, ms) = f.vault_pose();
            let (track, quick) = if state == Hop {
                ("hop", 800.)
            } else {
                ("hopOut", 2000.)
            };
            (track, leap_phase(ms, quick, TIMING.clip(state).duration[0]))
        }
        Hop => ("hop", leap_phase(f.local_ms, 800., clip.duration[0])),
        Settle => ("settle", t),
        HopOut => ("hopOut", leap_phase(f.local_ms, 2000., clip.duration[0])),
        Startled if f.reduced => ("quietFlinch", t),
        Startled => ("flinch", startle_phase(f.local_ms, clip.duration[0] as f64)),
        Alarm => ("alarm", t),
        Spin => {
            let swap = clip.markers[0].0[mode] as f64;
            if f.local_ms < swap {
                ("spin", f.local_ms / swap)
            } else {
                ("spinOut", 2. - f.local_ms / swap)
            }
        }
        Dash if f.bursts => ("burst", f.local_ms / BURST_MS as f64),
        Dash if f.stage == Stage::Clip => ("bolt", bolt_phase(t)),
        Dash => ("dash", f.local_ms / BOUND_MS as f64),
        Leap if f.close => ("leap", spring_phase(t)),
        Leap => ("leap", t),
        Climb if f.stage == Stage::Clip => ("climb", (f.local_ms / STROKE_MS as f64).fract()),
        // What it does up there depends on the plow.
        Climb => ("clingOut", 0.),
        Alight => jump(f.local_ms),
        Shove => {
            let track = if f.close { "shoveNear" } else { "shove" };
            (track, f.local_ms / clip.duration[0] as f64)
        }
    }
}

/// The jump off an edge at this point of its clip. The picture is mirrored between the halves.
pub(super) fn jump(ms: f64) -> Pose {
    let clip = TIMING.clip(State::Alight);
    let [turn, end] = [clip.markers[0].0[0], clip.duration[0]].map(|ms| ms as f64);
    if ms < turn {
        ("alight", ms / turn)
    } else {
        ("alightOut", (ms - turn) / (end - turn))
    }
}

impl Cat {
    /// Once the platform has the meshes and the pigment on the GPU.
    pub fn release_mesh(&mut self) {
        if let Some(frames) = &mut self.drawing.frames {
            frames.mesh = None;
        }
    }

    pub fn set_frames(&mut self, mut frames: Option<FrameSet>) {
        if let (Some(old), Some(new)) = (&mut self.drawing.frames, &mut frames) {
            // A coat can finish loading halfway through a gesture. Transfer
            // clip phases, never the old coat's texture index or pixels.
            new.motion = std::mem::take(&mut old.motion);
        }
        if frames.is_none() {
            self.rest = None;
            self.drawing.clear();
        }
        self.drawing.frames = frames;
        self.drawing.clear_footfalls();
        self.footfall_support = None;
        self.pending_paws.clear();
    }
}

impl Drawing {
    // A paw can uncurl beneath a stationary grip. Use the actual projected
    // outline (including swing) instead of clamping a joint inside the fur.
    // Only the downhill end of each scanline can set a new low point.
    pub(super) fn keep_paws_above(&mut self, floor: f32) {
        let Some((frames, index)) = self.shown() else {
            return;
        };
        let ends = &frames.edges[index * HEIGHT * 2..][..HEIGHT * 2];
        let size = self.size.0 as f32;
        let [top, right, bottom] = [0, 1, 2].map(|i| self.vertices[i].world[1] / size);
        let dx = (right - top) / WIDTH as f32;
        let dy = (bottom - top) / HEIGHT as f32;
        let clearance = floor - self.uniforms.anchor[1];
        let mut low = clearance;
        let edge = dx.max(0.) * WIDTH as f32;
        for (y, ends) in ends.chunks_exact(2).enumerate().rev() {
            let line = top + (y + 1) as f32 * dy;
            if line + edge <= low {
                break;
            }
            if ends[0] < ends[1] {
                let x = ends[usize::from(dx > 0.)];
                low = low.max(line + dx * f32::from(x));
            }
        }
        if low > clearance {
            self.uniforms.anchor[1] = floor - low;
        }
    }

    // The snow is drawn over the resident. Hide hollows only directly under
    // grounded paws or body segments, never across open snow between legs.
    pub(super) fn crest_contact(&self) -> [[f32; 4]; 4] {
        let u = &self.uniforms;
        if u.slot >= SLOTS as u32 || self.count == 0 || u.land_t < 1. {
            return [[0.; 4]; 4];
        }
        let slot = (u.slot + 1) as f32;
        let Some((frames, index)) = self.shown() else {
            return [[0.; 4]; 4];
        };
        let spans = frames.poses[index].crest;
        let size = self.size.0 as f32;
        let start = u.anchor[0] * size + self.vertices[0].world[0];
        let dx = (self.vertices[1].world[0] - self.vertices[0].world[0]) / WIDTH as f32;
        spans.map(|[left, right, bottom]| {
            if left >= right {
                return [0.; 4];
            }
            let a = start + left * dx;
            let b = start + right * dx;
            [a.min(b), a.max(b), bottom * size, slot]
        })
    }

    /// The frames and the place of the pose among them.
    pub(super) fn shown(&self) -> Option<(&FrameSet, usize)> {
        let frames = self.frames.as_ref()?;
        Some((frames, frames.current? % frames.poses.len()))
    }

    /// A number for the picture and its cover of snow. It is stable only for the lifetime of its coat.
    pub fn preview_frame(&self) -> Option<(usize, &[u8])> {
        let frames = self.frames.as_ref()?;
        Some((frames.current?, &frames.snow))
    }

    /// Works out the picture, with `density` pixels for each of its points.
    pub fn pose(&self, density: f32, out: &mut Posed) -> Option<()> {
        let (frames, index) = self.shown()?;
        let raised = frames.current != Some(index);
        frames
            .model
            .pose(index, density, raised, self.count == 3, out);
        Some(())
    }

    /// What the GPU keeps of her, until it is released.
    pub fn mesh(&self) -> Option<&Mesh> {
        self.frames.as_ref()?.mesh.as_ref()
    }

    #[cfg(test)]
    pub(super) fn current_track(&self) -> Option<&'static str> {
        self.current_pose().map(|(track, _)| track)
    }

    #[cfg(test)]
    pub(super) fn current_pose(&self) -> Option<Pose> {
        let (frames, index) = self.shown()?;
        frames
            .tracks
            .iter()
            .find(|(_, range)| range.contains(&index))
            .map(|(&name, _)| (name, frames.poses[index].phase))
    }

    /// The solid points of the picture as it is drawn at `anchor`.
    pub(super) fn outline(&self, anchor: [f64; 2]) -> Option<Outline> {
        const _: () = assert!(WIDTH == 2 * PICTURE[0] && HEIGHT == 2 * PICTURE[1]);
        let (frames, index) = self.shown()?;
        let mut runs = &frames.solid[frames.poses[index].solid..];
        let rows = std::array::from_fn(|_| {
            let (&count, rest) = runs.split_first().unwrap_or((&0, &[]));
            let (ends, rest) = rest.split_at(usize::from(count));
            runs = rest;
            ends.chunks_exact(2)
                .flat_map(|run| run[0]..run[1])
                .fold(0, |row, x| row | 1u128 << x)
        });
        let [corner, right, down] = [0, 1, 2].map(|i| self.vertices[i].world.map(f64::from));
        let axis = |end: [f64; 2], n: usize| [0, 1].map(|i| (end[i] - corner[i]) / n as f64);
        Some(Outline {
            rows,
            corner: [0, 1].map(|i| anchor[i] + corner[i]),
            axes: [axis(right, PICTURE[0]), axis(down, PICTURE[1])],
        })
    }

    /// How far the paws have come in a pose, in the unit of its track.
    pub(super) fn travel(&self, pose: Pose) -> f32 {
        let frames = self.frames.as_ref();
        frames.map_or(0., |frames| frames.poses[frames.index(pose)].travel)
    }

    /// How much of the breath that she is drawn in is over, if she sleeps.
    pub(super) fn breath(&self) -> f64 {
        let last = self.frames.as_ref().and_then(|frames| frames.motion.last);
        last.map_or(0., |(.., pose)| breath::over(pose))
    }

    fn clear(&mut self) {
        self.count = 0;
        self.contact = play::Contact::default();
        self.parts.fill(None);
        self.carried_paws.fill(None);
    }

    pub(super) fn sample_frame(&mut self, frame: &Frame<'_>, swing: f32, landing: Option<Landing>) {
        let Some(frames) = &mut self.frames else {
            return;
        };
        if let Some(land) = landing
            && frames.motion.entering(frame)
        {
            frames.motion.reach = None;
            if land.support_lost {
                frames.start_reach(frame, land.fall_ms);
            }
        }
        frames.motion.gentle_drop = landing.is_some_and(|l| l.fall_ms <= 225.);
        frames.motion.hanging = self.grip.and_then(|grip| grip.pose);
        let (pose, swing) = frames.motion.advance(frame, swing);
        let support = frames.support(pose);
        let raised = matches!(frame.state, State::Carried | State::Dangle)
            || frame.vault_progress().is_some()
            || frame.boxed.is_some_and(|boxed| boxed.descends)
            // The captured shadow would tip with the body.
            || self.dive.is_some_and(|(fall, _)| fall.flying || fall.pitch.abs() > 0.06)
            || landing.is_some_and(|l| {
                l.progress < 1.
                    && l.from_slot == SLOTS as u32
                    && (l.progress > 0. || !frames.reaching())
            });
        let sign = frame.facing.sign() as f32;
        let contacts = self.grip.map(|grip| {
            grip.contacts(frame.state)
                .map(|(pose, sign)| frames.poses[frames.index(pose)].middle(sign, frame.state))
        });
        let Some(c) = frames.select(pose, raised) else {
            if let Some(source) = frames.source {
                source.fail("invalid frame stream");
            }
            self.frames = None;
            self.clear();
            return;
        };
        if let (Some(grip), Some(contacts)) = (self.grip, contacts) {
            let body = [c.chest(sign), c.middle(sign, frame.state)];
            let lane = self.uniforms.anchor;
            self.uniforms.anchor = grip.anchor(frame, lane, c.travel, body, contacts);
        }
        // Snap the visual root to the same instant as the feet. The scheduler
        // still advances continuously between captures at every display rate.
        if matches!(frame.state, State::Start | State::Walk | State::Stop) {
            let shown = TIMING.gait_distance(frame.state, c.phase);
            self.uniforms.anchor[0] += sign * (shown - frame.stride) as f32;
        }
        if frame.state == State::Pounce {
            self.uniforms.anchor[0] += sign * c.travel * TIMING.branch_dx as f32 * frame.root_scale;
        }
        if frame.state == State::Startled && pose.0 == "flinch" {
            let t = (c.phase as f32 / 0.3).min(1.);
            self.uniforms.anchor[0] +=
                sign * TIMING.startle_dx as f32 * frame.root_scale * t * t * (3. - 2. * t);
        }
        let (sin, cos) = swing.to_radians().sin_cos();
        let [px, py] = c.centers[1];
        let world = |[x, y]: [f32; 2]| {
            let dx = (x - px) * sign;
            let dy = y - py;
            // Undo the camera's tail clearance locally. Changing the actual
            // anchor here would also move the target detection radius.
            [
                (px - c.shift) * sign + cos * dx - sin * dy,
                py + sin * dx + cos * dy,
            ]
        };
        let centers = c.centers.map(world);
        self.parts = c.parts(centers).map(Some);
        self.contact = play::Contact::from_centers(centers);
        if matches!(
            pose.0,
            "swat" | "lowSwat" | "spring" | "miss" | "cradle" | "shove" | "shoveNear"
        ) {
            self.contact.socket = Some(world(c.socket));
        }
        if frame.state == State::Hug && pose.0 == "cradle" && pose.1 < 1. {
            self.contact.insert = Some(12);
        }
        let paws = c.feet.map(world);
        if self.dive.is_some() {
            // The lowest paw stays as high as in the level pose, however far the body tips.
            let lowest =
                |feet: &[[f32; 2]; 4]| feet.iter().fold(f32::MIN, |y, foot| y.max(foot[1]));
            self.uniforms.anchor[1] -= lowest(&paws) - lowest(&c.feet);
        }
        if self.uniforms.slot < SLOTS as u32
            && landing.is_none()
            && matches!(
                pose.0,
                "start" | "walk" | "stop" | "bolt" | "burst" | "dash"
            )
        {
            self.footfalls
                .sample(frame.facing, self.uniforms.anchor[0], paws, c.weights);
        } else {
            self.footfalls = Footfalls::default();
        }
        // The tips of the curled boots extend below the seated sole.
        let curled = match pose {
            ("hang" | "hangHalf" | "hangShut", _) => 1.,
            ("lift" | "extend", phase) => phase as f32,
            _ => 0.,
        };
        self.carried_paws = paws.map(|[x, y]| {
            matches!(frame.state, State::Carried | State::Dangle)
                .then_some([x, y + 2.1 + 1.7 * curled])
        });
        if let Some((probes, weights)) = support {
            self.uniforms.paws = probes.map(|x| sign * x);
            self.uniforms.weights = weights;
        } else {
            self.uniforms.paws = paws.map(|p| p[0]);
            self.uniforms.weights = c.weights;
        }
        self.snow_bounds = [centers[0], centers[2]]
            .map(|[x, y]| Rect::new(f64::from(x) - 12., f64::from(y) - 16., 24., 12.));

        self.release = dusting::Release::new(
            frame,
            &TIMING,
            self.uniforms.dusting,
            [c.centers[0], c.centers[2]]
                .map(|[x, y]| [WIDTH as f32 * 0.5 + 2. * x, 2. * (BASE + y)]),
        );
        let dusting = self.release.remaining;
        let size = self.size.0 as f32;
        let layers = if pose.0 == "cradle" { 3 } else { 2 };
        for layer in 0..layers {
            let first = layer * 4;
            for (i, [x, y]) in [
                [0., 0.],
                [WIDTH as f32, 0.],
                [0., HEIGHT as f32],
                [WIDTH as f32, HEIGHT as f32],
            ]
            .into_iter()
            .enumerate()
            {
                let corner = world([x * 0.5 - WIDTH as f32 * 0.25, y * 0.5 - BASE]);
                self.vertices[first + i] = Vertex {
                    world: corner.map(|v| v * size),
                    atlas: [x / WIDTH as f32, y / HEIGHT as f32],
                    opacity: if layer == 1 { dusting } else { 1. },
                    feather: if layer == 1 { 1. } else { 0. },
                };
            }
        }
        self.count = layers;
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    fn held(state: State) -> Frame<'static> {
        Frame {
            state,
            stage: Stage::Hold,
            local_ms: 0.,
            facing: Facing::Right,
            seated_turn: false,
            travel: 0.,
            stride: 0.,
            root_scale: 1.,
            close: false,
            bursts: false,
            glance: 1.,
            x: 96.,
            on_dock: false,
            boxed: None,
            reduced: false,
            beat: None,
            purr: None,
            next_change_ms: None,
            events: &[],
        }
    }

    #[test]
    fn all_scheduled_gestures_have_captures_for_their_posture() {
        for b in TIMING.beats {
            for &state in b.states.iter().chain(b.working_states) {
                let mut f = held(state);
                for (mode, duration) in b.duration.into_iter().enumerate() {
                    f.reduced = mode == 1;
                    f.beat = Some((b.beat, duration as f64 / 2.));
                    if duration == 0 {
                        assert!(reaction(&f).is_none());
                    } else {
                        let (track, u) = reaction(&f).unwrap();
                        assert!(TRACKS.contains(&track) && (0. ..=1.).contains(&u));
                        f.stage = Stage::Exit;
                        assert_eq!(reaction(&f), None);
                        f.stage = Stage::Hold;
                    }
                }
            }
        }
        for state in [State::Sit, State::SitFront] {
            let mut f = held(state);
            f.beat = Some((Beat::HeadGlance, 510.));
            f.glance = -0.75;
            let (left, turn) = sample(&f);
            assert!(left.ends_with("Left"));
            assert_eq!(turn, 0.75);
            f.glance = 0.5;
            let (right, turn) = sample(&f);
            assert!(right.ends_with("Right"));
            assert_eq!(turn, 0.5);
        }
    }

    #[test]
    fn carried_blink_keeps_sway_phase_even_at_low_refresh_rates() {
        let mut f = held(State::Dangle);
        for reduced in [false, true] {
            f.reduced = reduced;
            let duration = TIMING.beats[Beat::Blink as usize].duration[reduced as usize];
            for fps in [15, 20, 30, 60] {
                let tick = 1000. / fps as f64;
                for offset in 0..tick.ceil() as u32 {
                    let mut ms = f64::from(offset);
                    let mut closed = false;
                    while ms < duration as f64 {
                        f.local_ms = 4700. + ms;
                        f.beat = None;
                        let plain = sample(&f);
                        f.beat = Some((Beat::Blink, ms));
                        let (track, phase) = sample(&f);
                        assert_eq!(phase, plain.1);
                        closed |= track == "hangShut";
                        ms += tick;
                    }
                    assert!(closed, "{fps} Hz, offset {offset}");
                }
            }
        }
    }

    #[test]
    fn interruption_uses_the_body_under_the_gesture() {
        use State::*;
        for (state, beat, next, expected) in [
            (Loaf, Beat::Blink, Petted, "loaf"),
            (SitFront, Beat::EarTwitch, Carried, "front"),
            (Crouch, Beat::TailTip, Bat, "lowSwat"),
            (Sleep, Beat::SleepSigh, Startled, "wake"),
            (Sleep, Beat::SleepSigh, Carried, "wake"),
            (Stand, Beat::Blink, Crouch, "standStalk"),
        ] {
            let mut f = held(state);
            f.beat = Some((beat, 100.));
            let mut motion = Motion::default();
            motion.advance(&f, 0.);
            f.state = next;
            f.stage = Stage::Clip;
            f.beat = None;
            assert_eq!(motion.advance(&f, 0.).0.0, expected);
        }
    }

    #[test]
    fn looking_away_does_not_snap_the_head_or_delay_a_swat() {
        let mut motion = Motion::default();
        let mut f = held(State::Sit);
        f.beat = Some((Beat::HeadGlance, 530.));
        let looking = motion.advance(&f, 0.).0;
        f.state = State::Bat;
        f.stage = Stage::Clip;
        f.beat = None;
        assert_eq!(motion.advance(&f, 0.).0, looking);
        f.local_ms = 65.;
        let (clip, level) = motion.advance(&f, 0.).0;
        assert_eq!(clip, looking.0);
        assert!(level > 0. && level < looking.1);
        f.local_ms = TIMING.clip(State::Bat).markers[0].0[0] as f64;
        let contact = motion.advance(&f, 0.).0;
        assert_eq!(contact, sample(&f));
        assert_eq!(contact.0, "swat");
        assert!((contact.1 - 0.4).abs() < f64::EPSILON);
    }

    #[test]
    fn pivot_keeps_its_side_at_the_cue_and_on_interruption() {
        use State::*;
        for seated in [false, true] {
            let (incoming, outgoing) = if seated {
                ("sitTurn", "sitTurnOut")
            } else {
                ("turn", "turnOut")
            };
            for mode in 0..2 {
                let clip = TIMING.clip(Turn).for_posture(seated);
                let swap = clip.markers[0].0[mode] as f64;
                let mut f = held(Turn);
                f.seated_turn = seated;
                f.stage = Stage::Clip;
                f.reduced = mode == 1;
                for (when, part) in [
                    (0., incoming),
                    (swap - 1., incoming),
                    (swap, outgoing),
                    (swap + 1., outgoing),
                    (swap * 1.6, outgoing),
                ] {
                    f.local_ms = when;
                    let pose = sample(&f);
                    assert_eq!(pose.0, part);
                    if (when - swap).abs() < 2. {
                        assert!(pose.1 >= 0.998);
                    }
                    for state in [Carried, Petted, Startled, Land] {
                        let mut motion = Motion::default();
                        let shown = motion.advance(&f, 0.);
                        let mut next = Frame {
                            state,
                            local_ms: 0.,
                            ..f
                        };
                        assert_eq!(motion.advance(&next, 0.), shown, "{pose:?} -> {state:?}");
                        let duration = TIMING.clip(state).duration[mode] as f64;
                        for step in 1..=60 {
                            next.local_ms = duration * step as f64 / 60.;
                            let (track, amount) = motion.advance(&next, 0.).0;
                            assert!((0. ..=1.).contains(&amount));
                            assert!(
                                !matches!(track, "turn" | "turnOut" | "sitTurn" | "sitTurnOut")
                                    || track == part
                            );
                        }
                        let expected = if !seated && state == Land {
                            ("cushion", 1.)
                        } else {
                            sample(&next)
                        };
                        assert_eq!(motion.advance(&next, 0.).0, expected);
                    }
                }
                let mut motion = Motion::default();
                f.local_ms = clip.duration[mode] as f64 - 1.;
                motion.advance(&f, 0.);
                f.state = Crouch;
                f.local_ms = 0.;
                assert_eq!(
                    motion.advance(&f, 0.).0.0,
                    if seated { "stalk" } else { "standStalk" }
                );
            }
        }
    }

    #[test]
    fn pickup_between_the_facing_marker_and_the_next_draw_keeps_the_new_side() {
        use effects_core::cat::OneShot;
        for seated in [false, true] {
            let mut f = held(State::Turn);
            f.stage = Stage::Clip;
            f.seated_turn = seated;
            let marker = TIMING.clip(State::Turn).for_posture(seated).markers[0].0[0];
            f.local_ms = marker as f64 - 30.;
            let mut motion = Motion::default();
            motion.advance(&f, 0.);
            let swaps = [OneShot {
                at_ms: marker,
                cue: Cue::SwapFacing,
                ball: None,
            }];
            let pickup = Frame {
                state: State::Carried,
                local_ms: 0.,
                facing: f.facing.reverse(),
                seated_turn: false,
                events: &swaps,
                ..f
            };
            let outgoing = if seated { "sitTurnOut" } else { "turnOut" };
            assert_eq!(motion.advance(&pickup, 0.).0, (outgoing, 1.));
            let next = Frame {
                local_ms: 50.,
                events: &[],
                ..pickup
            };
            let (id, amount) = motion.advance(&next, 0.).0;
            assert_eq!(id, outgoing);
            assert!(amount < 1.);
        }
    }

    #[test]
    fn interrupted_look_or_flake_reaches_the_pivot_on_time() {
        for beat in [Beat::HeadGlance, Beat::CatchFlake] {
            let mut motion = Motion::default();
            let mut f = held(State::Sit);
            f.beat = Some((beat, TIMING.beats[beat as usize].duration[0] as f64 * 0.42));
            let first = motion.advance(&f, 0.);
            f.beat = None;
            f.state = State::Turn;
            f.seated_turn = true;
            f.stage = Stage::Clip;
            assert_eq!(motion.advance(&f, 0.), first);
            let swap = TIMING.clip(f.state).for_posture(true).markers[0].0[0] as f64;
            f.local_ms = swap - 1.;
            let (track, at) = motion.advance(&f, 0.).0;
            assert_eq!(track, "sitTurn");
            assert!(at > 0.997);
            f.local_ms = swap;
            assert_eq!(motion.advance(&f, 0.).0, ("sitTurnOut", 1.));
        }
    }

    #[test]
    fn turning_back_mid_fold_does_not_jump_to_the_last_frame() {
        for state in [State::Loaf, State::SitFront] {
            for mode in 0..2 {
                let clip = TIMING.clip(state);
                for at in [0.1, 0.47, 0.95] {
                    let mut motion = Motion::default();
                    let mut f = held(state);
                    f.reduced = mode == 1;
                    f.stage = Stage::Clip;
                    f.local_ms = clip.duration[mode] as f64 * at;
                    let (track, mut position) = motion.advance(&f, 0.).0;
                    f.stage = Stage::Exit;
                    for tick in 0..=60 {
                        f.local_ms = tick as f64 * clip.exit[mode] as f64 / 60.;
                        let (name, next) = motion.advance(&f, 0.).0;
                        assert_eq!(track, name);
                        assert!(
                            (0.0..=0.017).contains(&(position - next)),
                            "{state:?} {position} to {next}"
                        );
                        position = next;
                    }
                    assert_eq!(position, 0.);
                }
            }
        }
    }

    #[test]
    fn interrupted_steps_keep_the_same_support_until_the_seat_takes_over() {
        use State::*;
        for (state, track) in [
            (Start, "plantStart"),
            (Walk, "plantWalk"),
            (Stop, "plantStop"),
            (StandToSit, "sit"),
            (Stretch, "stretch"),
            (Shy, "shy"),
            (Peer, "peer"),
            (Rub, "rub"),
            (Settle, "settle"),
        ] {
            for mode in 0..2 {
                for at in [0.01, 0.23, 0.5, 0.73, 0.99] {
                    let mut f = held(state);
                    f.stage = Stage::Clip;
                    f.local_ms = TIMING.clip(state).duration[mode] as f64 * at;
                    f.reduced = mode == 1;
                    for next in [Petted, Carried, Startled, Land] {
                        let mut motion = Motion::default();
                        let first = motion.advance(&f, 0.);
                        let mut target = Frame {
                            state: next,
                            local_ms: 0.,
                            ..f
                        };
                        assert_eq!(motion.advance(&target, 0.), first);
                        let mut seen = false;
                        for i in 1..=100 {
                            target.local_ms =
                                TIMING.clip(next).duration[mode] as f64 * i as f64 / 100.;
                            let (pose, _) = motion.advance(&target, 0.);
                            assert!((0. ..=1.).contains(&pose.1));
                            seen |= pose.0 == track;
                            if next == Carried && i == 14 {
                                let mut drop = Frame {
                                    state: Land,
                                    local_ms: 0.,
                                    ..target
                                };
                                let mut release = Motion {
                                    last: motion.last,
                                    ..Motion::default()
                                };
                                assert_eq!(release.advance(&drop, 0.).0, pose);
                                drop.local_ms = TIMING.clip(Land).duration[mode] as f64;
                                let (end, u) = release.advance(&drop, 0.).0;
                                assert!(matches!(end, "land" | "cushion" | "absorb" | "softLand"));
                                assert_eq!(u, 1.);
                            }
                        }
                        assert!(seen || at > 0.95 || at < 0.05, "{state:?} {at} {next:?}");
                        assert_eq!(motion.advance(&target, 0.).0, sample(&target));
                    }
                }
            }
        }
    }

    #[test]
    fn picking_up_or_releasing_a_curl_starts_from_the_visible_frame() {
        use State::*;
        for mode in 0..2 {
            for (from, next) in [
                (LieDown, Carried),
                (LieDown, Startled),
                (LieDown, Land),
                (WakeUp, Petted),
                (WakeUp, Land),
                (Loaf, Land),
            ] {
                for progress in [0.1, 0.5, 0.95] {
                    let mut motion = Motion::default();
                    let mut f = held(from);
                    f.stage = Stage::Clip;
                    f.reduced = mode == 1;
                    f.local_ms = TIMING.clip(from).duration[mode] as f64 * progress;
                    let start = motion.advance(&f, 0.);
                    f.state = next;
                    f.local_ms = 0.;
                    assert_eq!(motion.advance(&f, 0.), start, "{from:?} to {next:?}");
                    if next == Carried {
                        f.local_ms = 40.;
                        let held = motion.advance(&f, 0.);
                        f.state = Land;
                        f.local_ms = 0.;
                        assert_eq!(motion.advance(&f, 0.), held, "quick release");
                    }
                    f.local_ms = TIMING.clip(f.state).duration[mode] as f64;
                    assert_eq!(motion.advance(&f, 0.).0, sample(&f));
                }
            }
        }
    }

    #[test]
    fn a_stroke_during_the_fold_waits_for_cheek_contact() {
        let mut motion = Motion::default();
        let mut f = held(State::LieDown);
        f.stage = Stage::Clip;
        let delay = TIMING.clip(State::LieDown).duration[0] as f64 / 2.;
        f.local_ms = delay;
        motion.advance(&f, 0.);
        let mut sleep = held(State::Sleep);
        for ms in [0., delay, delay + 1600., delay + 3200.] {
            sleep.local_ms = ms;
            sleep.beat = (ms < 3200.).then_some((Beat::SleepSigh, ms));
            let result = motion.advance(&sleep, 0.).0;
            assert_eq!(
                result,
                if ms < delay {
                    ("curl", 0.5)
                } else if ms < delay + 3200. {
                    ("sleepSigh", (ms - delay) / 3200.)
                } else {
                    ("sleep", 0.)
                }
            );
        }
    }

    pub(in crate::cat) fn corrupt_rest() -> FrameSet {
        let mut data = testing::fixture();
        let key = testing::fixture_frames().poses[1].stream.start;
        data[key + 19] ^= 1;
        FrameSet::parse(data, CatCoat::Ginger).unwrap()
    }

    #[test]
    fn random_seeks_use_one_clean_reference_for_both_shadow_keys() {
        let mut set = testing::fixture_frames();
        for (t, raised, value) in [
            (1., false, 92),
            (0., true, 93),
            (0.5, false, 93),
            (1., true, 92),
            (1., false, 92),
        ] {
            set.select(("rest", t), raised).unwrap();
            let key = set.index(("rest", t)) + usize::from(raised) * set.poses.len();
            assert_eq!(set.current, Some(key));
            assert_eq!(set.snow[..4], [value; 4]);
        }
    }

    #[test]
    fn resting_contact_follows_the_captured_pose_and_releases_only_once() {
        let mut drawing = Drawing {
            frames: Some(testing::fixture_frames()),
            ..Drawing::default()
        };
        let slot = PawSlot::Window(27);
        for facing in [Facing::Right, Facing::Left] {
            let mut seated_width = 0.;
            for state in [State::Sit, State::SitFront, State::Loaf, State::Sleep] {
                let mut frame = held(state);
                frame.facing = facing;
                drawing.update(&frame, 144.);
                let mut pending = None;
                let mut prints = PawPrints::default();
                for now in [100, 1_000, 10_100] {
                    rest::update(&mut pending, &frame, now, Some(slot), &drawing, &mut prints);
                    assert!(prints.is_empty());
                }
                let moved = 18.;
                pending.as_mut().unwrap().anchor += moved;
                frame.state = State::Carried;
                for now in [10_200, 10_300] {
                    rest::update(&mut pending, &frame, now, None, &drawing, &mut prints);
                }
                let mut marks = prints.into_iter();
                let mark = marks.next().unwrap();
                let Impression::Rest { radius, depth } = mark.shape else {
                    panic!()
                };
                assert_eq!(mark.slot, slot);
                assert_eq!(depth, 0.9);
                let anchor = drawing.uniforms.anchor[0] + moved;
                let covers = |x: f32| (mark.x - anchor - x).abs() <= radius + 0.001;
                let hip = drawing.parts[2].unwrap();
                assert!(covers((hip.center[0] - hip.axes[0]) as f32));
                assert!(covers((hip.center[0] + hip.axes[0]) as f32));
                if matches!(state, State::Sit | State::SitFront) {
                    for index in [0, 2] {
                        let paw = marks.next().unwrap();
                        assert_eq!(paw.x, anchor + drawing.uniforms.paws[index]);
                        assert_eq!(paw.slot, slot);
                    }
                    if state == State::Sit {
                        seated_width = radius;
                    }
                } else {
                    let chest = drawing.parts[1].unwrap();
                    assert!(covers((chest.center[0] - chest.axes[0]) as f32));
                    assert!(covers((chest.center[0] + chest.axes[0]) as f32));
                    assert!(radius > seated_width);
                }
                assert!(marks.next().is_none());
            }
        }
    }

    #[test]
    fn changing_coat_retains_the_step_and_its_support() {
        testing::require_cat_frames!();
        let snow = Snow::new(256., 144., effects_core::DENSITIES[0].1, 60.);
        let mut cat = Cat::new(17, &snow, CatTiming::default());
        cat.set_frames(Some(testing::load_coat(CatCoat::Black)));
        let mut f = held(State::Walk);
        f.stage = Stage::Clip;
        f.local_ms = 392.;
        cat.drawing.update(&f, 144.);
        f.state = State::Petted;
        let (mut before, mut after) = (Posed::default(), Posed::default());
        for (coat, elapsed) in [
            (CatCoat::White, 41.),
            (CatCoat::Ginger, 85.),
            (CatCoat::Grey, 185.),
        ] {
            f.local_ms = elapsed;
            cat.drawing.update(&f, 144.);
            let index = cat.drawing.preview_frame().unwrap().0;
            cat.drawing.pose(2., &mut before);
            let u = &cat.drawing.uniforms;
            let contact = (u.paws, u.weights);
            cat.set_frames(Some(testing::load_coat(coat)));
            assert!(cat.drawing.preview_frame().is_none());
            cat.drawing.update(&f, 144.);
            let next = cat.drawing.preview_frame().unwrap().0;
            assert_eq!(index, next, "{coat:?} changed the pose");
            cat.drawing.pose(2., &mut after);
            assert!(before.bones == after.bones && before.moves == after.moves);
            assert!(before != after, "still showing the previous coat");
            let u = &cat.drawing.uniforms;
            assert_eq!((u.paws, u.weights), contact);
        }
    }

    #[test]
    fn captured_steps_keep_the_body_level_over_a_snow_ridge() {
        testing::require_cat_frames!();
        let snow = Snow::new(256., 144., effects_core::DENSITIES[0].1, 60.);
        let mut drawing = Drawing {
            frames: Some(testing::load_coat(CatCoat::Black)),
            ..Drawing::default()
        };
        let banks: Vec<_> = (0..21)
            .map(|j| {
                let mut bed = Bed::default();
                let edge = (108. / COL_W) as usize + j;
                bed.rows[0][edge..].fill(10 * crate::FIXED as u32);
                bed
            })
            .collect();
        let heights = |drawing: &Drawing| -> [f32; 21] {
            std::array::from_fn(|j| banks[j].cat_lift(&drawing.uniforms, &snow))
        };
        let vertical_step = |a: [f32; 21], b: [f32; 21]| {
            a.into_iter()
                .zip(b)
                .map(|(x, y)| (x - y).abs())
                .fold(0_f32, f32::max)
        };
        // The rear paws gain weight after the front paws touch. A ridge
        // under one heel must not kick the whole body back into the air.
        for reduced in [false, true] {
            let mode = reduced as usize;
            let clip = TIMING.clip(State::Land);
            let mut f = Frame {
                x: 128.,
                reduced,
                ..held(State::Dangle)
            };
            drawing.update(&f, 144.);
            f.state = State::Land;
            f.stage = Stage::Clip;
            let contact = clip.markers[0].0[mode] as f64;
            let mut last = None;
            for i in 0..=30 {
                f.local_ms = contact + (clip.duration[mode] as f64 - contact) * f64::from(i) / 30.;
                drawing.update(&f, 144.);
                let current = heights(&drawing);
                if let Some(previous) = last.replace(current) {
                    assert!(
                        vertical_step(previous, current) < 0.01,
                        "contact {reduced} {i}"
                    );
                }
            }
            drawing.update(
                &Frame {
                    x: 128.,
                    reduced,
                    ..held(State::Stand)
                },
                144.,
            );
            assert!(vertical_step(last.unwrap(), heights(&drawing)) < 0.01);
        }
        for state in [
            State::Turn,
            State::SitFront,
            State::SitToStand,
            State::StandToSit,
            State::Loaf,
            State::LieDown,
            State::WakeUp,
        ] {
            let mut worst = 0.0_f32;
            for seated in [true, false] {
                if state != State::Turn && !seated {
                    continue;
                }
                let clip = TIMING.clip(state).for_posture(seated);
                for mode in 0..2 {
                    let duration = clip.duration[mode] as f64;
                    let mut f = held(state);
                    f.stage = Stage::Clip;
                    f.seated_turn = seated;
                    f.x = 128.;
                    f.reduced = mode == 1;
                    let mut last = None;
                    for n in 0..=(duration * 0.06).ceil() as usize {
                        f.local_ms = (n as f64 * 1000. / 60.).min(duration);
                        f.facing = if state == State::Turn
                            && f.local_ms >= clip.markers[0].0[mode] as f64
                        {
                            Facing::Left
                        } else {
                            Facing::Right
                        };
                        drawing.update(&f, 144.);
                        let current = heights(&drawing);
                        if let Some(previous) = last.replace(current) {
                            worst = worst.max(vertical_step(previous, current));
                        }
                    }
                }
            }
            println!("{state:?} peak vertical step {worst:.3} pt");
            assert!(worst < 0.75, "{state:?} {worst}");
        }

        // Stop the root at every gait frame and check the weight transfer
        // to the four-paw stance. No screen displacement during a stroke.
        let mut peak = 0_f32;
        for (state, samples) in [(State::Start, 40), (State::Walk, 80), (State::Stop, 40)] {
            for i in 0..=samples {
                let mut f = held(state);
                f.stage = Stage::Clip;
                f.x = 128.;
                let t = i as f64 / samples as f64;
                f.local_ms = TIMING.clip(state).duration[0] as f64 * t;
                f.stride = TIMING.gait_distance(state, t);
                drawing.update(&f, 144.);
                let mut last = heights(&drawing);
                f.state = State::Petted;
                f.stride = 0.;
                for j in 0..=9 {
                    f.local_ms = TIMING.clip(State::Petted).duration[0] as f64 * j as f64 * 0.0325;
                    drawing.update(&f, 144.);
                    let current = heights(&drawing);
                    peak = peak.max(vertical_step(last, current));
                    last = current;
                }
            }
        }
        println!("Gather peak vertical step {peak:.3} pt");
        assert!(peak < 0.75, "interrupted stride {peak}");
    }

    #[test]
    fn invalid_captures_cannot_escape_a_frame_or_introduce_nan_contacts() {
        let parse = |data: Vec<u8>| FrameSet::parse(data, CatCoat::Ginger);
        let data = testing::fixture();
        let set = parse(data.clone()).unwrap();
        // Where each packed section begins, and where the covers of snow do.
        let first = set.poses[0].stream.start;
        let mut sections = vec![];
        let mut at = FrameSet::SIGNATURE.len();
        while at < first {
            sections.push(at);
            at += 8 + u32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as usize;
        }
        assert_eq!((at, sections.len()), (first, 21));
        for (i, &at) in sections.iter().enumerate() {
            for n in [at, at + 4, at + 8, at + 9] {
                assert!(parse(data[..n].to_vec()).is_none());
            }
            let mut bad = data.clone();
            bad[at..at + 4].fill(255);
            assert!(parse(bad).is_none(), "section {i}");
            // The pictures of the other coats are only passed over.
            let mut bad = data.clone();
            bad[at + 4..at + 8].fill(255);
            assert_eq!(parse(bad).is_none(), !(14..20).contains(&i), "section {i}");
        }
        for n in [0, 7, first, data.len() - 1] {
            assert!(parse(data[..n].to_vec()).is_none());
        }
        // A part must not look for its shapes beyond the last one.
        let (table, after) = (sections[7], sections[8]);
        let parts = miniz_oxide::inflate::decompress_to_vec_zlib(&data[table + 8..after]);
        let mut parts = parts.unwrap();
        for part in parts.chunks_exact_mut(128) {
            part[44..48].copy_from_slice(&9999_u32.to_le_bytes());
        }
        let bad = [&data[..table], &testing::section(&parts), &data[after..]].concat();
        assert!(parse(bad).is_none());
        // Any number of a pose that could carry her off the picture.
        let end = sections[2];
        let metadata = miniz_oxide::inflate::decompress_to_vec_zlib(&data[sections[1] + 8..end]);
        let metadata = metadata.unwrap();
        for i in 0..METADATA {
            for bad in [f32::NAN, f32::INFINITY, -65., 225.] {
                let mut metadata = metadata.clone();
                metadata[4 * i..4 * i + 4].copy_from_slice(&bad.to_le_bytes());
                let packed = testing::section(&metadata);
                let bad = [&data[..sections[1]], &packed, &data[end..]].concat();
                assert!(parse(bad).is_none(), "number {i}");
            }
        }
        let key = set.poses[1].stream.start;
        let mut cycle = data.clone();
        cycle[key] = 0;
        assert!(parse(cycle).is_none());
        for start in [set.poses[0].stream.start, key] {
            let mut broken = data.clone();
            broken[start + 19] ^= 1;
            let mut set = parse(broken).unwrap();
            assert!(set.select(("wake", 0.), false).is_some());
            assert!(set.select(("rest", 0.), false).is_none());
            assert!(set.current.is_none());
            assert!(set.select(("wake", 0.), false).is_some());
            assert_eq!(set.select(("rest", 1.), false).is_none(), start == key);
        }
    }

    #[test]
    fn interrupted_flake_retracts_without_rewinding_snow_or_delaying_ball_contact() {
        for from in [
            ("flake", 0.32),
            ("flakeLift", 0.67),
            ("flake", 0.6),
            ("flake", 0.91),
        ] {
            assert_eq!(withdraw_flake(from, ("pet", 0.)), from);
            let first = withdraw_flake(from, ("pet", 0.03));
            let second = withdraw_flake(from, ("pet", 0.12));
            if from.0 == "flake" && from.1 > 0.4 {
                assert_eq!(first.0, "flake");
                assert!(from.1 <= first.1 && first.1 < second.1);
            } else {
                assert_eq!(first.0, "flakeLift");
                assert!(first.1 > second.1);
            }
            for target in [("swat", 0.4), ("lift", 1.), ("pet", 1.), ("flinch", 1.)] {
                assert_eq!(withdraw_flake(from, target), target);
            }
        }
    }

    #[test]
    fn interruption_in_the_air_leaves_the_contact_shadow_on_the_ground() {
        testing::require_cat_frames!();
        let mut frames = testing::load_coat(CatCoat::Black);
        for pose in [
            ("walk", 0.3),
            ("plantWalk", 0.4),
            ("curl", 0.6),
            ("rest", 0.),
        ] {
            frames.select(pose, false).unwrap();
            let index = frames.current;
            let ground = frames.posed(pose, false);
            frames.select(pose, true).unwrap();
            assert_ne!(index, frames.current);
            let mut raised = frames.posed(pose, true);
            assert!(ground.shadows > 0 && raised.pads.is_empty());
            raised.pads.clone_from(&ground.pads);
            raised.shadows = ground.shadows;
            raised.frame.as_mut().unwrap().ice[3] = ground.shadows as f32;
            assert!(raised == ground, "{pose:?}");
            frames.select(pose, false).unwrap();
            assert_eq!(index, frames.current);
        }
    }

    #[test]
    fn every_grip_descends_from_its_own_sample_and_commits_at_contact() {
        let clip = TIMING.clip(State::Land);
        for (id, count) in [
            ("lift", 22),
            ("hang", 54),
            ("hangHalf", 54),
            ("hangShut", 54),
        ] {
            for i in 0..=count {
                let grip = (id, f64::from(i) / f64::from(count));
                let state = if id == "lift" {
                    State::Carried
                } else {
                    State::Dangle
                };
                for reduced in [false, true] {
                    let mut motion = Motion {
                        last: Some((state, Stage::Clip, grip)),
                        tilt: -3.,
                        ..Motion::default()
                    };
                    let mut f = Frame {
                        stage: Stage::Clip,
                        reduced,
                        ..held(State::Land)
                    };
                    assert_eq!(motion.advance(&f, 0.), (grip, -3.));
                    let contact = clip.markers[0].0[reduced as usize] as f64;
                    for k in 1..=15 {
                        f.local_ms = f64::from(k) * contact / 16.;
                        let ((id, t), angle) = motion.advance(&f, 0.);
                        assert!(matches!(id, "lower" | "fallLift" | "fallHang"));
                        assert!((0. ..=1.).contains(&t) && (-3. ..=0.).contains(&angle));
                    }
                    let landing = if reduced { "softLand" } else { "absorb" };
                    f.local_ms = contact;
                    assert_eq!(motion.advance(&f, 0.), ((landing, 0.), 0.));
                    f.reduced = !reduced;
                    f.local_ms = clip.duration[f.reduced as usize] as f64;
                    assert_eq!(motion.advance(&f, 0.), ((landing, 1.), 0.));
                }
            }
        }
    }

    #[test]
    fn picking_up_mid_gesture_starts_from_the_displayed_pose() {
        for id in [
            "petLean",
            "yawn",
            "ready",
            "shake",
            "swat",
            "lowSwat",
            "cradle",
            "follow",
            "unclasp",
            "flinch",
            "quietFlinch",
            "slowBlink",
        ] {
            for i in 0..=20 {
                let source = (id, f64::from(i) / 20.);
                let mut motion = Motion {
                    last: Some((State::Sit, Stage::Hold, source)),
                    ..Motion::default()
                };
                let mut f = Frame {
                    stage: Stage::Clip,
                    ..held(State::Carried)
                };
                assert_eq!(motion.advance(&f, 8.), (source, 0.));
                for n in 1..=60 {
                    f.local_ms = TIMING.clip(f.state).duration[0] as f64 * f64::from(n) / 60.;
                    let ((clip, t), _) = motion.advance(&f, 8.);
                    assert!((0. ..=1.).contains(&t), "{source:?} {clip} {t}");
                }
                assert_eq!(motion.advance(&f, 8.), (("lift", 1.), 8.));
            }
        }
    }

    #[test]
    fn interrupted_clips_keep_the_pose_and_release_swing() {
        let snow = Snow::new(256., 144., effects_core::DENSITIES[0].1, 30.);
        let mut cat = Cat::new(17, &snow, CatTiming::default());
        let mut f = Frame {
            events: &[],
            ..cat.step(&snow, None, &Visit::default(), &Plow::default())
        };
        for reduced in [false, true] {
            let mut motion = Motion::default();
            f.reduced = reduced;
            f.stage = Stage::Clip;
            for (from, to) in [
                (State::Loaf, State::Petted),
                (State::SitFront, State::Carried),
                (State::LieDown, State::Sleep),
                (State::Carried, State::Land),
            ] {
                f.state = from;
                f.local_ms = TIMING.clip(from).duration[reduced as usize] as f64 / 2.;
                let before = motion.advance(&f, 0.);
                f.state = to;
                f.local_ms = 0.;
                assert_eq!(motion.advance(&f, 0.), before, "{from:?} -> {to:?}");
            }
            f.state = State::Sit;
            motion.advance(&f, 0.);
            f.state = State::Crouch;
            f.local_ms = TIMING.clip(State::Crouch).exit[reduced as usize] as f64 / 3.;
            let before = motion.advance(&f, 0.);
            f.stage = Stage::Exit;
            f.local_ms = 0.;
            assert_eq!(motion.advance(&f, 0.), before);
            f.stage = Stage::Clip;
            f.state = State::Sleep;
            motion.advance(&f, 0.);
            f.state = State::Startled;
            assert_eq!(motion.advance(&f, 0.).0, ("wake", 0.));
            f.state = State::Dangle;
            motion.advance(&f, -4.);
            f.state = State::Land;
            assert_eq!(motion.advance(&f, 0.).1, -4.);
            let contact = TIMING.clip(State::Land).markers[0].0[reduced as usize];
            f.local_ms = contact as f64 / 2.;
            assert_eq!(motion.advance(&f, 0.).1, -2.);
            f.local_ms = contact as f64;
            assert_eq!(motion.advance(&f, 0.).1, 0.);
        }
    }

    #[test]
    fn the_pointer_can_reach_a_crouching_tail_even_on_a_heap() {
        testing::require_cat_frames!();
        let mut snow = Snow::new(256., 144., effects_core::DENSITIES[0].1, 30.);
        let mut cat = Cat::new(17, &snow, CatTiming::default());
        cat.set_frames(Some(testing::load_coat(CatCoat::Ginger)));
        let mut frame = held(State::Crouch);
        cat.state = frame.state;
        for (facing, height, lift) in [(Facing::Right, 0, 0.), (Facing::Left, 70, 64.)] {
            frame.facing = facing;
            cat.drawing.update(&frame, 144.);
            snow.params.heap[0][0] = height as f32;
            cat.set_bed(
                &[[height * crate::FIXED as u32; crate::COLS]; 2],
                (&snow).into(),
            );
            let at = [frame.x - 53. * facing.sign(), 123. - lift];
            snow.set_pointer(0., at);
            let target = cat
                .hit_target(&snow, &[], &Visit::default(), &Plow::default(), None)
                .unwrap();
            assert!(target.hit_rect(at).is_some());
            assert!(cat.pointer_near(&snow));
        }
        // The display below begins right under her feet.
        for (y, near) in [(143.9, true), (144., false)] {
            snow.set_pointer(0., [frame.x, y]);
            assert_eq!(cat.pointer_near(&snow), near);
        }
    }

    #[test]
    fn feet_hit_regions_and_pixels_turn_together_through_play() {
        let snow = Snow::new(256., 144., effects_core::DENSITIES[0].1, 30.);
        let mut cat = Cat::new(17, &snow, CatTiming::default());
        let mut f = Frame {
            events: &[],
            ..cat.step(&snow, None, &Visit::default(), &Plow::default())
        };
        let mut drawing = Drawing {
            frames: Some(testing::fixture_frames()),
            ..Drawing::default()
        };
        for facing in [Facing::Right, Facing::Left] {
            f.facing = facing;
            drawing.update(&f, 144.);
            let sign = facing.sign();
            assert_eq!(drawing.parts[0].unwrap().center, [sign * 10., -26.]);
            assert_eq!(drawing.parts[0].unwrap().axes, [9., 6.75]);
            assert_eq!(drawing.uniforms.paws[0], sign as f32 * 11.);
            assert_eq!(drawing.uniforms.weights, [0.5, 0., 0.5, 0.]);
            assert_eq!(drawing.vertices()[0].world[0], -56. * sign as f32);
            assert_eq!(drawing.preview_frame().unwrap().1[..4], [93; 4]);
            assert_eq!(drawing.vertices().len(), 8);
        }
        f.state = State::Bat;
        f.stage = Stage::Clip;
        drawing.update(&f, 144.);
        assert_eq!(drawing.contact.socket, Some([-21., -8.]));
        f.state = State::Hug;
        drawing.update(&f, 144.);
        assert_eq!(drawing.vertices().len(), 12);
        assert_eq!(drawing.contact.insert, Some(12));
        f.local_ms = 6440.;
        drawing.update(&f, 144.);
        assert_eq!(drawing.contact.socket, Some([-21., -8.]));
        assert!(drawing.contact.insert.is_none());
        f.local_ms += 1.;
        drawing.update(&f, 144.);
        assert_eq!(drawing.vertices().len(), 8);
        assert!(drawing.contact.socket.is_none());
    }

    #[test]
    fn seated_life_beats_select_full_clips_and_skip_reduced_motion() {
        let cases = [
            (Beat::Wash, "wash", 7600.),
            (Beat::Scratch, "scratch", 4400.),
            (Beat::Preen, "preen", 4800.),
            (Beat::Watch, "watch", 5200.),
        ];
        for (beat, track, duration) in cases {
            assert_eq!(TIMING.beats[beat as usize].duration, [duration as u64, 0]);
            for fraction in [0., 0.25, 0.5, 0.75, 1.] {
                let mut f = held(State::Sit);
                f.beat = Some((beat, duration * fraction));
                assert_eq!(reaction(&f), Some((track, fraction)));
                assert_eq!(sample(&f), (track, fraction));
                f.reduced = true;
                assert_eq!(reaction(&f), None);
                assert_eq!(sample(&f), ("rest", 0.));
            }
            for stage in [Stage::Clip, Stage::Exit, Stage::ClearSnow] {
                let mut f = held(State::Sit);
                f.stage = stage;
                f.beat = Some((beat, duration * 0.5));
                assert_eq!(reaction(&f), None);
            }
            for state in [
                State::SitFront,
                State::Loaf,
                State::Stand,
                State::Sleep,
                State::Crouch,
                State::Dangle,
            ] {
                let mut f = held(state);
                f.beat = Some((beat, duration * 0.5));
                assert_eq!(reaction(&f), None);
            }
        }
    }

    #[test]
    fn seated_life_clips_keep_fixed_sitting_support_over_a_snow_ridge() {
        let mut set = testing::fixture_frames();
        let rest = &set.poses[set.tracks["rest"].start];
        let expected = (rest.feet.map(|p| p[0] - rest.shift), rest.weights);
        // Simulate lifted forepaw (wash), lifted hind paw (scratch), and shifted
        // contact weights in the captured metadata.
        for (track, feet, weights) in [
            (
                "wash",
                [[24., -16.], [-4., -2.], [13., -2.], [-5., -2.]],
                [0., 0.34, 0.33, 0.33],
            ),
            (
                "scratch",
                [[11., -2.], [-18., -19.], [13., -2.], [-5., -2.]],
                [0.33, 0., 0.34, 0.33],
            ),
            (
                "preen",
                [[16., -2.], [-8., -2.], [15., -2.], [-9., -2.]],
                [0.15, 0.35, 0.15, 0.35],
            ),
            (
                "watch",
                [[14., -2.], [-6., -2.], [14., -2.], [-6., -2.]],
                [0.2, 0.3, 0.2, 0.3],
            ),
        ] {
            for index in set.tracks[track].clone() {
                set.poses[index].feet = feet;
                set.poses[index].weights = weights;
            }
            for t in [0., 0.25, 0.5, 0.75, 1.] {
                assert_eq!(set.support((track, t)), Some(expected), "{track} {t}");
            }
        }
        let snow = Snow::new(256., 144., effects_core::DENSITIES[0].1, 60.);
        let mut bed = Bed::default();
        bed.rows[0][(128. / COL_W) as usize..].fill(10 * crate::FIXED as u32);
        let mut drawing = Drawing {
            frames: Some(set),
            ..Drawing::default()
        };
        for facing in [Facing::Right, Facing::Left] {
            let mut f = Frame {
                x: 128.,
                facing,
                ..held(State::Sit)
            };
            drawing.update(&f, 144.);
            let rest_paws = drawing.uniforms.paws;
            let rest_weights = drawing.uniforms.weights;
            let rest_lift = bed.cat_lift(&drawing.uniforms, &snow);
            for (beat, track, ms) in [
                (Beat::Wash, "wash", 3800.),
                (Beat::Scratch, "scratch", 2200.),
                (Beat::Preen, "preen", 2400.),
                (Beat::Watch, "watch", 2600.),
            ] {
                drawing.frames.as_mut().unwrap().motion = Motion::default();
                f.beat = Some((beat, ms));
                drawing.update(&f, 144.);
                assert_eq!(
                    drawing.frames.as_ref().unwrap().motion.last.unwrap().2.0,
                    track
                );
                assert_eq!(drawing.uniforms.paws, rest_paws, "{beat:?} {facing:?}");
                assert_eq!(
                    drawing.uniforms.weights, rest_weights,
                    "{beat:?} {facing:?}"
                );
                let lift = bed.cat_lift(&drawing.uniforms, &snow);
                assert!(
                    (lift - rest_lift).abs() < 1e-5,
                    "{beat:?} {facing:?}: {rest_lift} -> {lift}"
                );
            }
        }
    }

    // An interruption of the retreat must have no farther to go. Raw
    // clip phase can cross a skipped stroke in either direction.
    fn check_retreat(track: &'static str, prev: &mut f64, at: f64) {
        let remaining = |t| life::Retreat::new((track, t)).duration();
        assert!(remaining(at) <= remaining(*prev), "{track}: {prev} -> {at}");
        *prev = at;
    }

    #[test]
    fn interrupted_seated_life_unwinds_from_its_pose_without_fast_forwarding() {
        use State::*;
        for (beat, track) in [
            (Beat::Wash, "wash"),
            (Beat::Scratch, "scratch"),
            (Beat::Preen, "preen"),
            (Beat::Watch, "watch"),
        ] {
            let clip_ms = TIMING.beats[beat as usize].duration[0] as f64;
            for fraction in [0.15, 0.42, 0.58, 0.85] {
                for reduced in [false, true] {
                    let mode = usize::from(reduced);
                    for next_state in [Carried, Petted, Startled, Land, Bat, Crouch, SitFront] {
                        let mut f = held(Sit);
                        f.local_ms = 9000.;
                        f.beat = Some((beat, clip_ms * fraction));
                        let mut motion = Motion::default();
                        let shown = motion.advance(&f, 0.);
                        assert_eq!(shown.0.0, track);
                        assert!((shown.0.1 - fraction).abs() < 1e-12);
                        let at = shown.0.1;

                        let swing = if next_state == Carried { 8. } else { 0. };
                        let mut next = Frame {
                            state: next_state,
                            stage: Stage::Clip,
                            local_ms: 0.,
                            reduced,
                            beat: None,
                            ..f
                        };
                        assert_eq!(
                            motion.advance(&next, swing),
                            (shown.0, 0.),
                            "{track}@{at} -> {next_state:?} reduced={reduced}"
                        );

                        let span_ms = match next_state {
                            Crouch => TIMING.clip(Crouch).exit[mode] as f64,
                            _ => TIMING.clip(next_state).duration[mode] as f64,
                        };
                        let mut prev_life = at;
                        let mut left_life = false;
                        let mut saw_unwind = false;
                        for step in 1..=60 {
                            next.local_ms = span_ms * f64::from(step) / 60.;
                            let ((id, u), angle) = motion.advance(&next, swing);
                            assert!(
                                (0. ..=1.).contains(&u),
                                "{track}@{at} -> {next_state:?}: {id} {u}"
                            );
                            if id == track {
                                assert!(!left_life, "{track} re-entered during {next_state:?}");
                                saw_unwind = true;
                                check_retreat(track, &mut prev_life, u);
                                if next_state == Carried {
                                    assert_eq!(angle, 0.);
                                }
                                // A quick drop mid-unwind continues from the visible sample.
                                if next_state == Carried && step == 4 {
                                    let mut drop_motion = Motion {
                                        last: motion.last,
                                        last_ms: motion.last_ms,
                                        ..Motion::default()
                                    };
                                    let mut drop = Frame {
                                        state: Land,
                                        stage: Stage::Clip,
                                        local_ms: 0.,
                                        ..next
                                    };
                                    assert_eq!(drop_motion.advance(&drop, 0.).0, (track, u));
                                    let land_ms = TIMING.clip(Land).duration[mode] as f64;
                                    let mut drop_prev = u;
                                    for k in 1..=30 {
                                        drop.local_ms = land_ms * f64::from(k) / 30.;
                                        let (pose, _) = drop_motion.advance(&drop, 0.);
                                        assert!((0. ..=1.).contains(&pose.1));
                                        if pose.0 == track {
                                            check_retreat(track, &mut drop_prev, pose.1);
                                        }
                                    }
                                    assert_eq!(drop_motion.advance(&drop, 0.).0, sample(&drop));
                                }
                                // Cancelling Crouch before stalk starts unwinds cleanly to rest.
                                if next_state == Crouch && step == 4 {
                                    let mut exit_motion = Motion {
                                        last: motion.last,
                                        last_ms: motion.last_ms,
                                        ..Motion::default()
                                    };
                                    let mut exit = Frame {
                                        stage: Stage::Exit,
                                        local_ms: 0.,
                                        ..next
                                    };
                                    assert_eq!(exit_motion.advance(&exit, 0.).0, (track, u));
                                    let exit_ms = TIMING.clip(Crouch).exit[mode] as f64;
                                    exit.local_ms = exit_ms;
                                    assert_eq!(exit_motion.advance(&exit, 0.).0.0, "rest");
                                }
                            } else {
                                left_life = true;
                            }
                        }
                        assert!(saw_unwind, "{track}@{at} skipped unwind for {next_state:?}");
                        assert!(left_life, "{track}@{at} never reached {next_state:?}");
                        if next_state == Bat {
                            let hit = TIMING.clip(Bat).markers[0].0[mode] as f64;
                            next.local_ms = hit;
                            let contact = motion.advance(&next, 0.).0;
                            assert_eq!(contact.0, "swat");
                            assert!((contact.1 - 0.4).abs() < 1e-12);
                        } else {
                            next.local_ms = span_ms;
                            let (end_pose, end_angle) = motion.advance(&next, swing);
                            assert_eq!(end_pose, sample(&next));
                            assert_eq!(end_angle, swing);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn interrupted_seated_life_turn_reaches_facing_swap_on_time() {
        for (beat, track) in [
            (Beat::Wash, "wash"),
            (Beat::Scratch, "scratch"),
            (Beat::Preen, "preen"),
            (Beat::Watch, "watch"),
        ] {
            let clip_ms = TIMING.beats[beat as usize].duration[0] as f64;
            for facing in [Facing::Right, Facing::Left] {
                for reduced in [false, true] {
                    let mode = usize::from(reduced);
                    let clip = TIMING.clip(State::Turn).for_posture(true);
                    let swap = clip.markers[0].0[mode] as f64;
                    let duration = clip.duration[mode] as f64;
                    for at in [0.25, 0.75] {
                        let mut f = held(State::Sit);
                        f.facing = facing;
                        f.beat = Some((beat, clip_ms * at));
                        let mut motion = Motion::default();
                        let shown = motion.advance(&f, 0.);
                        assert_eq!(shown.0, (track, at));

                        let mut turn = Frame {
                            state: State::Turn,
                            stage: Stage::Clip,
                            local_ms: 0.,
                            seated_turn: true,
                            reduced,
                            beat: None,
                            ..f
                        };
                        assert_eq!(motion.advance(&turn, 0.), shown);

                        let mut prev_life = at;
                        let mut entered_turn = false;
                        let mut interrupted_turn = false;
                        for step in 1..=30 {
                            turn.local_ms = (swap - 1.) * f64::from(step) / 30.;
                            let (id, u) = motion.advance(&turn, 0.).0;
                            assert!((0. ..=1.).contains(&u));
                            if id == track {
                                assert!(!entered_turn);
                                check_retreat(track, &mut prev_life, u);
                                if step == 2 {
                                    let mut pickup_motion = Motion {
                                        last: motion.last,
                                        last_ms: motion.last_ms,
                                        ..Motion::default()
                                    };
                                    let pickup = Frame {
                                        state: State::Carried,
                                        stage: Stage::Clip,
                                        local_ms: 0.,
                                        seated_turn: false,
                                        ..turn
                                    };
                                    assert_eq!(pickup_motion.advance(&pickup, 6.).0, (track, u));
                                    interrupted_turn = true;
                                }
                            } else {
                                assert_eq!(id, "sitTurn");
                                entered_turn = true;
                            }
                        }
                        assert!(interrupted_turn && entered_turn);
                        turn.local_ms = swap - 1.;
                        let (before_swap, pivot) = motion.advance(&turn, 0.).0;
                        assert_eq!(before_swap, "sitTurn");
                        assert!(pivot > 0.997, "{track}@{at}: {pivot}");

                        turn.facing = facing.reverse();
                        turn.local_ms = swap;
                        assert_eq!(motion.advance(&turn, 0.).0, ("sitTurnOut", 1.));
                        let mut prev_out = 1.;
                        for step in 1..=30 {
                            turn.local_ms = swap + (duration - swap) * f64::from(step) / 30.;
                            let (id, u) = motion.advance(&turn, 0.).0;
                            assert_eq!(id, "sitTurnOut");
                            assert!((0. ..=prev_out).contains(&u));
                            prev_out = u;
                        }
                        assert_eq!(prev_out, 0.);
                    }
                }
            }
        }
    }

    #[test]
    fn cancelling_seated_life_in_place_unwinds_smoothly_and_natural_end_resumes_rest() {
        for (beat, track) in [
            (Beat::Wash, "wash"),
            (Beat::Scratch, "scratch"),
            (Beat::Preen, "preen"),
            (Beat::Watch, "watch"),
        ] {
            let clip_ms = TIMING.beats[beat as usize].duration[0] as f64;
            for fraction in [0.35, 0.7] {
                for reduced in [false, true] {
                    let mut f = held(State::Sit);
                    f.local_ms = 12_000.;
                    f.beat = Some((beat, clip_ms * fraction));
                    let mut motion = Motion::default();
                    let shown = motion.advance(&f, 0.);
                    assert_eq!(shown.0.0, track);
                    assert!((shown.0.1 - fraction).abs() < 1e-12);
                    let at = shown.0.1;

                    // Cancelling while remaining in Sit/Hold (e.g. Pressed, WORK, Reduce Motion).
                    f.beat = None;
                    f.reduced = reduced;
                    assert_eq!(motion.advance(&f, 0.).0, (track, at));
                    let mut prev = at;
                    let mut settled = false;
                    let mut carried_mid = false;
                    for step in 1..=40 {
                        f.local_ms = 12_000. + f64::from(step) * 33.;
                        let (id, u) = motion.advance(&f, 0.).0;
                        assert!((0. ..=1.).contains(&u));
                        if id == track {
                            assert!(!settled, "{track} resumed after settling");
                            check_retreat(track, &mut prev, u);
                            if step == 3 {
                                let mut pickup_motion = Motion {
                                    last: motion.last,
                                    last_ms: motion.last_ms,
                                    seated_unwind: motion.seated_unwind,
                                    ..Motion::default()
                                };
                                let pickup = Frame {
                                    state: State::Carried,
                                    stage: Stage::Clip,
                                    local_ms: 0.,
                                    ..f
                                };
                                assert_eq!(pickup_motion.advance(&pickup, 6.).0, (track, u));
                                carried_mid = true;
                            }
                        } else {
                            assert_eq!(id, "rest");
                            if !settled {
                                assert_eq!(u, 0.);
                            }
                            settled = true;
                        }
                    }
                    assert!(carried_mid && settled, "{track}@{at} reduced={reduced}");
                }
            }

            // Natural completion on the next tick returns straight to rest without stalling.
            let mut motion = Motion::default();
            let mut f = held(State::Sit);
            f.local_ms = 15_967.;
            f.beat = Some((beat, clip_ms - 33.));
            motion.advance(&f, 0.);
            f.local_ms = 16_000.;
            f.beat = None;
            assert_eq!(motion.advance(&f, 0.).0, ("rest", 0.));

            // Entering ClearSnow in reduced mode unwinds the life gesture before resting.
            let mut motion = Motion::default();
            let mut f = held(State::Sit);
            f.local_ms = 8_000.;
            f.beat = Some((beat, clip_ms * 0.4));
            let shown = motion.advance(&f, 0.);
            assert_eq!(shown.0.0, track);
            let at = shown.0.1;
            let mut clear = Frame {
                stage: Stage::ClearSnow,
                local_ms: 0.,
                reduced: true,
                beat: None,
                ..f
            };
            assert_eq!(motion.advance(&clear, 0.).0, (track, at));
            clear.local_ms = TIMING.snow_clear as f64 * 0.2;
            let (mid_id, mid_u) = motion.advance(&clear, 0.).0;
            assert_eq!(mid_id, track);
            assert!(
                life::Retreat::new((track, mid_u)).duration()
                    < life::Retreat::new(shown.0).duration()
            );
            clear.local_ms = TIMING.snow_clear as f64;
            assert_eq!(motion.advance(&clear, 0.).0, ("rest", 0.));
        }
    }
}
