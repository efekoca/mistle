use super::*;
use crate::cat::Beat;
use std::collections::VecDeque;

// At 0.25 pt/px (4 px/pt, 16 px^2/pt^2), a single 3x atlas texel on a grazing diagonal
// edge covers (4/3)^2 = 1.78 px^2 (1-3 rasterized pixels). Any 8-connected component of
// >= 4 px^2 (>= 0.25 pt^2) is a real detached fragment rather than anti-aliasing fringe.
const ALPHA_MASK: f32 = 0.1;
const MIN_ISLAND_PX: usize = 4;
const RENDER_SIDE: usize = 512;
const RENDER_PT_PER_PX: f32 = 0.25;

#[derive(Clone, Copy, Debug)]
struct Component {
    pixels: usize,
    min_x: usize,
    min_y: usize,
    max_x: usize,
    max_y: usize,
}

impl Component {
    fn center_pt(self) -> [f32; 2] {
        let half = RENDER_SIDE as f32 * 0.5;
        let cx = 0.5 * (self.min_x + self.max_x) as f32 + 0.5;
        let cy = 0.5 * (self.min_y + self.max_y) as f32 + 0.5;
        [
            (cx - half) * RENDER_PT_PER_PX,
            (cy - half) * RENDER_PT_PER_PX,
        ]
    }
}

struct IslandScanner {
    visited: Vec<u32>,
    stamp: u32,
    queue: VecDeque<(usize, usize)>,
}

impl IslandScanner {
    fn new() -> Self {
        Self {
            visited: vec![0; RENDER_SIDE * RENDER_SIDE],
            stamp: 0,
            queue: VecDeque::with_capacity(2048),
        }
    }

    /// Returns `(kept_components, max_sub_threshold_px)` sorted largest first for `alpha >= ALPHA_MASK`.
    /// Callers sample with `snow = 0.0` so detached-by-design snow caps and `Shake` snow spray
    /// flakes (as well as the play ball) are excluded while every fur/body/head triangle is tested.
    fn scan(&mut self, pose: &Pose) -> (Vec<Component>, usize) {
        let img = render_mesh_at(pose, RENDER_SIDE, RENDER_PT_PER_PX);
        self.stamp = self.stamp.wrapping_add(1);
        if self.stamp == 0 {
            self.visited.fill(0);
            self.stamp = 1;
        }
        let stamp = self.stamp;
        let mut comps = Vec::new();
        for y in 0..RENDER_SIDE {
            let row = y * RENDER_SIDE;
            for x in 0..RENDER_SIDE {
                let idx = row + x;
                if self.visited[idx] == stamp || img[idx][3] < ALPHA_MASK {
                    continue;
                }
                self.visited[idx] = stamp;
                self.queue.push_back((x, y));
                let mut comp = Component {
                    pixels: 0,
                    min_x: x,
                    min_y: y,
                    max_x: x,
                    max_y: y,
                };
                while let Some((cx, cy)) = self.queue.pop_front() {
                    comp.pixels += 1;
                    comp.min_x = comp.min_x.min(cx);
                    comp.min_y = comp.min_y.min(cy);
                    comp.max_x = comp.max_x.max(cx);
                    comp.max_y = comp.max_y.max(cy);
                    let x0 = cx.saturating_sub(1);
                    let x1 = (cx + 1).min(RENDER_SIDE - 1);
                    let y0 = cy.saturating_sub(1);
                    let y1 = (cy + 1).min(RENDER_SIDE - 1);
                    for ny in y0..=y1 {
                        let nrow = ny * RENDER_SIDE;
                        for nx in x0..=x1 {
                            let nidx = nrow + nx;
                            if self.visited[nidx] != stamp && img[nidx][3] >= ALPHA_MASK {
                                self.visited[nidx] = stamp;
                                self.queue.push_back((nx, ny));
                            }
                        }
                    }
                }
                comps.push(comp);
            }
        }
        comps.sort_by_key(|a| std::cmp::Reverse(a.pixels));
        let mut kept = Vec::new();
        let mut max_aa = 0usize;
        for c in comps {
            if c.pixels >= MIN_ISLAND_PX {
                kept.push(c);
            } else {
                max_aa = max_aa.max(c.pixels);
            }
        }
        (kept, max_aa)
    }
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

fn format_islands(kept: &[Component]) -> String {
    if kept.is_empty() {
        return "0 components (empty mask)".to_owned();
    }
    kept.iter()
        .map(|c| {
            let p = c.center_pt();
            let half = RENDER_SIDE as f32 * 0.5;
            let x0 = (c.min_x as f32 - half) * RENDER_PT_PER_PX;
            let x1 = (c.max_x as f32 - half) * RENDER_PT_PER_PX;
            let y0 = (c.min_y as f32 - half) * RENDER_PT_PER_PX;
            let y1 = (c.max_y as f32 - half) * RENDER_PT_PER_PX;
            format!(
                "{}px@({:.1},{:.1})[{:.1}..{:.1},{:.1}..{:.1}]",
                c.pixels, p[0], p[1], x0, x1, y0, y1
            )
        })
        .collect::<Vec<_>>()
        .join(" | ")
}

fn check_pose(
    scanner: &mut IslandScanner,
    pose: &Pose,
    label: &str,
    frame_idx: usize,
    findings: &mut Vec<String>,
    max_aa: &mut usize,
) {
    let (kept, aa) = scanner.scan(pose);
    *max_aa = (*max_aa).max(aa);
    if kept.len() != 1 {
        findings.push(format!(
            "{label} f{frame_idx}: {} components ({})",
            kept.len(),
            format_islands(&kept)
        ));
    }
}

fn is_lying(state: State) -> bool {
    matches!(state, Loaf | LieDown | Sleep | WakeUp)
}

/// Verifies that the lying family (`Loaf`, `LieDown`, `Sleep`, `WakeUp`), its live sub-beats,
/// and all allowed joins touching the lying family (including `Player` blends and dock drops
/// `Loaf/Sleep -> Land`) stay strictly one 8-connected silhouette on every 30 Hz frame.
#[test]
fn lying_family_and_allowed_joins_stay_in_one_piece() {
    let t = CatTiming::default();
    let mut scanner = IslandScanner::new();
    let mut findings = Vec::new();
    let mut max_aa = 0usize;
    let mut frames_checked = 0usize;

    for facing in [Facing::Right, Facing::Left] {
        for reduced in [false, true] {
            let mode = reduced as usize;
            let motion = if reduced { "reduced" } else { "normal" };

            // 1. All stages of Loaf, LieDown, Sleep, WakeUp at 30 Hz.
            for state in [Loaf, LieDown, Sleep, WakeUp] {
                let clip = *t.clip(state);
                for (stage, duration) in stages_for(&t, clip, reduced) {
                    if duration == 0 && stage != Stage::Clip {
                        continue;
                    }
                    let steps = (duration * 30).div_ceil(1000);
                    let label = format!("{state:?} {facing:?} {motion} {stage:?}");
                    for i in 0..=steps {
                        let ms = (i as f64 * STEP).min(duration as f64);
                        let f = frame(clip, facing, reduced, false, stage, ms);
                        let pose = sample(&f, 0.0).unwrap();
                        check_pose(
                            &mut scanner,
                            &pose,
                            &label,
                            i as usize,
                            &mut findings,
                            &mut max_aa,
                        );
                        frames_checked += 1;
                    }
                }
            }

            // 2. Live lying sub-beats in Loaf Hold and Sleep Hold.
            let beats: &[(State, Stage, Beat, Ms)] = &[
                (
                    Loaf,
                    Stage::Hold,
                    Beat::SitSigh,
                    if reduced { 3200 } else { 2200 },
                ),
                (
                    Loaf,
                    Stage::Hold,
                    Beat::HeadGlance,
                    if reduced { 1200 } else { 900 },
                ),
                (Loaf, Stage::Hold, Beat::EarTwitch, 240),
                (
                    Sleep,
                    Stage::Clip,
                    Beat::SleepSigh,
                    if reduced { 4800 } else { 3200 },
                ),
                (Sleep, Stage::Clip, Beat::DreamTwitch, 340),
            ];
            for &(state, stage, beat, dur) in beats {
                let clip = *t.clip(state);
                let steps = (dur * 30).div_ceil(1000);
                let label = format!("{state:?}+{beat:?} {facing:?} {motion}");
                for i in 0..=steps {
                    let ms = (i as f64 * STEP).min(dur as f64);
                    let mut f = frame(clip, facing, reduced, false, stage, 0.0);
                    f.beat = Some((beat, ms));
                    if beat == Beat::HeadGlance {
                        f.glance = 1.0;
                    }
                    let pose = sample(&f, 0.0).unwrap();
                    check_pose(
                        &mut scanner,
                        &pose,
                        &label,
                        i as usize,
                        &mut findings,
                        &mut max_aa,
                    );
                    frames_checked += 1;
                }
            }

            // 3. Every allowed join touching a lying state, played through `Player::sample`
            // (including the `Event::SupportLowered` path `{Loaf, LieDown, Sleep, WakeUp} -> Land`
            // across the full `Land` duration, and up to 240 ms entry-blend for other targets).
            for clip in t.clips {
                for &from in clip.from {
                    if !is_lying(from) && !is_lying(clip.state) {
                        continue;
                    }
                    let before = *t.clip(from);
                    let (stage, end_ms) = match (from, clip.state) {
                        (Loaf | Petted, Sit) | (Petted, Loaf) => (Stage::Exit, before.exit[mode]),
                        _ => (Stage::Clip, before.duration[mode]),
                    };
                    let mut player = Player::default();
                    let a = frame(before, facing, reduced, false, stage, end_ms as f64);
                    let p0 = player.sample(&a, 0.0).unwrap();
                    let label = format!("{from:?}->{:?} {facing:?} {motion}", clip.state);
                    check_pose(&mut scanner, &p0, &label, 0, &mut findings, &mut max_aa);
                    frames_checked += 1;
                    let after_dur = if clip.state == Land {
                        clip.duration[mode]
                    } else {
                        clip.duration[mode].min(240)
                    };
                    let steps = (after_dur * 30).div_ceil(1000).max(1);
                    for i in 0..=steps {
                        let ms = (i as f64 * STEP).min(clip.duration[mode] as f64);
                        let b = frame(clip, a.facing, reduced, false, Stage::Clip, ms);
                        let p = player.sample(&b, 0.0).unwrap();
                        check_pose(
                            &mut scanner,
                            &p,
                            &label,
                            i as usize + 1,
                            &mut findings,
                            &mut max_aa,
                        );
                        frames_checked += 1;
                    }
                }
            }

            // 4. Dock support-loss drops (`sample_with_fall`) from all lying states (`Loaf`,
            // `LieDown` mid/end, `Sleep`, `WakeUp` mid) into `Land`.
            let land_clip = *t.clip(Land);
            let contact = land_clip.markers[0].0[0] as f64;
            let eff_fall = if reduced {
                land_clip.markers[0].0[1]
            } else {
                250
            };
            let total_ms = eff_fall + (land_clip.duration[mode] - land_clip.markers[0].0[mode]);
            let lying_drops: &[(State, Stage, f64, &str)] = &[
                (Loaf, Stage::Hold, 0.0, "dock-loaf"),
                (
                    LieDown,
                    Stage::Clip,
                    t.clip(LieDown).duration[mode] as f64 * 0.5,
                    "dock-liedown-mid",
                ),
                (
                    LieDown,
                    Stage::Clip,
                    t.clip(LieDown).duration[mode] as f64,
                    "dock-liedown-end",
                ),
                (Sleep, Stage::Hold, 0.0, "dock-sleep"),
                (
                    WakeUp,
                    Stage::Clip,
                    t.clip(WakeUp).duration[mode] as f64 * 0.5,
                    "dock-wakeup-mid",
                ),
            ];
            for &(from, from_stage, from_ms, tag) in lying_drops {
                let mut player = Player::default();
                let before_f = frame(*t.clip(from), facing, reduced, false, from_stage, from_ms);
                player.sample(&before_f, 0.0).unwrap();
                let label = format!("{from:?}->Land({tag}) {facing:?} {motion}");
                let steps = (total_ms * 30).div_ceil(1000);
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
                    let pose = player.sample_with_fall(&f, 0.0, eff_fall as f32).unwrap();
                    check_pose(
                        &mut scanner,
                        &pose,
                        &label,
                        i as usize,
                        &mut findings,
                        &mut max_aa,
                    );
                    frames_checked += 1;
                }
            }
        }
    }

    println!(
        "lying one-piece gate: {frames_checked} frames checked, max sub-threshold AA speck = {max_aa} px^2 (threshold >= {MIN_ISLAND_PX} px^2)"
    );
    assert!(
        findings.is_empty(),
        "Detached silhouette islands in lying family ({} frames):\n{}",
        findings.len(),
        findings.join("\n")
    );
}

/// Verifies every non-lying clip (including `Land`, `Dangle`, and seated/standing `Turn`) and
/// live drop-release joins (`Dangle/Stand/Walk/Sit -> Land`) stay one 8-connected silhouette.
#[test]
fn all_other_clips_and_drop_joins_stay_in_one_piece() {
    let t = CatTiming::default();
    let mut scanner = IslandScanner::new();
    let mut findings = Vec::new();
    let mut max_aa = 0usize;
    let mut frames_checked = 0usize;

    for clip in t.clips {
        if is_lying(clip.state) {
            continue;
        }
        for seated in [false, true] {
            if seated && clip.state != Turn {
                continue;
            }
            let clip = clip.for_posture(seated);
            let suffix = if seated { "-seated" } else { "" };
            for facing in [Facing::Right, Facing::Left] {
                for reduced in [false, true] {
                    let motion = if reduced { "reduced" } else { "normal" };
                    for (stage, duration) in stages_for(&t, clip, reduced) {
                        if duration == 0 && stage != Stage::Clip {
                            continue;
                        }
                        let steps = (duration * 30).div_ceil(1000);
                        let label =
                            format!("{:?}{suffix} {facing:?} {motion} {stage:?}", clip.state);
                        for i in 0..=steps {
                            let ms = (i as f64 * STEP).min(duration as f64);
                            let f = frame(clip, facing, reduced, seated, stage, ms);
                            let pose = sample(&f, 0.0).unwrap();
                            check_pose(
                                &mut scanner,
                                &pose,
                                &label,
                                i as usize,
                                &mut findings,
                                &mut max_aa,
                            );
                            frames_checked += 1;
                        }
                    }
                }
            }
        }
    }

    // Live drop-release joins (`Dangle -> Land` low/carry/high, `Stand/Walk/Sit -> Land`).
    let land_clip = *t.clip(Land);
    let contact = land_clip.markers[0].0[0] as f64;
    let drops: &[(State, Stage, f64, Ms, &str)] = &[
        (Dangle, Stage::Hold, 0.0, 160, "drop-low"),
        (Dangle, Stage::Hold, 0.0, 310, "carry"),
        (Dangle, Stage::Hold, 0.0, 532, "drop-high"),
        (Stand, Stage::Hold, 0.0, 250, "dock-stand"),
        (Walk, Stage::Clip, 240.0, 250, "dock-walk"),
        (Sit, Stage::Hold, 0.0, 250, "dock-sit"),
    ];
    for facing in [Facing::Right, Facing::Left] {
        for reduced in [false, true] {
            let mode = reduced as usize;
            let motion = if reduced { "reduced" } else { "normal" };
            for &(from, stage, from_ms, fall_ms, tag) in drops {
                let eff_fall = if reduced {
                    land_clip.markers[0].0[1]
                } else {
                    fall_ms
                };
                let total_ms = eff_fall + (land_clip.duration[mode] - land_clip.markers[0].0[mode]);
                let mut player = Player::default();
                let before_f = frame(*t.clip(from), facing, reduced, false, stage, from_ms);
                player.sample(&before_f, 0.0).unwrap();
                let label = format!("{from:?}->Land({tag}) {facing:?} {motion}");
                let steps = (total_ms * 30).div_ceil(1000);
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
                    let pose = player.sample_with_fall(&f, 0.0, eff_fall as f32).unwrap();
                    check_pose(
                        &mut scanner,
                        &pose,
                        &label,
                        i as usize,
                        &mut findings,
                        &mut max_aa,
                    );
                    frames_checked += 1;
                }
            }
        }
    }

    println!(
        "all-other-clips one-piece gate: {frames_checked} frames checked, max sub-threshold AA speck = {max_aa} px^2 (threshold >= {MIN_ISLAND_PX} px^2)"
    );
    assert!(
        findings.is_empty(),
        "Detached silhouette islands in non-lying clips ({} frames):\n{}",
        findings.len(),
        findings.join("\n")
    );
}
