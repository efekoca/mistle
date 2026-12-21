use super::*;
use crate::cat::art::puppet::body::BEFORE_HEAD_LAYER_COUNT;
use crate::cat::art::puppet::{CAT_MAX_INDICES, CAT_MAX_VERTICES};
use crate::rig::puppet::MeshBuffer;

const ALL_STATES: &[State] = &[
    Sit, SitFront, Loaf, LieDown, Sleep, WakeUp, Yawn, SitToStand, Stand, StandToSit, Stretch,
    Start, Walk, Stop, Turn, Crouch, Bat, Pounce, Hug, Shake, Petted, Carried, Dangle, Land,
    Startled,
];

// At four pixels per point, limit isolated layer swaps to 4 pt² and
// faster transitions (including airborne righting) to 8 pt².
const MAX_CLIP_SWITCH_POP_PX: usize = 64;
const MAX_JOIN_SWITCH_POP_PX: usize = 128;

/// Reusable scratch rasterizer at `0.25 pt/px` for per-pixel occlusion and order-switch pop gates.
struct LayerRaster {
    side: usize,
    buf: MeshBuffer,
    spans: Vec<(&'static str, usize, usize)>,
    top_layer: Vec<usize>,
    top_depth: Vec<f32>,
    max_depth: Vec<f32>,
    occluded_by_head: Vec<bool>,
}

impl LayerRaster {
    fn new(side: usize) -> Self {
        let n = side * side;
        Self {
            side,
            buf: MeshBuffer::with_capacity(CAT_MAX_VERTICES, CAT_MAX_INDICES),
            spans: Vec::with_capacity(64),
            top_layer: vec![0; n],
            top_depth: vec![f32::NEG_INFINITY; n],
            max_depth: vec![f32::NEG_INFINITY; n],
            occluded_by_head: vec![false; n],
        }
    }

    fn mesh_center(&self) -> [f32; 2] {
        let (mut x0, mut x1) = (f32::INFINITY, f32::NEG_INFINITY);
        let (mut y0, mut y1) = (f32::INFINITY, f32::NEG_INFINITY);
        for v in &self.buf.vertices {
            if v.feather > 0.5 || v.opacity <= 0.0 {
                continue;
            }
            x0 = x0.min(v.world[0]);
            x1 = x1.max(v.world[0]);
            y0 = y0.min(v.world[1]);
            y1 = y1.max(v.world[1]);
        }
        if !x0.is_finite() {
            return [0.0, -20.0];
        }
        [(x0 + x1) * 0.5, (y0 + y1) * 0.5]
    }

    fn rasterize_order(
        &mut self,
        pose: &Pose,
        order: &[usize; BEFORE_HEAD_LAYER_COUNT],
        pt_per_px: f32,
        center_override: Option<[f32; 2]>,
    ) -> [f32; 2] {
        pose.deform_with_order(None, TILES, order, &mut self.buf, &mut self.spans);
        let center = center_override.unwrap_or_else(|| self.mesh_center());
        let side = self.side;
        let half = side as f32 * 0.5;
        let inv_scale = 1.0 / pt_per_px;
        let atlas_w = ATLAS_SIZE[0];
        let atlas_h = ATLAS_SIZE[1];
        let pixels = &*PIXELS;

        self.top_layer.fill(0);
        self.top_depth.fill(f32::NEG_INFINITY);
        self.max_depth.fill(f32::NEG_INFINITY);
        self.occluded_by_head.fill(false);

        let mut seen_head = false;
        for &(name, i0, i1) in &self.spans {
            if name == "head-group" {
                seen_head = true;
            }
            let pre_head_depth = if !seen_head {
                pose.body_layer_depth(name)
            } else {
                None
            };
            let stable_id = name.as_ptr() as usize;
            for tri in self.buf.indices[i0..i1].chunks_exact(3) {
                let v0 = self.buf.vertices[tri[0] as usize];
                let mut v1 = self.buf.vertices[tri[1] as usize];
                let mut v2 = self.buf.vertices[tri[2] as usize];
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
                let ix0 = (((min_x - center[0]) * inv_scale + half).floor() as isize)
                    .clamp(0, side as isize) as usize;
                let ix1 = (((max_x - center[0]) * inv_scale + half).ceil() as isize)
                    .clamp(0, side as isize) as usize;
                let iy0 = (((min_y - center[1]) * inv_scale + half).floor() as isize)
                    .clamp(0, side as isize) as usize;
                let iy1 = (((max_y - center[1]) * inv_scale + half).ceil() as isize)
                    .clamp(0, side as isize) as usize;
                if ix0 >= ix1 || iy0 >= iy1 {
                    continue;
                }

                // Linear edge-function increments per pixel in X and Y:
                // edge_fn(a, b, p) = (p.x - a.x)*(b.y - a.y) - (p.y - a.y)*(b.x - a.x).
                let dw0_dx = (p2[1] - p1[1]) * pt_per_px;
                let dw0_dy = -(p2[0] - p1[0]) * pt_per_px;
                let dw1_dx = (p0[1] - p2[1]) * pt_per_px;
                let dw1_dy = -(p0[0] - p2[0]) * pt_per_px;
                let dw2_dx = (p1[1] - p0[1]) * pt_per_px;
                let dw2_dy = -(p1[0] - p0[0]) * pt_per_px;

                let wx0 = center[0] + (ix0 as f32 + 0.5 - half) * pt_per_px;
                let wy0 = center[1] + (iy0 as f32 + 0.5 - half) * pt_per_px;
                let mut row_w0 = edge_fn(p1, p2, [wx0, wy0]);
                let mut row_w1 = edge_fn(p2, p0, [wx0, wy0]);
                let mut row_w2 = edge_fn(p0, p1, [wx0, wy0]);

                let au0 = v0.atlas[0] * 3.0 * inv_area;
                let au1 = v1.atlas[0] * 3.0 * inv_area;
                let au2 = v2.atlas[0] * 3.0 * inv_area;
                let av0 = v0.atlas[1] * 3.0 * inv_area;
                let av1 = v1.atlas[1] * 3.0 * inv_area;
                let av2 = v2.atlas[1] * 3.0 * inv_area;

                let opacity_full = v0.opacity >= 0.999;
                let alpha_cutoff = if opacity_full {
                    128u8
                } else {
                    (128.0 / v0.opacity).ceil().min(256.0) as u8
                };

                for j in iy0..iy1 {
                    let row = j * side;
                    let mut w0 = row_w0;
                    let mut w1 = row_w1;
                    let mut w2 = row_w2;
                    for i in ix0..ix1 {
                        let inside = (w0 > 0.0 || (w0 == 0.0 && tl0))
                            && (w1 > 0.0 || (w1 == 0.0 && tl1))
                            && (w2 > 0.0 || (w2 == 0.0 && tl2));
                        if inside {
                            let idx = row + i;
                            if pre_head_depth.is_some() || !self.occluded_by_head[idx] {
                                let au = w0 * au0 + w1 * au1 + w2 * au2;
                                let av = w0 * av0 + w1 * av1 + w2 * av2;
                                if au >= 0.0 && av >= 0.0 {
                                    let ux = au as usize;
                                    let vy = av as usize;
                                    if ux < atlas_w && vy < atlas_h {
                                        let a = pixels[4 * (vy * atlas_w + ux) + 3];
                                        if a >= alpha_cutoff {
                                            if let Some(d) = pre_head_depth {
                                                self.top_layer[idx] = stable_id;
                                                self.top_depth[idx] = d;
                                                if d > self.max_depth[idx] {
                                                    self.max_depth[idx] = d;
                                                }
                                            } else {
                                                self.occluded_by_head[idx] = true;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        w0 += dw0_dx;
                        w1 += dw1_dx;
                        w2 += dw2_dx;
                    }
                    row_w0 += dw0_dy;
                    row_w1 += dw1_dy;
                    row_w2 += dw2_dy;
                }
            }
        }
        center
    }

    fn wrong_occlusion_pixels(&self) -> usize {
        let mut bad = 0usize;
        for idx in 0..self.side * self.side {
            if !self.occluded_by_head[idx]
                && self.top_layer[idx] != 0
                && self.top_depth[idx] + 1e-4 < self.max_depth[idx]
            {
                bad += 1;
            }
        }
        bad
    }
}

fn render_order_rgba(
    pose: &Pose,
    order: &[usize; BEFORE_HEAD_LAYER_COUNT],
    side: usize,
    pt_per_px: f32,
) -> Vec<[u8; 4]> {
    let mut buf = MeshBuffer::with_capacity(CAT_MAX_VERTICES, CAT_MAX_INDICES);
    let mut spans = Vec::with_capacity(64);
    pose.deform_with_order(None, TILES, order, &mut buf, &mut spans);

    let half = side as f32 * 0.5;
    let inv_scale = 1.0 / pt_per_px;
    let atlas_w = ATLAS_SIZE[0] as f32;
    let atlas_h = ATLAS_SIZE[1] as f32;
    let pixels = &*PIXELS;
    let mut out = vec![[0.0f32; 4]; side * side];

    for tri in buf.indices.chunks_exact(3) {
        let v0 = buf.vertices[tri[0] as usize];
        let mut v1 = buf.vertices[tri[1] as usize];
        let mut v2 = buf.vertices[tri[2] as usize];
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
        let ix0 = ((p0[0].min(p1[0]).min(p2[0]) * inv_scale + half).floor() as isize)
            .clamp(0, side as isize) as usize;
        let ix1 = ((p0[0].max(p1[0]).max(p2[0]) * inv_scale + half).ceil() as isize)
            .clamp(0, side as isize) as usize;
        let iy0 = ((p0[1].min(p1[1]).min(p2[1]) * inv_scale + half).floor() as isize)
            .clamp(0, side as isize) as usize;
        let iy1 = ((p0[1].max(p1[1]).max(p2[1]) * inv_scale + half).ceil() as isize)
            .clamp(0, side as isize) as usize;
        for j in iy0..iy1 {
            let wy = (j as f32 + 0.5 - half) * pt_per_px;
            let row = j * side;
            for i in ix0..ix1 {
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
                let inv_a = 1.0 - alpha;
                let d = &mut out[row + i];
                for ch in 0..3 {
                    d[ch] = f32::from(pixels[k + ch]) / 255.0 * alpha + d[ch] * inv_a;
                }
                d[3] = alpha + d[3] * inv_a;
            }
        }
    }

    out.iter()
        .map(|p| {
            [
                (p[0].clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
                (p[1].clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
                (p[2].clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
                (p[3].clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
            ]
        })
        .collect()
}

fn clip_stages(t: &CatTiming, state: State, clip: Clip, reduced: bool) -> [(Stage, Ms); 3] {
    let mode = reduced as usize;
    let hold = match state {
        Stand => BREATH_CYCLE[mode].0 as Ms,
        Petted => t.pet_sway,
        SitFront | Loaf | Sleep | Dangle | Crouch => 600,
        _ => 0,
    };
    [
        (Stage::Clip, clip.duration[mode]),
        (Stage::Hold, hold),
        (Stage::Exit, clip.exit[mode]),
    ]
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

fn count_visible_top_diffs(a: &LayerRaster, b: &LayerRaster) -> usize {
    let mut changed = 0usize;
    for idx in 0..a.side * a.side {
        if !b.occluded_by_head[idx] && a.top_layer[idx] != b.top_layer[idx] {
            changed += 1;
        }
    }
    changed
}

/// Every rest pose (`Stand`, `Walk`, `Sit`, `SitFront`, `Loaf`, `Sleep`, `Dangle`, `Carried`,
/// `Hug`) in both facings must render pixel-identically under facing-aware depth sorting
/// compared to the canonical fixed order.
#[test]
fn rest_poses_are_pixel_identical_to_canonical_order() {
    let t = CatTiming::default();
    let canonical: [usize; BEFORE_HEAD_LAYER_COUNT] = std::array::from_fn(|i| i);
    let cases: &[(&str, State, Stage, bool, f64)] = &[
        ("Stand", Stand, Stage::Hold, false, 0.0),
        ("Walk@0", Walk, Stage::Clip, false, 0.0),
        ("Walk@300", Walk, Stage::Clip, false, 300.0),
        ("Sit", Sit, Stage::Hold, true, 0.0),
        ("SitFront", SitFront, Stage::Hold, true, 0.0),
        ("Loaf", Loaf, Stage::Hold, true, 0.0),
        ("Sleep", Sleep, Stage::Hold, false, 0.0),
        ("Dangle", Dangle, Stage::Hold, false, 0.0),
        (
            "Carried@end",
            Carried,
            Stage::Clip,
            true,
            t.clip(Carried).duration[0] as f64,
        ),
        ("Hug@1550", Hug, Stage::Clip, true, 1550.0),
    ];

    for &(label, state, stage, seated, ms) in cases {
        for facing in [Facing::Right, Facing::Left] {
            let clip = t.clip(state).for_posture(seated);
            let f = frame(clip, facing, false, seated, stage, ms);
            let pose = sample(&f, 1.0).unwrap();
            let order = pose.before_head_order().expect("unified puppet body");
            let base = render_order_rgba(&pose, &canonical, 300, 0.25);
            let sorted = render_order_rgba(&pose, &order, 300, 0.25);
            let diff_px = base.iter().zip(&sorted).filter(|(a, b)| a != b).count();
            assert_eq!(
                diff_px, 0,
                "rest pose {label} {facing:?} drifted by {diff_px} pixels from canonical order"
            );
        }
    }
}

/// Guards facing-aware paint depth and bounded order switches at 30 Hz (`0.25 pt/px`)
/// across EVERY clip and EVERY Player-driven join in `GROUNDED` + `Carried`, `Dangle`, `Land`,
/// in both facings and both reduced-motion modes.
#[test]
fn every_clip_and_join_obeys_facing_aware_layer_order() {
    let t = CatTiming::default();
    let canonical: [usize; BEFORE_HEAD_LAYER_COUNT] = std::array::from_fn(|i| i);
    let mut r_cur = LayerRaster::new(300);
    let mut r_alt = LayerRaster::new(300);
    let mut report = Report::default();

    // Self-check: verify the gate fails massively on the old fixed canonical order.
    for (label, state, seated, facing, min_peak) in [
        ("Turn(seated) R->L", Turn, true, Facing::Right, 300usize),
        ("Turn(seated) L->R", Turn, true, Facing::Left, 450),
        ("Turn(stand) R->L", Turn, false, Facing::Right, 1000),
        ("Carried Left", Carried, true, Facing::Left, 400),
    ] {
        let clip = t.clip(state).for_posture(seated);
        let dur = clip.duration[0];
        let steps = (dur * 30).div_ceil(1000);
        let mut peak = 0usize;
        for i in 0..=steps {
            let ms = (i as f64 * STEP).min(dur as f64);
            let f = frame(clip, facing, false, seated, Stage::Clip, ms);
            let pose = sample(&f, 0.0).unwrap();
            r_alt.rasterize_order(&pose, &canonical, 0.25, None);
            peak = peak.max(r_alt.wrong_occlusion_pixels());
        }
        assert!(
            peak >= min_peak,
            "canonical baseline self-check for {label} saw only {peak} wrong-occlusion px (< {min_peak})"
        );
    }

    // 1. Every clip across all stages, both facings, both reduced-motion modes.
    for &state in ALL_STATES {
        for seated in [false, true] {
            if seated && state != Turn {
                continue;
            }
            let suffix = if seated { "-seated" } else { "" };
            for facing in [Facing::Right, Facing::Left] {
                for reduced in [false, true] {
                    let motion = if reduced { "reduced" } else { "normal" };
                    let clip = t.clip(state).for_posture(seated);
                    let mut prev_order: Option<[usize; BEFORE_HEAD_LAYER_COUNT]> = None;

                    for (stage, dur) in clip_stages(&t, state, clip, reduced) {
                        if dur == 0 && stage != Stage::Clip {
                            continue;
                        }
                        report.label = format!("{facing:?} {motion} {state:?}{suffix} {stage:?}");
                        let steps = (dur * 30).div_ceil(1000);
                        for i in 0..=steps {
                            report.frame = i as usize;
                            let ms = (i as f64 * STEP).min(dur as f64);
                            let f = frame(clip, facing, reduced, seated, stage, ms);
                            let pose = sample(&f, 0.0).unwrap();
                            let Some(cur_order) = pose.before_head_order() else {
                                continue;
                            };
                            let center = r_cur.rasterize_order(&pose, &cur_order, 0.25, None);
                            let bad = r_cur.wrong_occlusion_pixels();
                            report.check("wrong-occlusion", "px", bad as f32, 0.0);

                            if let Some(prev) = prev_order
                                && prev != cur_order
                            {
                                r_alt.rasterize_order(&pose, &prev, 0.25, Some(center));
                                let pop = count_visible_top_diffs(&r_alt, &r_cur);
                                report.check(
                                    "order-switch-pop",
                                    "px",
                                    pop as f32,
                                    MAX_CLIP_SWITCH_POP_PX as f32,
                                );
                            }
                            prev_order = Some(cur_order);
                        }
                    }
                }
            }
        }
    }

    // 2. Every allowed Player-driven join into every state in GROUNDED + Carried, Dangle, Land.
    let land_clip = *t.clip(Land);
    let contact = land_clip.markers[0].0[0] as f64;
    for &to_state in ALL_STATES {
        for seated in [false, true] {
            if seated && to_state != Turn {
                continue;
            }
            let after = t.clip(to_state).for_posture(seated);
            let suffix = if seated { "-seated" } else { "" };
            for &from_state in after.from {
                if !join_applies(from_state, to_state, seated) {
                    continue;
                }
                let before = t.clip(from_state).for_posture(seated);
                for facing in [Facing::Right, Facing::Left] {
                    for reduced in [false, true] {
                        let mode = reduced as usize;
                        let motion = if reduced { "reduced" } else { "normal" };
                        report.label = format!(
                            "{facing:?} {motion} {from_state:?}->{to_state:?}{suffix} Join"
                        );
                        let mut player = Player::default();
                        let end_ms = before.duration[mode] as f64;
                        let a = frame(before, facing, reduced, seated, Stage::Clip, end_ms);
                        let _ = player.sample(&a, 0.0).unwrap();

                        let fall_ms = if to_state == Land {
                            if reduced {
                                land_clip.markers[0].0[1]
                            } else if from_state == Dangle {
                                310
                            } else {
                                250
                            }
                        } else {
                            0
                        };
                        let dur = if to_state == Land {
                            fall_ms + 100
                        } else {
                            after.duration[mode].min(360)
                        };
                        let steps = (dur * 30).div_ceil(1000);
                        let mut prev_order: Option<[usize; BEFORE_HEAD_LAYER_COUNT]> = None;

                        for i in 0..=steps {
                            report.frame = i as usize;
                            let elapsed = (i as f64 * STEP).min(dur as f64);
                            let local_ms = if to_state == Land && !reduced {
                                if elapsed < fall_ms as f64 {
                                    elapsed * contact / fall_ms as f64
                                } else {
                                    contact + (elapsed - fall_ms as f64)
                                }
                            } else {
                                elapsed
                            };
                            let b = frame(after, a.facing, reduced, seated, Stage::Clip, local_ms);
                            let pose = if to_state == Land {
                                player.sample_with_fall(&b, 0.0, fall_ms as f32).unwrap()
                            } else {
                                player.sample(&b, 0.0).unwrap()
                            };
                            let Some(cur_order) = pose.before_head_order() else {
                                continue;
                            };
                            let center = r_cur.rasterize_order(&pose, &cur_order, 0.25, None);
                            let bad = r_cur.wrong_occlusion_pixels();
                            report.check("wrong-occlusion", "px", bad as f32, 0.0);

                            if let Some(prev) = prev_order
                                && prev != cur_order
                            {
                                r_alt.rasterize_order(&pose, &prev, 0.25, Some(center));
                                let pop = count_visible_top_diffs(&r_alt, &r_cur);
                                report.check(
                                    "order-switch-pop",
                                    "px",
                                    pop as f32,
                                    MAX_JOIN_SWITCH_POP_PX as f32,
                                );
                            }
                            prev_order = Some(cur_order);
                        }
                    }
                }
            }
        }
    }

    report.finish();
}

/// A lift can begin between two refreshes at the lowest animation rate.
/// The first rendered profile should already have cleared the chest before
/// the hip moves behind it.
#[test]
fn side_on_pickup_keeps_the_layer_change_small_at_15_hz() {
    let t = CatTiming::default();
    let mut shown = LayerRaster::new(300);
    let mut previous = LayerRaster::new(300);
    for facing in [Facing::Left, Facing::Right] {
        for reduced in [false, true] {
            let mut player = Player::default();
            let stand = frame(*t.clip(Stand), facing, reduced, false, Stage::Hold, 0.);
            let start = player.sample(&stand, 0.).unwrap();
            let mut order = start.before_head_order().unwrap();
            for i in 0..=5 {
                let f = frame(
                    *t.clip(Carried),
                    facing,
                    reduced,
                    false,
                    Stage::Clip,
                    f64::from(i) * 1000. / 15.,
                );
                let pose = player.sample(&f, 0.).unwrap();
                let current = pose.before_head_order().unwrap();
                if current != order {
                    let center = shown.rasterize_order(&pose, &current, 0.25, None);
                    previous.rasterize_order(&pose, &order, 0.25, Some(center));
                    let changed = count_visible_top_diffs(&previous, &shown);
                    assert!(
                        changed <= MAX_JOIN_SWITCH_POP_PX,
                        "{facing:?} pickup reduced={reduced} frame {i}: {changed} pixels changed order"
                    );
                }
                order = current;
            }
        }
    }
}

/// Prints the full per-clip and per-join before/after wrong-occlusion and pop table.
#[test]
#[ignore = "prints per-clip and per-join before/after wrong-occlusion report"]
fn layering_before_after_table() {
    let t = CatTiming::default();
    let canonical: [usize; BEFORE_HEAD_LAYER_COUNT] = std::array::from_fn(|i| i);
    let mut r_a = LayerRaster::new(300);
    let mut r_b = LayerRaster::new(300);

    println!(
        "| Clip | Facing | Mode | Frames | Before sum (peak) | After sum | Order switches | Max pop px |"
    );
    println!("| --- | --- | --- | ---: | ---: | ---: | ---: | ---: |");
    for &state in ALL_STATES {
        for seated in [false, true] {
            if seated && state != Turn {
                continue;
            }
            let name = if seated {
                format!("{state:?}(seated)")
            } else {
                format!("{state:?}")
            };
            for facing in [Facing::Right, Facing::Left] {
                for reduced in [false, true] {
                    let clip = t.clip(state).for_posture(seated);
                    let mut frames = 0usize;
                    let mut sum_before = 0usize;
                    let mut peak_before = 0usize;
                    let mut sum_after = 0usize;
                    let mut switches = 0usize;
                    let mut max_pop = 0usize;
                    let mut prev_order: Option<[usize; BEFORE_HEAD_LAYER_COUNT]> = None;

                    for (stage, dur) in clip_stages(&t, state, clip, reduced) {
                        if dur == 0 && stage != Stage::Clip {
                            continue;
                        }
                        let steps = (dur * 30).div_ceil(1000);
                        for i in 0..=steps {
                            let ms = (i as f64 * STEP).min(dur as f64);
                            let f = frame(clip, facing, reduced, seated, stage, ms);
                            let pose = sample(&f, 0.0).unwrap();
                            let Some(cur_order) = pose.before_head_order() else {
                                continue;
                            };
                            frames += 1;
                            let center = r_a.rasterize_order(&pose, &canonical, 0.25, None);
                            let bad_b = r_a.wrong_occlusion_pixels();
                            sum_before += bad_b;
                            peak_before = peak_before.max(bad_b);

                            r_b.rasterize_order(&pose, &cur_order, 0.25, Some(center));
                            sum_after += r_b.wrong_occlusion_pixels();

                            if let Some(prev) = prev_order
                                && prev != cur_order
                            {
                                switches += 1;
                                r_a.rasterize_order(&pose, &prev, 0.25, Some(center));
                                max_pop = max_pop.max(count_visible_top_diffs(&r_a, &r_b));
                            }
                            prev_order = Some(cur_order);
                        }
                    }
                    println!(
                        "| {name} | {facing:?} | {} | {frames} | {sum_before} ({peak_before}) | {sum_after} | {switches} | {max_pop} |",
                        if reduced { "RM" } else { "Normal" }
                    );
                }
            }
        }
    }

    println!();
    println!("=== JOINS SUMMARY ===");
    let land_clip = *t.clip(Land);
    let contact = land_clip.markers[0].0[0] as f64;
    let mut total_joins = 0usize;
    let mut affected_joins = 0usize;
    let mut joins_before_sum = 0usize;
    let mut joins_after_sum = 0usize;
    let mut joins_max_pop = 0usize;

    for &to_state in ALL_STATES {
        for seated in [false, true] {
            if seated && to_state != Turn {
                continue;
            }
            let after = t.clip(to_state).for_posture(seated);
            for &from_state in after.from {
                if !join_applies(from_state, to_state, seated) {
                    continue;
                }
                let before = t.clip(from_state).for_posture(seated);
                for facing in [Facing::Right, Facing::Left] {
                    for reduced in [false, true] {
                        total_joins += 1;
                        let mode = reduced as usize;
                        let mut player = Player::default();
                        let end_ms = before.duration[mode] as f64;
                        let a = frame(before, facing, reduced, seated, Stage::Clip, end_ms);
                        let _ = player.sample(&a, 0.0).unwrap();
                        let fall_ms = if to_state == Land {
                            if reduced {
                                land_clip.markers[0].0[1]
                            } else if from_state == Dangle {
                                310
                            } else {
                                250
                            }
                        } else {
                            0
                        };
                        let dur = if to_state == Land {
                            fall_ms + 100
                        } else {
                            after.duration[mode].min(360)
                        };
                        let steps = (dur * 30).div_ceil(1000);
                        let mut sum_b = 0usize;
                        let mut peak_b = 0usize;
                        let mut sum_a = 0usize;
                        let mut max_p = 0usize;
                        let mut prev_o: Option<[usize; BEFORE_HEAD_LAYER_COUNT]> = None;

                        for i in 0..=steps {
                            let elapsed = (i as f64 * STEP).min(dur as f64);
                            let local_ms = if to_state == Land && !reduced {
                                if elapsed < fall_ms as f64 {
                                    elapsed * contact / fall_ms as f64
                                } else {
                                    contact + (elapsed - fall_ms as f64)
                                }
                            } else {
                                elapsed
                            };
                            let b = frame(after, a.facing, reduced, seated, Stage::Clip, local_ms);
                            let pose = if to_state == Land {
                                player.sample_with_fall(&b, 0.0, fall_ms as f32).unwrap()
                            } else {
                                player.sample(&b, 0.0).unwrap()
                            };
                            let Some(cur_o) = pose.before_head_order() else {
                                continue;
                            };
                            let center = r_a.rasterize_order(&pose, &canonical, 0.25, None);
                            let bb = r_a.wrong_occlusion_pixels();
                            sum_b += bb;
                            peak_b = peak_b.max(bb);
                            r_b.rasterize_order(&pose, &cur_o, 0.25, Some(center));
                            sum_a += r_b.wrong_occlusion_pixels();
                            if let Some(prev) = prev_o
                                && prev != cur_o
                            {
                                r_a.rasterize_order(&pose, &prev, 0.25, Some(center));
                                max_p = max_p.max(count_visible_top_diffs(&r_a, &r_b));
                            }
                            prev_o = Some(cur_o);
                        }
                        joins_before_sum += sum_b;
                        joins_after_sum += sum_a;
                        joins_max_pop = joins_max_pop.max(max_p);
                        if sum_b > 0 {
                            affected_joins += 1;
                            println!(
                                "  {from_state:?}->{to_state:?}{} {facing:?} {} | before={sum_b} (peak={peak_b}) | after={sum_a} | max_pop={max_p}",
                                if seated { "(seated)" } else { "" },
                                if reduced { "RM" } else { "Normal" }
                            );
                        }
                    }
                }
            }
        }
    }
    println!(
        "TOTAL JOINS={total_joins} AFFECTED={affected_joins} BEFORE_SUM={joins_before_sum} AFTER_SUM={joins_after_sum} MAX_POP={joins_max_pop}"
    );
}
