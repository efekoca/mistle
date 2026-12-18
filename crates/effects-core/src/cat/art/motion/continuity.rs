use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

// Facial expressions are still swapped by tile. Only swaps within the same
// head view angle are exempt; changing to another view's face is a view cut.
const FACE_EXPRESSIONS: &[&[&str]] = &[
    &["cat-profile-face-open", "cat-profile-face-blink"],
    &["cat-left-profile-face-open", "cat-left-profile-face-blink"],
    &[
        "cat-face-open",
        "cat-face-blink",
        "cat-face-half-closed",
        "cat-face-happy",
        "cat-face-startled",
        "cat-focus-face",
        "cat-face-yawn",
        "cat-face-loaf-eye",
    ],
    &[
        "cat-left-face-open",
        "cat-left-face-blink",
        "cat-left-face-half-closed",
        "cat-left-face-happy",
        "cat-left-face-startled",
        "cat-left-focus-face",
        "cat-left-face-yawn",
        "cat-left-face-loaf-eye",
    ],
    &[
        "cat-front-face-open",
        "cat-front-face-blink",
        "cat-front-face-half-closed",
        "cat-front-face-happy",
        "cat-front-face-startled",
    ],
    &["cat-oblique-face", "cat-oblique-blink"],
    &["cat-left-oblique-face", "cat-left-oblique-blink"],
];

// Clips whose parts keep fixed tiles throughout playback and across allowed
// joins between them with zero tile swaps (including zero face expression swaps).
const STABLE: &[State] = &[
    Stand, Start, Walk, Stop, Stretch, Sit, Yawn, Shake, Petted, Loaf, LieDown, Sleep, WakeUp,
    Dangle, Turn, StandToSit, SitToStand, Crouch, Bat, Pounce, Hug, Land, Startled, SitFront,
    Carried,
];

// Clips guarded by the motion-compensated residual gate.
const CONTINUOUS: &[State] = &[
    Walk, Turn, StandToSit, SitToStand, Yawn, Petted, Loaf, LieDown, WakeUp, Crouch, Bat, Pounce,
    Hug, Land, Startled, SitFront, Carried, Dangle,
];

const BLOCK: usize = 8;
// ±8 px at render()'s 0.25 pt/px grid equals ±2 pt, matching the reference tool.
const SEARCH_RADIUS: i32 = 8;
// Calibrated at 0.25 pt/px (512x512, ±2 pt search):
// - Walk (max 2.13%), StandToSit (2.05%), SitToStand (2.44%), Yawn (1.84%), Petted (2.75%),
//   SitFront (2.38%), Dangle (2.29%), Crouch, Bat, Land, and Startled all stay within 2.75%
//   at 30 Hz across facings & modes.
// - Seated 90-deg Turn in 1.6 s has worst frame 2.76% (avg 1.31%); threshold 3.00%.
// - Standing 180-deg Turn in 1.2 s (max 3.49%), Hug's 180-deg supine roll/recovery in
//   400-420 ms, and Left-facing Carried (75-deg turn + lift in 0.72 s, max 3.88%; Right <= 2.75%)
//   share 4.20%, rejecting legacy tile-swapping cuts (~7.5-10%).
// - Pounce launches ballistically across 17-21 pt in 210 ms (2.70-3.33 pt/frame =
//   10.8-13.3 px/frame), exceeding ±SEARCH_RADIUS (±8 px = ±2.0 pt) on every foreground
//   pixel; worst 30 Hz frame is 11.86% (Left) / 11.58% (Right), guarded at 12.50%.
fn max_residual(state: State, seated: bool) -> f32 {
    match (state, seated) {
        (Turn, true) => 3.00,
        (Turn, false) | (Hug, _) | (Carried, _) => 4.20,
        (Pounce, _) => 12.50,
        _ => 2.75,
    }
}

#[derive(Clone, Copy)]
struct TileDiff {
    part: &'static str,
    old: Option<&'static str>,
    new: Option<&'static str>,
}

fn tile_names() -> Vec<&'static str> {
    ART["atlas"]["tileOrder"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect()
}

fn tile_diffs(a: &Pose, b: &Pose, names: &[&'static str]) -> Vec<TileDiff> {
    if a.uses_unified_body() || b.uses_unified_body() {
        let mut la: BTreeMap<&'static str, &'static str> = BTreeMap::new();
        let mut lb: BTreeMap<&'static str, &'static str> = BTreeMap::new();
        a.visit_drawn_tiles(|layer, tile| {
            la.insert(layer, names[tile]);
        });
        b.visit_drawn_tiles(|layer, tile| {
            lb.insert(layer, names[tile]);
        });
        let mut keys: BTreeSet<&'static str> = BTreeSet::new();
        keys.extend(la.keys().copied());
        keys.extend(lb.keys().copied());
        let mut diffs = Vec::new();
        for part in keys {
            let old = la.get(part).copied();
            let new = lb.get(part).copied();
            if old != new {
                diffs.push(TileDiff { part, old, new });
            }
        }
        return diffs;
    }
    let mut diffs = Vec::new();
    for (id, &part) in NAMES.iter().enumerate() {
        let is_snow = SNOW.contains(&id);
        let tile = |pose: &Pose| {
            pose.part(part)
                .filter(|p| is_snow || p.opacity > 0.)
                .map(|p| names[p.tile])
        };
        let old = tile(a);
        let new = tile(b);
        if old != new {
            diffs.push(TileDiff { part, old, new });
        }
    }
    diffs
}

fn is_face_expression(diff: TileDiff) -> bool {
    if diff.part != "face" {
        return false;
    }
    let (Some(old), Some(new)) = (diff.old, diff.new) else {
        return false;
    };
    FACE_EXPRESSIONS
        .iter()
        .any(|group| group.contains(&old) && group.contains(&new))
}

fn stages_for(t: &CatTiming, clip: Clip, reduced: bool) -> [(Stage, Ms); 3] {
    let mode = reduced as usize;
    let hold = match clip.state {
        Stand => BREATH_CYCLE[mode].0 as Ms,
        Petted => t.pet_sway,
        _ => 0,
    };
    [
        (Stage::Clip, clip.duration[mode]),
        (Stage::Hold, hold),
        (Stage::Exit, clip.exit[mode]),
    ]
}

fn sample_stage(
    clip: Clip,
    facing: Facing,
    reduced: bool,
    seated: bool,
    stage: Stage,
    duration: Ms,
) -> Vec<(usize, f64, Pose)> {
    (0..=(duration * 30).div_ceil(1000))
        .map(|i| {
            let ms = (i as f64 * STEP).min(duration as f64);
            let f = frame(clip, facing, reduced, seated, stage, ms);
            (i as usize, ms, sample(&f, 1.).unwrap())
        })
        .collect()
}

fn join_applies(from: State, to: State, seated: bool) -> bool {
    let posture = match (from, to) {
        (Turn, Sit) | (Sit, Turn) => Some(true),
        (Turn, Stand) | (Stand, Turn) => Some(false),
        (Turn, _) => None,
        _ => Some(false),
    };
    posture.is_none_or(|p| p == seated)
}

// Last frame of `before` and authored first frame of `after` (before entryBlend),
// so interrupting joins that cut tiles at the end of entryBlend are visible.
fn join_endpoints(
    t: &CatTiming,
    before: Clip,
    after: Clip,
    facing: Facing,
    reduced: bool,
    seated: bool,
) -> (Pose, Pose, usize) {
    let mode = reduced as usize;
    let before = if reduced && after.state == Sit && matches!(before.state, Pounce | Hug) {
        *t.clip(Bat)
    } else {
        before
    };
    let mut stage = Stage::Clip;
    let mut end = before.duration[mode];
    match (before.state, after.state) {
        (Pounce | Hug, _) if reduced => {}
        (Pounce, Hug) => {
            end = before
                .markers
                .iter()
                .find(|m| m.1 == Cue::HugBranch)
                .unwrap()
                .0[mode];
        }
        (Crouch, Bat) => end = CROUCH_HOLD[mode],
        (SitFront | Crouch | Loaf | Petted, Sit) | (Petted, Loaf) => {
            stage = Stage::Exit;
            end = before.exit[mode];
        }
        _ => {}
    }
    let a = frame(before, facing, reduced, seated, stage, end as f64);
    let b = frame(after, a.facing, reduced, seated, Stage::Clip, 0.);
    (
        sample(&a, 0.).unwrap(),
        sample(&b, 0.).unwrap(),
        (end * 30).div_ceil(1000) as usize,
    )
}

fn format_tile(tile: Option<&str>) -> &str {
    tile.unwrap_or("(absent)")
}

fn quantize(img: &[[f32; 4]]) -> Vec<[u8; 4]> {
    img.iter()
        .map(|p| {
            [
                (p[0].clamp(0., 1.) * 255. + 0.5) as u8,
                (p[1].clamp(0., 1.) * 255. + 0.5) as u8,
                (p[2].clamp(0., 1.) * 255. + 0.5) as u8,
                (p[3].clamp(0., 1.) * 255. + 0.5) as u8,
            ]
        })
        .collect()
}

fn spiral_shifts(radius: i32) -> Vec<(i32, i32)> {
    let mut shifts = Vec::with_capacity(((2 * radius + 1) * (2 * radius + 1)) as usize);
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            if dx != 0 || dy != 0 {
                shifts.push((dx, dy));
            }
        }
    }
    shifts.sort_by_key(|&(dx, dy)| (dx * dx + dy * dy, dy.abs(), dx.abs()));
    shifts
}

#[inline]
fn block_sad(
    a: &[[u8; 4]],
    b: &[[u8; 4]],
    side: usize,
    [bx, by]: [usize; 2],
    [sx, sy]: [usize; 2],
    limit: u32,
) -> u32 {
    let mut s = 0u32;
    for row in 0..BLOCK {
        let rb = &b[(by + row) * side + bx..(by + row) * side + bx + BLOCK];
        let ra = &a[(sy + row) * side + sx..(sy + row) * side + sx + BLOCK];
        for col in 0..BLOCK {
            let pb = rb[col];
            let pa = ra[col];
            s += (pb[0] as i32 - pa[0] as i32).unsigned_abs()
                + (pb[1] as i32 - pa[1] as i32).unsigned_abs()
                + (pb[2] as i32 - pa[2] as i32).unsigned_abs();
        }
        if s >= limit {
            return limit;
        }
    }
    s
}

// Motion-compensated residual between consecutive rendered frames in percent:
// shift 8x8 blocks of the previous frame within ±SEARCH_RADIUS px, sum best
// RGB L1 residuals, and normalise by the union fur alpha area of the pair.
fn residual(a: &[[u8; 4]], b: &[[u8; 4]], side: usize, shifts: &[(i32, i32)]) -> f32 {
    let mut area = 0u64;
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (side, side, 0usize, 0usize);
    for y in 0..side {
        let row = y * side;
        for x in 0..side {
            let alpha = a[row + x][3].max(b[row + x][3]);
            if alpha != 0 {
                area += u64::from(alpha);
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if area == 0 {
        return 0.;
    }
    let x0 = min_x & !(BLOCK - 1);
    let y0 = min_y & !(BLOCK - 1);
    let x1 = (max_x & !(BLOCK - 1)).min(side - BLOCK);
    let y1 = (max_y & !(BLOCK - 1)).min(side - BLOCK);
    let max_origin = (side - BLOCK) as i32;

    let mut total = 0u64;
    let mut prev = (0i32, 0i32);
    for by in (y0..=y1).step_by(BLOCK) {
        for bx in (x0..=x1).step_by(BLOCK) {
            let mut any = false;
            let mut sad0 = 0u32;
            for row in 0..BLOCK {
                let rb = &b[(by + row) * side + bx..(by + row) * side + bx + BLOCK];
                let ra = &a[(by + row) * side + bx..(by + row) * side + bx + BLOCK];
                for col in 0..BLOCK {
                    let pb = rb[col];
                    let pa = ra[col];
                    any |= (pa[3] | pb[3]) != 0;
                    sad0 += (pb[0] as i32 - pa[0] as i32).unsigned_abs()
                        + (pb[1] as i32 - pa[1] as i32).unsigned_abs()
                        + (pb[2] as i32 - pa[2] as i32).unsigned_abs();
                }
            }
            if !any || sad0 == 0 {
                continue;
            }
            let mut best = sad0;
            let mut best_shift = (0, 0);
            if prev != (0, 0) {
                let sx = bx as i32 + prev.0;
                let sy = by as i32 + prev.1;
                if (0..=max_origin).contains(&sx) && (0..=max_origin).contains(&sy) {
                    let s = block_sad(a, b, side, [bx, by], [sx as usize, sy as usize], best);
                    if s < best {
                        best = s;
                        best_shift = prev;
                    }
                }
            }
            if best > 0 {
                for &(dx, dy) in shifts {
                    if (dx, dy) == prev {
                        continue;
                    }
                    let sx = bx as i32 + dx;
                    let sy = by as i32 + dy;
                    if !(0..=max_origin).contains(&sx) || !(0..=max_origin).contains(&sy) {
                        continue;
                    }
                    let s = block_sad(a, b, side, [bx, by], [sx as usize, sy as usize], best);
                    if s < best {
                        best = s;
                        best_shift = (dx, dy);
                        if best == 0 {
                            break;
                        }
                    }
                }
            }
            prev = best_shift;
            total += u64::from(best);
        }
    }
    // area is sum of max alpha in 0..=255, so pixel area is area/255 and
    // total / (pixel_area * 3 * 255) simplifies to total / (area * 3).
    (100. * total as f64 / (area as f64 * 3.)) as f32
}

#[test]
fn stable_clips_keep_fixed_tiles() {
    let names = tile_names();
    let t = CatTiming::default();
    let mut report = Report::default();
    let check_diffs = |report: &mut Report, a: &Pose, b: &Pose| {
        if a.uses_unified_body() {
            assert!(a.uses_head_puppet(), "{} dropped puppet head", report.label);
        }
        if b.uses_unified_body() {
            assert!(b.uses_head_puppet(), "{} dropped puppet head", report.label);
        }
        for diff in tile_diffs(a, b, &names) {
            report.check(
                diff.part,
                &format!("{}->{}", format_tile(diff.old), format_tile(diff.new)),
                1.,
                0.,
            );
        }
    };

    for facing in [Facing::Left, Facing::Right] {
        for reduced in [false, true] {
            let motion = if reduced { "reduced" } else { "normal" };
            for &state in STABLE {
                for seated in [false, true] {
                    if seated && state != Turn {
                        continue;
                    }
                    let clip = t.clip(state).for_posture(seated);
                    let suffix = if seated { "-seated" } else { "" };
                    let mut prev_stage_end: Option<Pose> = None;
                    for (stage, duration) in stages_for(&t, clip, reduced) {
                        if duration == 0 && stage != Stage::Clip {
                            continue;
                        }
                        let samples = sample_stage(clip, facing, reduced, seated, stage, duration);
                        report.label = format!("{facing:?} {motion} {state:?}{suffix} {stage:?}");
                        if let Some(last) = prev_stage_end {
                            report.frame = 0;
                            check_diffs(&mut report, &last, &samples[0].2);
                        }
                        for w in samples.windows(2) {
                            report.frame = w[1].0;
                            check_diffs(&mut report, &w[0].2, &w[1].2);
                        }
                        // Also check authored keyframes so a sub-frame swap cannot slip past 30 Hz.
                        let start = frame(clip, facing, reduced, seated, stage, 0.);
                        if let Some(animation) = set(facing).animation(&start) {
                            let mode = reduced as usize;
                            let keys = match stage {
                                Stage::Clip => animation.entry[mode],
                                Stage::Exit => animation.exit[mode],
                                _ => &[],
                            };
                            for k in keys.iter().filter(|k| k.ms > 0.) {
                                let ms = f64::from(k.ms);
                                let [a, b] = [(ms - 1.).max(0.), ms].map(|at| {
                                    sample(&frame(clip, facing, reduced, seated, stage, at), 1.)
                                        .unwrap()
                                });
                                report.frame = (ms / STEP).ceil() as usize;
                                check_diffs(&mut report, &a, &b);
                            }
                        }
                        prev_stage_end = samples.last().map(|s| s.2);
                    }

                    for &from in clip.from {
                        if !STABLE.contains(&from) || !join_applies(from, state, seated) {
                            continue;
                        }
                        let (left, right, at) = join_endpoints(
                            &t,
                            t.clip(from).for_posture(seated),
                            clip,
                            facing,
                            reduced,
                            seated,
                        );
                        report.label =
                            format!("{facing:?} {motion} {from:?}->{state:?}{suffix} Join");
                        report.frame = at;
                        check_diffs(&mut report, &left, &right);
                    }
                }
            }
        }
    }
    report.finish();
}

#[test]
fn continuous_clips_stay_within_motion_residual() {
    let t = CatTiming::default();
    let shifts = spiral_shifts(SEARCH_RADIUS);
    let mut report = Report::default();

    for facing in [Facing::Left, Facing::Right] {
        for reduced in [false, true] {
            let motion = if reduced { "reduced" } else { "normal" };
            for &state in CONTINUOUS {
                for seated in [false, true] {
                    if seated && state != Turn {
                        continue;
                    }
                    let clip = t.clip(state).for_posture(seated);
                    let suffix = if seated { "-seated" } else { "" };
                    let limit = max_residual(state, seated);
                    let mut prev_stage_last: Option<Vec<[u8; 4]>> = None;
                    for (stage, duration) in stages_for(&t, clip, reduced) {
                        if duration == 0 && stage != Stage::Clip {
                            continue;
                        }
                        let images: Vec<_> = (0..=(duration * 30).div_ceil(1000))
                            .map(|i| {
                                let ms = (i as f64 * STEP).min(duration as f64);
                                let f = frame(clip, facing, reduced, seated, stage, ms);
                                quantize(&render(&sample(&f, 1.).unwrap()))
                            })
                            .collect();
                        let side = images[0].len().isqrt();
                        assert_eq!(side * side, images[0].len());
                        report.label =
                            format!("{facing:?} {motion} {state:?}{suffix} {stage:?} continuity");
                        if let Some(prev) = &prev_stage_last {
                            report.frame = 0;
                            let value = residual(prev, &images[0], side, &shifts);
                            report.check("residual", "30Hz", value, limit);
                        }
                        for (i, pair) in images.windows(2).enumerate() {
                            report.frame = i + 1;
                            let value = residual(&pair[0], &pair[1], side, &shifts);
                            report.check("residual", "30Hz", value, limit);
                        }
                        prev_stage_last = images.into_iter().last();
                    }
                }
            }
        }
    }
    report.finish();
}

// Live drop-release joins (`Dangle -> Land`, `Walk/Stand/Sit -> Land`) run through
// `Player::sample_with_fall` across the full airborne window (`0..160 ms` local time,
// stretched across real `fall_ms`) into `Land`'s touchdown & recovery. Guard both
// zero tile swaps and 30 Hz motion-compensated residual without relaxing existing gates.
#[test]
fn drop_joins_stay_within_motion_residual_and_keep_fixed_tiles() {
    let t = CatTiming::default();
    let names = tile_names();
    let shifts = spiral_shifts(SEARCH_RADIUS);
    let land_clip = *t.clip(Land);
    let contact = land_clip.markers[0].0[0] as f64;
    let mut report = Report::default();

    // Test realistic drop durations: low release (160 ms), carry drop (310 ms),
    // high drop (532 ms), plus grounded Dock support loss from Stand / Walk / Sit (250 ms).
    //
    // Threshold justification (at 0.25 pt/px, 8x8 blocks, ±8 px = ±2.0 pt search radius):
    // - Profile support loss (`Stand`/`Walk -> Land`): limbs arch & reach down in place,
    //   measured max 3.62-4.35% Normal (1.73-2.18% RM) -> gated at 5.0% / 3.0%.
    // - Seated & lying support loss (`Sit`/`Loaf`/`Sleep -> Land` in 250 ms):
    //   `Sit` (45->90 deg) max 9.72% N / 5.64% RM -> gated at 11.0% / 7.0%;
    //   `Loaf` (curl=1 unfold + 45->90 deg) -> gated at 16.0% / 12.0%;
    //   `Sleep` (curl=2 full uncurl + 135 deg Left roll in 230 ms, max 20.59% N / 16.98% RM)
    //   -> gated at 22.0% / 18.0% with frame-1 release <= 10.0%.
    // - Full righting reflex (`Dangle -> Land`, 285-320 ms Normal / 340 ms RM): rotating a
    //   65 pt cat through 90 deg (Right) or 120 deg (Left) in ~9 frames moves head/rump by
    //   3.5-5.0 pt/frame (> ±2.0 pt search radius), measured max 10.87-14.35% Normal
    //   (10.34-13.60% RM) -> gated at 16.0% / 15.0%, plus frame-1 release <= 6.0%.
    // - Short-drop accelerated righting (`Dangle -> Land(drop-low)`, 147 ms = 5 frames):
    //   compressed 120 deg roll peaks at 25.33% Normal -> gated at 27.0% (RM 15.0%), with
    //   frame-1 release <= 15.0% (a 1-frame snap produces >45% on frame 1).
    struct DropScenario {
        from: State,
        stage: Stage,
        from_ms: f64,
        fall_ms: Ms,
        tag: &'static str,
        peak_n: f32,
        peak_rm: f32,
        avg_n: f32,
        f1_n: f32,
    }
    let scenarios: &[DropScenario] = &[
        DropScenario {
            from: Dangle,
            stage: Stage::Hold,
            from_ms: 0.0,
            fall_ms: 160,
            tag: "drop-low",
            peak_n: 27.0,
            peak_rm: 15.0,
            avg_n: 5.5,
            f1_n: 15.0,
        },
        DropScenario {
            from: Dangle,
            stage: Stage::Hold,
            from_ms: 0.0,
            fall_ms: 310,
            tag: "carry",
            peak_n: 16.0,
            peak_rm: 15.0,
            avg_n: 5.0,
            f1_n: 6.0,
        },
        DropScenario {
            from: Dangle,
            stage: Stage::Hold,
            from_ms: 0.0,
            fall_ms: 532,
            tag: "drop-high",
            peak_n: 16.0,
            peak_rm: 15.0,
            avg_n: 4.5,
            f1_n: 6.0,
        },
        DropScenario {
            from: Stand,
            stage: Stage::Hold,
            from_ms: 0.0,
            fall_ms: 250,
            tag: "dock-stand",
            peak_n: 5.0,
            peak_rm: 3.0,
            avg_n: 2.2,
            f1_n: 5.0,
        },
        DropScenario {
            from: Walk,
            stage: Stage::Clip,
            from_ms: 240.0,
            fall_ms: 250,
            tag: "dock-walk",
            peak_n: 5.0,
            peak_rm: 3.0,
            avg_n: 2.2,
            f1_n: 5.0,
        },
        DropScenario {
            from: Sit,
            stage: Stage::Hold,
            from_ms: 0.0,
            fall_ms: 250,
            tag: "dock-sit",
            peak_n: 11.0,
            peak_rm: 7.0,
            avg_n: 3.5,
            f1_n: 8.0,
        },
        DropScenario {
            from: Loaf,
            stage: Stage::Hold,
            from_ms: 0.0,
            fall_ms: 250,
            tag: "dock-loaf",
            peak_n: 16.0,
            peak_rm: 12.0,
            avg_n: 5.0,
            f1_n: 8.0,
        },
        DropScenario {
            from: Sleep,
            stage: Stage::Hold,
            from_ms: 0.0,
            fall_ms: 250,
            tag: "dock-sleep",
            peak_n: 22.0,
            peak_rm: 18.0,
            avg_n: 6.0,
            f1_n: 10.0,
        },
    ];

    for facing in [Facing::Left, Facing::Right] {
        for reduced in [false, true] {
            let mode = reduced as usize;
            let motion = if reduced { "reduced" } else { "normal" };
            for sc in scenarios {
                let eff_fall = if reduced {
                    land_clip.markers[0].0[1]
                } else {
                    sc.fall_ms
                };
                let peak_limit = if reduced { sc.peak_rm } else { sc.peak_n };
                let avg_limit = if reduced { sc.avg_n.min(4.5) } else { sc.avg_n };
                let f1_limit = if reduced { sc.f1_n.min(6.0) } else { sc.f1_n };
                let total_ms = eff_fall + (land_clip.duration[mode] - land_clip.markers[0].0[mode]);
                let from_clip = *t.clip(sc.from);
                let mut player = Player::default();
                let before_f = frame(from_clip, facing, reduced, false, sc.stage, sc.from_ms);
                let before_pose = player.sample(&before_f, 1.0).unwrap();
                let mut prev_pose = before_pose;
                let mut prev_img = quantize(&render(&before_pose));
                let side = prev_img.len().isqrt();
                let mut sum = 0.0f32;
                let mut count = 0usize;

                let steps = (total_ms * 30).div_ceil(1000);
                report.label = format!("{facing:?} {motion} {:?}->Land({})", sc.from, sc.tag);
                for i in 0..=steps {
                    let elapsed = (i as f64 * STEP).min(total_ms as f64);
                    let local_ms = if reduced {
                        elapsed
                    } else if elapsed < eff_fall as f64 {
                        elapsed * contact / eff_fall as f64
                    } else {
                        contact + (elapsed - eff_fall as f64)
                    };
                    let f = frame(land_clip, facing, reduced, false, Stage::Clip, local_ms);
                    let pose = player.sample_with_fall(&f, 1.0, eff_fall as f32).unwrap();
                    report.frame = i as usize;
                    assert!(pose.uses_unified_body() && pose.uses_head_puppet());
                    assert!(
                        consistent_view(&pose),
                        "{} frame {i} yaw diverged: head={} body={}",
                        report.label,
                        pose.head_yaw(),
                        pose.yaw()
                    );
                    for diff in tile_diffs(&prev_pose, &pose, &names) {
                        report.check(
                            diff.part,
                            &format!("{}->{}", format_tile(diff.old), format_tile(diff.new)),
                            1.,
                            0.,
                        );
                    }
                    let img = quantize(&render(&pose));
                    let value = residual(&prev_img, &img, side, &shifts);
                    report.check("residual", "30Hz", value, peak_limit);
                    if i == 1 {
                        report.check("release-frame-1", "30Hz", value, f1_limit);
                    }
                    sum += value;
                    count += 1;
                    prev_pose = pose;
                    prev_img = img;
                }
                let avg = sum / count.max(1) as f32;
                report.frame = 0;
                report.check("residual-avg", "30Hz", avg, avg_limit);
            }
        }
    }
    report.finish();
}

#[test]
#[ignore = "writes the per-clip and per-join tile change inventory report"]
fn tile_change_inventory() {
    let t = CatTiming::default();
    let names = tile_names();

    #[derive(Default)]
    struct ClipSummary {
        total: usize,
        body: usize,
        face_expr: usize,
        pairs: usize,
        parts: BTreeSet<&'static str>,
        runs: [usize; 4],
        details: String,
    }

    let mut clips: Vec<(String, ClipSummary)> = Vec::new();
    for clip in t.clips {
        for seated in [false, true] {
            if seated && clip.state != Turn {
                continue;
            }
            let clip = clip.for_posture(seated);
            let label = if seated {
                format!("{:?}-seated", clip.state)
            } else {
                format!("{:?}", clip.state)
            };
            let mut summary = ClipSummary::default();
            for (run_idx, (facing, reduced)) in [
                (Facing::Left, false),
                (Facing::Left, true),
                (Facing::Right, false),
                (Facing::Right, true),
            ]
            .into_iter()
            .enumerate()
            {
                let motion = if reduced { "reduced" } else { "normal" };
                for (stage, duration) in stages_for(&t, clip, reduced) {
                    if duration == 0 && stage != Stage::Clip {
                        continue;
                    }
                    let samples = sample_stage(clip, facing, reduced, seated, stage, duration);
                    for w in samples.windows(2) {
                        let diffs = tile_diffs(&w[0].2, &w[1].2, &names);
                        if diffs.is_empty() {
                            continue;
                        }
                        summary.pairs += 1;
                        summary.total += diffs.len();
                        summary.runs[run_idx] += diffs.len();
                        writeln!(
                            summary.details,
                            "- {facing:?} {motion} {stage:?} frame {}->{} ({:.0}->{:.0} ms):",
                            w[0].0, w[1].0, w[0].1, w[1].1
                        )
                        .unwrap();
                        for d in diffs {
                            let expr = is_face_expression(d);
                            if expr {
                                summary.face_expr += 1;
                            } else {
                                summary.body += 1;
                            }
                            summary.parts.insert(d.part);
                            let tag = if expr { " [face-expression]" } else { "" };
                            writeln!(
                                summary.details,
                                "  - `{}`: `{}` -> `{}`{tag}",
                                d.part,
                                format_tile(d.old),
                                format_tile(d.new)
                            )
                            .unwrap();
                        }
                    }
                }
            }
            clips.push((label, summary));
        }
    }

    #[derive(Default)]
    struct JoinSummary {
        total: usize,
        body: usize,
        face_expr: usize,
        runs: [usize; 4],
        parts: BTreeSet<&'static str>,
        details: String,
    }

    let mut joins: BTreeMap<String, JoinSummary> = BTreeMap::new();
    let mut total_joins_checked = 0usize;
    for (run_idx, (facing, reduced)) in [
        (Facing::Left, false),
        (Facing::Left, true),
        (Facing::Right, false),
        (Facing::Right, true),
    ]
    .into_iter()
    .enumerate()
    {
        let motion = if reduced { "reduced" } else { "normal" };
        for clip in t.clips {
            for seated in [false, true] {
                let clip = clip.for_posture(seated);
                for &from in clip.from {
                    if !join_applies(from, clip.state, seated) {
                        continue;
                    }
                    total_joins_checked += 1;
                    let (left, right, _) = join_endpoints(
                        &t,
                        t.clip(from).for_posture(seated),
                        clip,
                        facing,
                        reduced,
                        seated,
                    );
                    let diffs = tile_diffs(&left, &right, &names);
                    if diffs.is_empty() {
                        continue;
                    }
                    let from_name = if seated && from == Turn {
                        "Turn-seated".to_owned()
                    } else {
                        format!("{from:?}")
                    };
                    let to_name = if seated && clip.state == Turn {
                        "Turn-seated".to_owned()
                    } else {
                        format!("{:?}", clip.state)
                    };
                    let key = format!("{from_name} -> {to_name}");
                    let entry = joins.entry(key).or_default();
                    entry.total += diffs.len();
                    entry.runs[run_idx] += diffs.len();
                    writeln!(entry.details, "- {facing:?} {motion}:").unwrap();
                    for d in diffs {
                        let expr = is_face_expression(d);
                        if expr {
                            entry.face_expr += 1;
                        } else {
                            entry.body += 1;
                        }
                        entry.parts.insert(d.part);
                        let tag = if expr { " [face-expression]" } else { "" };
                        writeln!(
                            entry.details,
                            "  - `{}`: `{}` -> `{}`{tag}",
                            d.part,
                            format_tile(d.old),
                            format_tile(d.new)
                        )
                        .unwrap();
                    }
                }
            }
        }
    }

    let mut md = String::new();
    writeln!(md, "# Cat Tile-Change Inventory (30 Hz)\n").unwrap();
    writeln!(md, "## Clip Summary\n").unwrap();
    writeln!(
        md,
        "| Clip | Total | Body/view | Face expr | Pairs | L/N | L/RM | R/N | R/RM | Changed parts |"
    )
    .unwrap();
    writeln!(
        md,
        "| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |"
    )
    .unwrap();
    for (label, s) in &clips {
        let parts: Vec<&str> = s.parts.iter().copied().collect();
        writeln!(
            md,
            "| `{label}` | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            s.total,
            s.body,
            s.face_expr,
            s.pairs,
            s.runs[0],
            s.runs[1],
            s.runs[2],
            s.runs[3],
            if parts.is_empty() {
                "—".into()
            } else {
                parts.join(", ")
            }
        )
        .unwrap();
    }

    writeln!(md, "\n## Face Expression Exceptions\n").unwrap();
    for (i, group) in FACE_EXPRESSIONS.iter().enumerate() {
        writeln!(md, "{}. {}", i + 1, group.join(", ")).unwrap();
    }

    writeln!(
        md,
        "\n## Allowed Joins ({total_joins_checked} checked, {} with direct tile changes)\n",
        joins.len()
    )
    .unwrap();
    writeln!(
        md,
        "| Join | Total | Body/view | Face expr | L/N | L/RM | R/N | R/RM | Parts |"
    )
    .unwrap();
    writeln!(
        md,
        "| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |"
    )
    .unwrap();
    for (key, s) in &joins {
        writeln!(
            md,
            "| `{key}` | {} | {} | {} | {} | {} | {} | {} | {} |",
            s.total,
            s.body,
            s.face_expr,
            s.runs[0],
            s.runs[1],
            s.runs[2],
            s.runs[3],
            s.parts.len()
        )
        .unwrap();
    }

    writeln!(md, "\n## Clip Details\n").unwrap();
    for (label, s) in &clips {
        if s.details.is_empty() {
            continue;
        }
        writeln!(md, "### `{label}` ({} changes)\n\n{}", s.total, s.details).unwrap();
    }

    writeln!(md, "## Join Details\n").unwrap();
    for (key, s) in &joins {
        writeln!(md, "### `{key}` ({} changes)\n\n{}", s.total, s.details).unwrap();
    }

    let path = std::env::var_os("MISTLE_CAT_INVENTORY")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/cat-tile-inventory.md")
        });
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(&path, &md).unwrap();
    println!("Wrote inventory ({} bytes) to {}", md.len(), path.display());
}
