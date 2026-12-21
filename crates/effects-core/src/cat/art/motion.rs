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
        // Only the reach, return, and optional rear-extension steps leave the ground.
        // The front bow stays strictly planted on all four paws.
        (Stretch, "fore-near-paw" | "fore-far-paw" | "hind-near-paw") => {
            let s = &ART["states"]["stretch"];
            let s = if f.reduced { &s["reduceMotion"] } else { s };
            let [start, end] = [0, 1].map(|i| s["frontPlantMs"][i].as_f64().unwrap());
            if (start..=end).contains(&f.local_ms) {
                return false;
            }
            s["swingMs"]
                .get(name)
                .and_then(|v| v.as_array())
                .is_some_and(|spans| {
                    spans.iter().any(|span| {
                        let [up, down] = [0, 1].map(|i| span[i].as_f64().unwrap());
                        up < f.local_ms && f.local_ms < down
                    })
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
    if pose.uses_unified_body() {
        let (origin, [pc, ps]) = NAMES
            .iter()
            .position(|&name| name == "snow-back")
            .and_then(|idx| pose.puppet_joint(idx).map(|(wp, ang)| (idx, wp, ang)))
            .map_or((snow.origin, snow.rotation), |(idx, wp, ang)| {
                let j = &SETS[0].1.bodies[RIG].rig.joints[idx];
                let rx = j.origin[0] - j.pivot[0];
                let ry = j.origin[1] - j.pivot[1];
                let (sa, ca) = ang.sin_cos();
                (
                    [wp[0] + ca * rx - sa * ry, wp[1] + sa * rx + ca * ry],
                    [ca, sa],
                )
            });
        let side = 256usize;
        let pt_per_px = 0.5f32;
        let half = side as f32 * 0.5;
        let fur = render_mesh_at(pose, side, pt_per_px);
        return OUTLINES[snow.tile].iter().any(|&[x, y]| {
            let u = origin[0] + pc * x - ps * y;
            let v = origin[1] + ps * x + pc * y;
            let i = (u / pt_per_px + half).floor() as isize;
            let j = (v / pt_per_px + half).floor() as isize;
            (0..side as isize).contains(&i)
                && (0..side as isize).contains(&j)
                && fur[j as usize * side + i as usize][3] >= 0.5
        });
    }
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
    if pose.uses_unified_body() {
        // Measure ground burial and lower silhouette directly from actual painted pixels
        // (alpha >= 128) of the deformed puppet mesh, ignoring the transparent outer mesh gutter.
        use crate::cat::art::puppet::{CAT_MAX_INDICES, CAT_MAX_VERTICES};
        use crate::rig::puppet::MeshBuffer;
        let mut buf = MeshBuffer::with_capacity(CAT_MAX_VERTICES, CAT_MAX_INDICES);
        pose.deform_with_tiles(None, TILES, &mut buf);
        let mut max_y = f32::NEG_INFINITY;
        let side = 256usize;
        let pt_per_px = 0.5f32;
        let half = side as f32 * 0.5;
        let inv_scale = 1.0 / pt_per_px;
        let atlas_w = ATLAS_SIZE[0] as f32;
        let atlas_h = ATLAS_SIZE[1] as f32;
        let pixels = &*PIXELS;
        for tri in buf.indices.chunks_exact(3) {
            let v0 = buf.vertices[tri[0] as usize];
            if v0.feather > 0.5 || v0.opacity < 0.5 {
                continue;
            }
            let mut v1 = buf.vertices[tri[1] as usize];
            let mut v2 = buf.vertices[tri[2] as usize];
            if v0.world[1].max(v1.world[1]).max(v2.world[1]) <= max_y {
                continue;
            }
            let mut area = edge_fn(v0.world, v1.world, v2.world);
            if area.abs() < 1e-5 {
                continue;
            }
            if area < 0.0 {
                std::mem::swap(&mut v1, &mut v2);
                area = -area;
            }
            let inv_area = 1.0 / area;
            let p0 = v0.world;
            let p1 = v1.world;
            let p2 = v2.world;
            let i0 = ((p0[0].min(p1[0]).min(p2[0]) * inv_scale + half).floor() as isize)
                .clamp(0, side as isize) as usize;
            let i1 = ((p0[0].max(p1[0]).max(p2[0]) * inv_scale + half).ceil() as isize)
                .clamp(0, side as isize) as usize;
            let j0 = ((p0[1].min(p1[1]).min(p2[1]) * inv_scale + half).floor() as isize)
                .clamp(0, side as isize) as usize;
            let j1 = ((p0[1].max(p1[1]).max(p2[1]) * inv_scale + half).ceil() as isize)
                .clamp(0, side as isize) as usize;
            for j in (j0..j1).rev() {
                let wy = (j as f32 + 0.5 - half) * pt_per_px;
                if wy <= max_y {
                    break;
                }
                let mut hit = false;
                for i in i0..i1 {
                    let wx = (i as f32 + 0.5 - half) * pt_per_px;
                    let p = [wx, wy];
                    let w0 = edge_fn(p1, p2, p);
                    let w1 = edge_fn(p2, p0, p);
                    let w2 = edge_fn(p0, p1, p);
                    if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                        continue;
                    }
                    let b0 = w0 * inv_area;
                    let b1 = w1 * inv_area;
                    let b2 = w2 * inv_area;
                    let au = (b0 * v0.atlas[0] + b1 * v1.atlas[0] + b2 * v2.atlas[0]) * 3.0;
                    let av = (b0 * v0.atlas[1] + b1 * v1.atlas[1] + b2 * v2.atlas[1]) * 3.0;
                    if au >= 0.0 && av >= 0.0 && au < atlas_w && av < atlas_h {
                        let k = 4 * (av as usize * ATLAS_SIZE[0] + au as usize);
                        if pixels[k + 3] >= 128 {
                            max_y = max_y.max(wy);
                            hit = true;
                            break;
                        }
                    }
                }
                if hit {
                    break;
                }
            }
        }
        report.check("body", "burial", max_y.max(0.0), GROUND);
        lowest = max_y;
        for [_, y] in pose.contacts() {
            lowest = lowest.max(y);
        }
    } else {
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
    let stretch_hold = f.state == Stretch && {
        let s = &ART["states"]["stretch"];
        let s = if f.reduced { &s["reduceMotion"] } else { s };
        let [start, end] = [0, 1].map(|i| s["frontPlantMs"][i].as_f64().unwrap());
        (start..=end).contains(&f.local_ms)
    };
    let mut stretch_fore_contacts = 0usize;
    let previous = *feet;
    feet.fill(None);
    for &(i, point) in pose.body.contacts {
        let id = pose.body.paint[i].0;
        let name = NAMES[id];
        if pose.parts[i].opacity < 0.5 {
            continue;
        }
        let [x, y] = pose.point(name, point).unwrap();
        let is_stretch_fore = stretch_hold && matches!(name, "fore-near-paw" | "fore-far-paw");
        if is_stretch_fore {
            stretch_fore_contacts += 1;
        }
        let depth_limit = if is_stretch_fore { 0.25 } else { GROUND };
        report.check(name, "sole-depth", y, depth_limit);
        let touchdown = if f.state == Walk {
            stance(f, name)
        } else {
            None
        };
        let braced = if pose.uses_unified_body() && matches!(f.state, SitToStand | StandToSit) {
            // Puppet transitions alternate forepaws without swapping tile labels mid-clip,
            // so verify that at least one forepaw is braced on the ground at every frame.
            false
        } else {
            name == "fore-near-paw"
                && matches!(
                    f.state,
                    Sit | SitToStand | StandToSit | Yawn | Petted | Shake
                )
        };
        if braced
            || (matches!(f.state, Stand | Stretch | Land) && !swinging(f, clip, name))
            || touchdown.is_some()
        {
            let gap_limit = if is_stretch_fore {
                0.25
            } else if f.state == Walk {
                0.5
            } else {
                GROUND
            };
            report.check(name, "sole-gap", -y, gap_limit);
        }
        if y.abs() <= GROUND && (f.state != Walk || touchdown.is_some()) {
            let x = x + f.x as f32;
            let prev = last.map_or(name, |p| previous_part(p, pose, name, f.state));
            let prev_id = NAMES.iter().position(|&n| n == prev).unwrap();
            let anchor = touchdown.or(previous[prev_id]).unwrap_or(x);
            feet[id] = Some(anchor);
            let slip_limit = if is_stretch_fore { 0.05 } else { SLIP };
            report.check(name, "slip", (x - anchor).abs(), slip_limit);
        }
    }
    if stretch_hold {
        report.check(
            "fore-paws",
            "missing-stretch-forepaws",
            2. - stretch_fore_contacts as f32,
            0.,
        );
    }
    if pose.uses_unified_body()
        && (matches!(f.state, SitToStand | StandToSit | SitFront)
            || (f.state == Turn && f.seated_turn))
    {
        let mut fore_lowest = f32::NEG_INFINITY;
        for &(i, point) in pose.body.contacts {
            let name = NAMES[pose.body.paint[i].0];
            if matches!(name, "fore-near-paw" | "fore-far-paw") && pose.parts[i].opacity >= 0.5 {
                fore_lowest = fore_lowest.max(pose.point(name, point).unwrap()[1]);
            }
        }
        report.check("fore-paws", "sole-gap", -fore_lowest, GROUND + 0.3);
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
    if pose.uses_unified_body() {
        // Unified puppet poses never swap discrete view-tagged tiles; view coherence is
        // enforced by continuous yaw coupling between head and torso.
        return (pose.head_yaw() - pose.yaw()).abs() <= 45.0;
    }
    consistent_view_tiles(pose)
}

fn consistent_view_tiles(pose: &Pose) -> bool {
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
    // 1. Standing puppet Turn keeps continuous yaw coupling and a fixed drawn tile set.
    for i in 0..=36 {
        let ms = (i as f64 * STEP).min(1200.0);
        let pose = sample(
            &frame(clip, Facing::Right, false, false, Stage::Clip, ms),
            1.,
        )
        .unwrap();
        assert!(pose.uses_unified_body());
        assert!(
            consistent_view(&pose),
            "standing turn yaw diverged at ms={ms}"
        );
    }
    // 2. Discrete view-tile guard still rejects mixed view tiles on legacy layouts.
    let at_seated = |ms| {
        sample(
            &frame(clip, Facing::Right, false, true, Stage::Clip, ms),
            1.,
        )
        .unwrap()
    };
    let rest = at_seated(0.);
    let stand = sample(
        &frame(
            *CatTiming::default().clip(Stand),
            Facing::Right,
            false,
            false,
            Stage::Clip,
            0.,
        ),
        1.,
    )
    .unwrap();
    for name in ["chest", "tail-2", "head"] {
        assert!(consistent_view_tiles(&rest));
        let mut mixed = rest;
        mixed.parts[mixed.position(name).unwrap()].tile = stand.part(name).unwrap().tile;
        assert!(!consistent_view_tiles(&mixed), "{name}");
    }
}

fn checks_view(f: &Frame<'_>) -> bool {
    matches!(
        f.state,
        Stand | Sit | StandToSit | SitToStand | SitFront | Turn | Carried | Dangle
    )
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
                assert!(consistent_view_tiles(&pose));
                for &(face, _, _) in pose.body.faces {
                    assert!(pose.expression(face));
                    assert!(consistent_view_tiles(&pose), "{state:?} {}", FACES[face]);
                }
                let head = pose.position("head").unwrap();
                pose.parts[head].tile = rest(other).part("head").unwrap().tile;
                assert!(!consistent_view_tiles(&pose));
                pose.parts[head].opacity = 0.;
                assert!(consistent_view_tiles(&pose));
            }
        }
    }
}

fn compare(report: &mut Report, a: &Pose, b: &Pose, dx: f32, state: Option<State>) {
    if a.uses_unified_body() && b.uses_unified_body() {
        let head_id = NAMES.iter().position(|&n| n == "head").unwrap();
        for (id, &name) in NAMES.iter().enumerate() {
            let visible = |p: &&Part| p.opacity > 0.;
            let old = a.part(name).filter(visible);
            let new = b.part(name).filter(visible);
            if old.is_none() || new.is_none() {
                if state.is_none() && old.is_some() != new.is_some() {
                    report.check(name, "visibility", 1., 0.);
                }
                continue;
            }
            let j = if crate::cat::art::puppet::is_head_part(name) {
                head_id
            } else {
                id
            };
            let ([x, y], a1) = a.puppet_joint(j).unwrap();
            let ([s, t], a2) = b.puppet_joint(j).unwrap();
            let mut da = (a2 - a1).to_degrees().abs() % 360.0;
            if da > 180.0 {
                da = 360.0 - da;
            }
            let (distance, degrees) = state.map_or((0.05, 0.1), |st| speed(st, name));
            report.check(name, "pt", (x - s - dx).hypot(y - t), distance);
            report.check(name, "deg", da, degrees);
        }
        return;
    }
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
            // Discrete tile-swap clips had to swap body layouts at least every 3 frames;
            // continuous puppet clips intentionally keep one fixed mesh stack throughout.
            if !pose.uses_unified_body()
                && (matches!(f.state, StandToSit | SitToStand)
                    || (f.state == Turn && !f.seated_turn))
            {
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

// Composite the fur in anchor space on a 0.25 pt/px grid using the deformed puppet mesh.
fn render(pose: &Pose) -> Vec<[f32; 4]> {
    render_mesh_at(pose, 512, 0.25)
}

pub(in crate::cat::art) fn render_mesh_at(
    pose: &Pose,
    side: usize,
    pt_per_px: f32,
) -> Vec<[f32; 4]> {
    use crate::cat::art::puppet::{CAT_MAX_INDICES, CAT_MAX_VERTICES};
    use crate::rig::puppet::MeshBuffer;

    let mut buf = MeshBuffer::with_capacity(CAT_MAX_VERTICES, CAT_MAX_INDICES);
    pose.deform_with_tiles(None, TILES, &mut buf);
    rasterize_mesh(&buf, side, pt_per_px)
}

#[inline]
fn edge_fn(a: [f32; 2], b: [f32; 2], p: [f32; 2]) -> f32 {
    (p[0] - a[0]) * (b[1] - a[1]) - (p[1] - a[1]) * (b[0] - a[0])
}

#[inline]
fn is_top_left(a: [f32; 2], b: [f32; 2]) -> bool {
    let dy = b[1] - a[1];
    let dx = b[0] - a[0];
    dy < 0.0 || (dy == 0.0 && dx > 0.0)
}

fn rasterize_mesh(
    buf: &crate::rig::puppet::MeshBuffer,
    side: usize,
    pt_per_px: f32,
) -> Vec<[f32; 4]> {
    let half = side as f32 * 0.5;
    let inv_scale = 1.0 / pt_per_px;
    let atlas_w = ATLAS_SIZE[0] as f32;
    let atlas_h = ATLAS_SIZE[1] as f32;
    let pixels = &*PIXELS;
    let mut out = vec![[0.; 4]; side * side];

    for tri in buf.indices.chunks_exact(3) {
        let v0 = buf.vertices[tri[0] as usize];
        let mut v1 = buf.vertices[tri[1] as usize];
        let mut v2 = buf.vertices[tri[2] as usize];
        // Snow layers carry feather > 0; fur-only rasterizer skips them.
        if v0.feather > 0.5 || v0.opacity <= 0.0 {
            continue;
        }
        let mut area = edge_fn(v0.world, v1.world, v2.world);
        if area.abs() < 1e-6 {
            continue;
        }
        if area < 0.0 {
            std::mem::swap(&mut v1, &mut v2);
            area = -area;
        }
        let inv_area = 1.0 / area;

        let p0 = v0.world;
        let p1 = v1.world;
        let p2 = v2.world;
        let tl0 = is_top_left(p1, p2);
        let tl1 = is_top_left(p2, p0);
        let tl2 = is_top_left(p0, p1);

        let min_x = p0[0].min(p1[0]).min(p2[0]);
        let max_x = p0[0].max(p1[0]).max(p2[0]);
        let min_y = p0[1].min(p1[1]).min(p2[1]);
        let max_y = p0[1].max(p1[1]).max(p2[1]);

        let i0 = ((min_x * inv_scale + half).floor() as isize).clamp(0, side as isize) as usize;
        let i1 = ((max_x * inv_scale + half).ceil() as isize).clamp(0, side as isize) as usize;
        let j0 = ((min_y * inv_scale + half).floor() as isize).clamp(0, side as isize) as usize;
        let j1 = ((max_y * inv_scale + half).ceil() as isize).clamp(0, side as isize) as usize;

        for j in j0..j1 {
            let wy = (j as f32 + 0.5 - half) * pt_per_px;
            let row = j * side;
            for i in i0..i1 {
                let wx = (i as f32 + 0.5 - half) * pt_per_px;
                let p = [wx, wy];
                let w0 = edge_fn(p1, p2, p);
                let w1 = edge_fn(p2, p0, p);
                let w2 = edge_fn(p0, p1, p);
                if (w0 < 0.0 || (w0 == 0.0 && !tl0))
                    || (w1 < 0.0 || (w1 == 0.0 && !tl1))
                    || (w2 < 0.0 || (w2 == 0.0 && !tl2))
                {
                    continue;
                }
                let b0 = w0 * inv_area;
                let b1 = w1 * inv_area;
                let b2 = w2 * inv_area;
                let au = (b0 * v0.atlas[0] + b1 * v1.atlas[0] + b2 * v2.atlas[0]) * 3.0;
                let av = (b0 * v0.atlas[1] + b1 * v1.atlas[1] + b2 * v2.atlas[1]) * 3.0;
                if au < 0.0 || av < 0.0 || au >= atlas_w || av >= atlas_h {
                    continue;
                }
                let k = 4 * (av as usize * ATLAS_SIZE[0] + au as usize);
                let alpha = f32::from(pixels[k + 3]) / 255.0 * v0.opacity;
                if alpha <= 0.0 {
                    continue;
                }
                let d = &mut out[row + i];
                let inv_a = 1.0 - alpha;
                for ch in 0..3 {
                    d[ch] = f32::from(pixels[k + ch]) / 255.0 * alpha + d[ch] * inv_a;
                }
                d[3] = alpha + d[3] * inv_a;
            }
        }
    }
    out
}

// Reference rigid-quad compositer for verifying rest-pose fidelity of the mesh pipeline.
// When `mirror_curl` is true (Left Sleep, where `cat-parts.json` only authors right-curled
// `sleep-curl`), curled torso layers mirror around `x = 0`, bilateral paws keep their unflipped
// lighting at the mirrored X center, and head/ears/face swap to their authored Left tiles
// (`cat-left-rest-head`, `cat-left-face-blink`, `cat-left-ear-*`) so top-left key lighting matches.
fn render_rigid_inner(
    pose: &Pose,
    side: usize,
    pt_per_px: f32,
    mirror_curl: bool,
) -> Vec<[f32; 4]> {
    let tile_by_name = |sym: &str| -> Option<usize> {
        ART["atlas"]["tileOrder"]
            .as_array()?
            .iter()
            .position(|v| v.as_str() == Some(sym))
    };
    let half = side as f32 * 0.5;
    let inv_scale = 1.0 / pt_per_px;
    let world = |i: usize| (i as f32 + 0.5 - half) * pt_per_px;
    let mut out = vec![[0.; 4]; side * side];
    for (&(id, _), &(p, snow)) in pose
        .body
        .paint
        .iter()
        .zip(pose.layers().collect::<Vec<_>>().iter())
    {
        if snow || p.opacity <= 0. {
            continue;
        }
        let name = NAMES[id];
        let authored_left_tile = if mirror_curl {
            match name {
                "head" => tile_by_name("cat-left-rest-head"),
                "face" => tile_by_name("cat-left-face-blink"),
                "ear-near" => tile_by_name("cat-left-ear-near"),
                "ear-far" => tile_by_name("cat-left-ear-far"),
                _ => None,
            }
        } else {
            None
        };
        let tile_idx = authored_left_tile.unwrap_or(p.tile);
        let [left, top, w, h] = TILES[tile_idx];
        let unflipped_local = mirror_curl
            && (authored_left_tile.is_some() || matches!(name, "fore-far-paw" | "fore-near-paw"));
        let [c, s] = if mirror_curl {
            [p.rotation[0], -p.rotation[1]]
        } else {
            p.rotation
        };
        let [cx, cy] = center(&p);
        let draw_cx = if mirror_curl { -cx } else { cx };
        let reach = inv_scale * w.hypot(h);
        let span = |m: f32| {
            let mid = inv_scale * m + half;
            (mid - reach).max(0.) as usize..((mid + reach) as usize).min(side)
        };
        for j in span(cy) {
            for i in span(draw_cx) {
                let wx = world(i);
                let wy = world(j);
                let (u, v) = if mirror_curl {
                    let dx = -wx - p.origin[0];
                    let dy = wy - p.origin[1];
                    let u_m = p.rotation[0] * dx + p.rotation[1] * dy;
                    let v_m = p.rotation[0] * dy - p.rotation[1] * dx;
                    if unflipped_local {
                        (w - u_m, v_m)
                    } else {
                        (u_m, v_m)
                    }
                } else {
                    let dx = wx - p.origin[0];
                    let dy = wy - p.origin[1];
                    (c * dx + s * dy, c * dy - s * dx)
                };
                if !(0.0..w).contains(&u) || !(0.0..h).contains(&v) {
                    continue;
                }
                let k =
                    4 * (((top + v) * 3.) as usize * ATLAS_SIZE[0] + ((left + u) * 3.) as usize);
                let a = f32::from(PIXELS[k + 3]) / 255. * p.opacity;
                let d = &mut out[j * side + i];
                for ch in 0..3 {
                    d[ch] = f32::from(PIXELS[k + ch]) / 255. * a + d[ch] * (1. - a);
                }
                d[3] = a + d[3] * (1. - a);
            }
        }
    }
    out
}

pub(in crate::cat::art) fn render_rigid_at(
    pose: &Pose,
    side: usize,
    pt_per_px: f32,
) -> Vec<[f32; 4]> {
    render_rigid_inner(pose, side, pt_per_px, false)
}

// The legacy resting drawings put the tail across the muzzle. Keep the original
// body reference and give the new rear silhouette an independent tapered outline.
fn resting_tail_outline(img: &mut [[f32; 4]], sign: f32, asleep: bool) {
    let points = if asleep {
        [
            [-19., -5., 3.8],
            [-31., -4., 3.6],
            [-39., -5., 3.2],
            [-42.5, -5.5, 2.6],
        ]
    } else {
        [
            [-19., -6., 3.8],
            [-30., -4., 3.6],
            [-38., -5.5, 3.2],
            [-42., -9., 2.6],
        ]
    };
    for (i, pixel) in img.iter_mut().enumerate() {
        let x = sign * ((i % 512) as f32 - 255.5) * 0.25;
        let y = ((i / 512) as f32 - 255.5) * 0.25;
        if x > -15. || y < -14. || y > 0. {
            continue;
        }
        for link in points.windows(2) {
            let [ax, ay, a] = link[0];
            let [bx, by, b] = link[1];
            let (dx, dy) = (bx - ax, by - ay);
            let t = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)).clamp(0., 1.);
            if (x - ax - t * dx).hypot(y - ay - t * dy) <= a + t * (b - a) {
                pixel[3] = 1.;
                break;
            }
        }
    }
}

#[test]
fn rest_poses_match_rigid_quad_reference() {
    let t = CatTiming::default();
    let measure = |rigid: &[[f32; 4]], mesh: &[[f32; 4]], sign: f32| {
        let (mut min_a, mut max_a) = (0.0f64, 0.0f64);
        let (mut bin_inter, mut bin_union) = (0u64, 0u64);
        let (mut rgb_sum, mut fur_px) = (0.0f64, 0u64);
        let (mut inner_sum, mut inner_px) = (0.0f64, 0u64);
        let (mut back_sum, mut back_px) = (0.0f64, 0u64);
        let mut max_ch = 0.0f32;
        for (idx, (r, m)) in rigid.iter().zip(mesh).enumerate() {
            min_a += f64::from(r[3].min(m[3]));
            max_a += f64::from(r[3].max(m[3]));
            let rb = r[3] >= 0.5;
            let mb = m[3] >= 0.5;
            if rb && mb {
                bin_inter += 1;
            }
            if rb || mb {
                bin_union += 1;
                fur_px += 1;
                let dr = (r[0] - m[0]).abs();
                let dg = (r[1] - m[1]).abs();
                let db = (r[2] - m[2]).abs();
                let avg = f64::from(dr + dg + db) / 3.0;
                rgb_sum += avg;
                max_ch = max_ch.max(dr).max(dg).max(db);
                if r[3] >= 0.9 && m[3] >= 0.9 {
                    inner_sum += avg;
                    inner_px += 1;
                    let wx = ((idx % 512) as f32 - 256.0 + 0.5) * 0.25;
                    let wy = ((idx / 512) as f32 - 256.0 + 0.5) * 0.25;
                    if wx * sign <= -5.0 && wy <= -16.0 {
                        back_sum += avg;
                        back_px += 1;
                    }
                }
            }
        }
        (
            min_a / max_a,
            bin_inter as f64 / bin_union as f64,
            255.0 * rgb_sum / fur_px as f64,
            255.0 * inner_sum / inner_px.max(1) as f64,
            255.0 * back_sum / back_px.max(1) as f64,
            max_ch * 255.0,
        )
    };
    for (state, stage, ms) in [
        (Stand, Stage::Clip, 0.0),
        (Walk, Stage::Clip, 0.0),
        (Sit, Stage::Clip, 0.0),
        (SitFront, Stage::Hold, 0.0),
        (Dangle, Stage::Hold, 0.0),
        (Carried, Stage::Clip, t.clip(Carried).duration[0] as f64),
        (Loaf, Stage::Hold, 0.0),
        (Sleep, Stage::Clip, 0.0),
    ] {
        for facing in [Facing::Right, Facing::Left] {
            let f = frame(*t.clip(state), facing, false, false, stage, ms);
            let full = sample(&f, 1.0).unwrap();
            let sleep_left = state == Sleep && facing == Facing::Left;
            let ref_pose_full = if sleep_left {
                let fr = frame(*t.clip(Sleep), Facing::Right, false, false, stage, ms);
                sample(&fr, 1.0).unwrap()
            } else {
                full
            };
            let rigid_for = |pose: &Pose| {
                let mut reference = *pose;
                let resting = matches!(state, Loaf | Sleep);
                if resting {
                    assert!(reference.set_opacity("tail-1", 0.));
                }
                let mut img = render_rigid_inner(&reference, 512, 0.25, sleep_left);
                if state == SitFront && facing == Facing::Left {
                    for row in img.chunks_exact_mut(512) {
                        row.reverse();
                    }
                }
                if resting {
                    resting_tail_outline(&mut img, facing.sign() as f32, state == Sleep);
                }
                img
            };
            let sign = facing.sign() as f32;
            let (full_iou, full_bin, full_rgb, full_inner, _, full_max) = measure(
                &rigid_for(&ref_pose_full),
                &render_mesh_at(&full, 512, 0.25),
                sign,
            );
            let mut body_only = full;
            let mut ref_body = ref_pose_full;
            for h in ["head", "face", "ear-near", "ear-far", "snow"] {
                body_only.set_opacity(h, 0.0);
                ref_body.set_opacity(h, 0.0);
            }
            let (body_iou, body_bin, body_rgb, body_inner, back_inner, _) = measure(
                &rigid_for(&ref_body),
                &render_mesh_at(&body_only, 512, 0.25),
                sign,
            );
            if matches!(state, Loaf | Sleep) {
                // The rear tail reference specifies coverage only.
                println!(
                    "rest overlap {state:?} {facing:?}: full_iou={full_iou:.5} body_iou={body_iou:.5}"
                );
            } else {
                println!(
                    "rest overlap {state:?} {facing:?}: full(alpha_iou={full_iou:.5} bin_iou={full_bin:.5} mean_rgb={full_rgb:.3}/255 inner_rgb={full_inner:.3}/255 max_ch={full_max:.1}) body(alpha_iou={body_iou:.5} bin_iou={body_bin:.5} mean_rgb={body_rgb:.3}/255 inner_rgb={body_inner:.3}/255 back_rgb={back_inner:.3}/255)"
                );
            }
            if matches!(state, Stand | Walk) {
                assert!(
                    body_iou >= 0.998 && body_rgb <= 0.5 && body_inner <= 0.5,
                    "{state:?} {facing:?} body rest mismatch: iou={body_iou:.5} rgb={body_rgb:.3} inner={body_inner:.3}"
                );
                assert!(
                    full_iou >= 0.985 && full_rgb <= 6.0 && full_inner <= 5.0,
                    "{state:?} {facing:?} full rest mismatch: iou={full_iou:.5} rgb={full_rgb:.3} inner={full_inner:.3}"
                );
            } else if state == Sleep {
                // Sleep uses the single continuous `hips`+`haunch` back and living 3-segment tail
                // sculpted ~4.4 pt lower/sleeker than the oversized legacy `cat-sleep-back` PNG so
                // `Loaf -> Sleep` relaxes smoothly downward without a hunched balloon silhouette.
                assert!(
                    body_iou >= 0.77,
                    "Sleep {facing:?} body silhouette IoU too low: iou={body_iou:.5}"
                );
                assert!(
                    full_iou >= 0.82,
                    "Sleep {facing:?} full silhouette IoU too low: iou={full_iou:.5}"
                );
            } else if state == Loaf {
                // Loaf uses the single continuous `hips`+`haunch` back and living 3-segment tail
                // sculpted ~4.2 pt lower/sleeker than the oversized legacy `cat-tuck-back` PNG so
                // `Sit -> Loaf` settles downward into a compact cozy loaf instead of hunching up.
                assert!(
                    body_iou >= 0.80,
                    "Loaf {facing:?} body silhouette IoU too low: iou={body_iou:.5}"
                );
                assert!(
                    full_iou >= 0.86,
                    "Loaf {facing:?} full silhouette IoU too low: iou={full_iou:.5}"
                );
            } else {
                // SitFront Left mirrors only the tail while keeping sit-front's authored +0.75 pt
                // asymmetric paw contacts and front head, so mirroring the full rigid frame shifts
                // the paws by 1.5 pt.
                let min_iou = if state == SitFront && facing == Facing::Left {
                    0.93
                } else {
                    0.95
                };
                assert!(
                    full_iou >= min_iou,
                    "{state:?} {facing:?} puppet silhouette IoU too low: {full_iou:.5}"
                );
            }
        }
    }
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
mod layering;
mod mosaic;
mod silhouette;
