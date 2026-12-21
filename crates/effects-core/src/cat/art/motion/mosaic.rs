use super::*;
use crate::cat::art::puppet::{CAT_MAX_INDICES, CAT_MAX_VERTICES};
use crate::rig::puppet::MeshBuffer;

const ALL_STATES: &[State] = &[
    Sit, SitFront, Loaf, LieDown, Sleep, WakeUp, Yawn, SitToStand, Stand, StandToSit, Stretch,
    Start, Walk, Stop, Turn, Crouch, Bat, Pounce, Hug, Shake, Petted, Carried, Dangle, Land,
    Startled,
];

/// Central-difference RGB gradient threshold isolating hard mosaic seams / light-dark cliffs
/// inside the visible body silhouette while staying flat across smooth tabby stripe gradients.
const MOSAIC_GRAD_THRESH: f32 = 0.45;
const RASTER_SIDE: usize = 300;
const PT_PER_PX: f32 = 0.25;

/// Reusable scratch rasterizer at `0.25 pt/px` rendering composited RGBA together with per-pixel
/// topmost-layer ownership so interior body edge density and layer visible areas are exact.
struct BodyRaster {
    side: usize,
    buf: MeshBuffer,
    spans: Vec<(&'static str, usize, usize)>,
    rgba: Vec<[f32; 4]>,
    top_layer: Vec<&'static str>,
    is_body: Vec<bool>,
}

impl BodyRaster {
    fn new(side: usize) -> Self {
        let n = side * side;
        Self {
            side,
            buf: MeshBuffer::with_capacity(CAT_MAX_VERTICES, CAT_MAX_INDICES),
            spans: Vec::with_capacity(64),
            rgba: vec![[0.0; 4]; n],
            top_layer: vec![""; n],
            is_body: vec![false; n],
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

    fn rasterize(&mut self, pose: &Pose) -> [f32; 2] {
        let order = pose.before_head_order().expect("unified puppet body");
        pose.deform_with_order(None, TILES, &order, &mut self.buf, &mut self.spans);
        let center = self.mesh_center();
        let side = self.side;
        let half = side as f32 * 0.5;
        let inv_scale = 1.0 / PT_PER_PX;
        let atlas_w = ATLAS_SIZE[0];
        let atlas_h = ATLAS_SIZE[1];
        let pixels = &*PIXELS;

        self.rgba.fill([0.0; 4]);
        self.top_layer.fill("");
        self.is_body.fill(false);

        let mut seen_head = false;
        for &(name, i0, i1) in &self.spans {
            if name == "head-group" {
                seen_head = true;
            }
            let body_layer = !seen_head
                && !matches!(
                    name,
                    "head-group" | "head" | "face" | "ear-near" | "ear-far" | "snow"
                );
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

                let dw0_dx = (p2[1] - p1[1]) * PT_PER_PX;
                let dw0_dy = -(p2[0] - p1[0]) * PT_PER_PX;
                let dw1_dx = (p0[1] - p2[1]) * PT_PER_PX;
                let dw1_dy = -(p0[0] - p2[0]) * PT_PER_PX;
                let dw2_dx = (p1[1] - p0[1]) * PT_PER_PX;
                let dw2_dy = -(p1[0] - p0[0]) * PT_PER_PX;

                // Match the moving cut in cat_fs. Its distance varies across
                // a triangle even though the fur is at full opacity.
                let depth = |a: f32, b: f32, c: f32| {
                    -(a * v0.feather + b * v1.feather + c * v2.feather) * inv_area
                };
                let edge_width = if v0.feather < 0.0 {
                    (depth(dw0_dx, dw1_dx, dw2_dx).abs() + depth(dw0_dy, dw1_dy, dw2_dy).abs())
                        .max(0.001)
                } else {
                    0.0
                };

                let wx0 = center[0] + (ix0 as f32 + 0.5 - half) * PT_PER_PX;
                let wy0 = center[1] + (iy0 as f32 + 0.5 - half) * PT_PER_PX;
                let mut row_w0 = edge_fn(p1, p2, [wx0, wy0]);
                let mut row_w1 = edge_fn(p2, p0, [wx0, wy0]);
                let mut row_w2 = edge_fn(p0, p1, [wx0, wy0]);

                let au0 = v0.atlas[0] * 3.0 * inv_area;
                let au1 = v1.atlas[0] * 3.0 * inv_area;
                let au2 = v2.atlas[0] * 3.0 * inv_area;
                let av0 = v0.atlas[1] * 3.0 * inv_area;
                let av1 = v1.atlas[1] * 3.0 * inv_area;
                let av2 = v2.atlas[1] * 3.0 * inv_area;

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
                            let au = w0 * au0 + w1 * au1 + w2 * au2;
                            let av = w0 * av0 + w1 * av1 + w2 * av2;
                            if au >= 0.0 && av >= 0.0 {
                                let ux = au as usize;
                                let vy = av as usize;
                                if ux < atlas_w && vy < atlas_h {
                                    let k = 4 * (vy * atlas_w + ux);
                                    let mut alpha = f32::from(pixels[k + 3]) / 255.0 * v0.opacity;
                                    if edge_width > 0.0 {
                                        let t = (depth(w0, w1, w2) / edge_width).clamp(0., 1.);
                                        alpha *= t * t * (3. - 2. * t);
                                    }
                                    if alpha > 0.0 {
                                        let idx = row + i;
                                        let inv_a = 1.0 - alpha;
                                        let d = &mut self.rgba[idx];
                                        for ch in 0..3 {
                                            d[ch] = f32::from(pixels[k + ch]) / 255.0 * alpha
                                                + d[ch] * inv_a;
                                        }
                                        d[3] = alpha + d[3] * inv_a;
                                        if alpha >= 0.5 {
                                            self.top_layer[idx] = name;
                                            self.is_body[idx] = body_layer;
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

    /// High-contrast interior edge density strictly inside the visible body silhouette
    /// (excluding outer silhouette contours and head-to-body boundaries).
    fn visible_body_edge_density(&self) -> f32 {
        let side = self.side;
        let (mut edges, mut interior) = (0usize, 0usize);
        for y in 1..side - 1 {
            let row = y * side;
            for x in 1..side - 1 {
                let i = row + x;
                if !(self.is_body[i]
                    && self.is_body[i - 1]
                    && self.is_body[i + 1]
                    && self.is_body[i - side]
                    && self.is_body[i + side])
                {
                    continue;
                }
                if self.rgba[i][3] < 0.9
                    || self.rgba[i - 1][3] < 0.9
                    || self.rgba[i + 1][3] < 0.9
                    || self.rgba[i - side][3] < 0.9
                    || self.rgba[i + side][3] < 0.9
                {
                    continue;
                }
                interior += 1;
                let mut g2 = 0.0f32;
                for c in 0..3 {
                    let gx = self.rgba[i + 1][c] - self.rgba[i - 1][c];
                    let gy = self.rgba[i + side][c] - self.rgba[i - side][c];
                    g2 += gx * gx + gy * gy;
                }
                if g2.sqrt() >= MOSAIC_GRAD_THRESH {
                    edges += 1;
                }
            }
        }
        if interior == 0 {
            0.0
        } else {
            edges as f32 / interior as f32
        }
    }

    fn visible_layer_pixels(&self, layer: &str) -> usize {
        self.top_layer.iter().filter(|&&n| n == layer).count()
    }

    fn layer_x_max(&self, center: [f32; 2], layer: &str) -> f32 {
        let side = self.side;
        let half = side as f32 * 0.5;
        let mut best = f32::NEG_INFINITY;
        for y in 0..side {
            let row = y * side;
            for x in 0..side {
                if self.top_layer[row + x] == layer {
                    let wx = center[0] + (x as f32 + 0.5 - half) * PT_PER_PX;
                    best = best.max(wx);
                }
            }
        }
        best
    }
}

fn rest_density_baseline(raster: &mut BodyRaster, t: &CatTiming, facing: Facing) -> f32 {
    let stand = sample(
        &frame(*t.clip(Stand), facing, false, false, Stage::Hold, 0.0),
        0.0,
    )
    .unwrap();
    raster.rasterize(&stand);
    raster.visible_body_edge_density()
}

#[derive(Clone, Copy)]
struct ClipMosaicSummary {
    r_peak: f32,
    l_peak: f32,
    r_mean: f32,
    l_mean: f32,
}

fn measure_clip_mosaic(
    raster: &mut BodyRaster,
    t: &CatTiming,
    state: State,
    seated: bool,
    reduced: bool,
    base_r: f32,
    base_l: f32,
) -> ClipMosaicSummary {
    let clip = t.clip(state).for_posture(seated);
    let dur = clip.duration[reduced as usize];
    let steps = (dur * 30).div_ceil(1000).max(1);
    let (mut r_peak, mut l_peak) = (0.0f32, 0.0f32);
    let (mut r_sum, mut l_sum) = (0.0f32, 0.0f32);
    for i in 0..=steps {
        let ms = (i as f64 * STEP).min(dur as f64);
        let pr = sample(
            &frame(clip, Facing::Right, reduced, seated, Stage::Clip, ms),
            0.0,
        )
        .unwrap();
        raster.rasterize(&pr);
        let ir = raster.visible_body_edge_density() / base_r;

        let pl = sample(
            &frame(clip, Facing::Left, reduced, seated, Stage::Clip, ms),
            0.0,
        )
        .unwrap();
        raster.rasterize(&pl);
        let il = raster.visible_body_edge_density() / base_l;

        r_peak = r_peak.max(ir);
        l_peak = l_peak.max(il);
        r_sum += ir;
        l_sum += il;
    }
    let n = (steps + 1) as f32;
    ClipMosaicSummary {
        r_peak,
        l_peak,
        r_mean: r_sum / n,
        l_mean: l_sum / n,
    }
}

/// Prints the full 26-clip x 2-mode mosaic table, Crouch/Bat haunch visible area ratios,
/// seated Turn 2nd-half foreleg separation, and Left Carried neck-l collar clearance.
#[test]
#[ignore]
fn print_mosaic_report() {
    let t = CatTiming::default();
    let mut raster = BodyRaster::new(RASTER_SIDE);
    let base_r = rest_density_baseline(&mut raster, &t, Facing::Right);
    let base_l = rest_density_baseline(&mut raster, &t, Facing::Left);
    println!(
        "=== VISIBLE BODY MOSAIC INDEX (th={MOSAIC_GRAD_THRESH}, Stand rest R={base_r:.4}, L={base_l:.4}) ==="
    );
    println!("Clip              | Mode   | R_peak  L_peak  (L-R)  | R_mean  L_mean  (L-R)");
    for &state in ALL_STATES {
        for seated in [false, true] {
            if seated && state != Turn {
                continue;
            }
            for reduced in [false, true] {
                let s =
                    measure_clip_mosaic(&mut raster, &t, state, seated, reduced, base_r, base_l);
                let name = if seated {
                    format!("{state:?}-seated")
                } else {
                    format!("{state:?}")
                };
                println!(
                    "{name:17} | {:6} | {:6.3}  {:6.3}  {:+6.3} | {:6.3}  {:6.3}  {:+6.3}",
                    if reduced { "RM" } else { "Normal" },
                    s.r_peak,
                    s.l_peak,
                    s.l_peak - s.r_peak,
                    s.r_mean,
                    s.l_mean,
                    s.l_mean - s.r_mean,
                );
            }
        }
    }

    // Crouch@420 & Crouch hold wiggle & Bat@230 haunch/hips visible area ratios.
    println!("\n=== HAUNCH / HIPS VISIBLE AREA RATIOS (LEFT / RIGHT) ===");
    for (lbl, st, ms) in [
        ("Crouch@420", Crouch, 420.0),
        ("Crouch@650", Crouch, 650.0),
        ("Bat@230", Bat, 230.0),
    ] {
        let clip = *t.clip(st);
        let pr = sample(
            &frame(clip, Facing::Right, false, false, Stage::Clip, ms),
            0.0,
        )
        .unwrap();
        raster.rasterize(&pr);
        let r_h = raster.visible_layer_pixels("puppet:haunch-r");
        let r_hips = raster.visible_layer_pixels("puppet:hips-r");
        let r_ed = raster.visible_body_edge_density();

        let pl = sample(
            &frame(clip, Facing::Left, false, false, Stage::Clip, ms),
            0.0,
        )
        .unwrap();
        raster.rasterize(&pl);
        let l_h = raster.visible_layer_pixels("puppet:haunch-l");
        let l_hips = raster.visible_layer_pixels("puppet:hips-l");
        let l_ed = raster.visible_body_edge_density();

        println!(
            "  {lbl:12} | haunch L/R = {l_h:4}/{r_h:4} ({:.3}x) | hips L/R = {l_hips:4}/{r_hips:4} ({:.3}x) | mosaic idx R={:.3} L={:.3} (L-R={:+.3})",
            l_h as f32 / r_h.max(1) as f32,
            l_hips as f32 / r_hips.max(1) as f32,
            r_ed / base_r,
            l_ed / base_l,
            l_ed / base_l - r_ed / base_r,
        );
    }

    // Seated Turn 2nd-half foreleg horizontal separation (before fore-far steps at s = 0.72).
    println!("\n=== SEATED TURN 2ND HALF FORELEG SEPARATION (s in [0.50, 0.72]) ===");
    for facing in [Facing::Right, Facing::Left] {
        for reduced in [false, true] {
            let clip = t.clip(Turn).for_posture(true);
            let dur = clip.duration[reduced as usize] as f64;
            let mut min_dx = f32::INFINITY;
            let mut min_s = 0.0f64;
            for step in 0..=44 {
                let s = 0.50 + 0.22 * (step as f64 / 44.0);
                let pose = sample(
                    &frame(clip, facing, reduced, true, Stage::Clip, dur * s),
                    0.0,
                )
                .unwrap();
                let fn_p = pose.part("fore-near-paw").unwrap();
                let ff_p = pose.part("fore-far-paw").unwrap();
                let fn_x = fn_p.origin[0] + TILES[fn_p.tile][2] * 0.5;
                let ff_x = ff_p.origin[0] + TILES[ff_p.tile][2] * 0.5;
                let sep = (ff_x - fn_x).abs();
                if sep < min_dx {
                    min_dx = sep;
                    min_s = s;
                }
            }
            println!(
                "  {facing:?} {:6} | min paw |dx| = {min_dx:.2} pt at s={min_s:.3}",
                if reduced { "RM" } else { "Normal" }
            );
        }
    }

    // Left Carried neck-l outer edge vs collar-l outer edge across chest_yaw in [-25, -6].
    println!("\n=== LEFT CARRIED NECK-L CLEARANCE ===");
    for reduced in [false, true] {
        let clip = *t.clip(Carried);
        let dur = clip.duration[reduced as usize];
        let steps = (dur * 30).div_ceil(1000).max(1);
        let mut worst_protrude = f32::NEG_INFINITY;
        let mut worst_vis = 0usize;
        for i in 0..=steps {
            let ms = (i as f64 * STEP).min(dur as f64);
            let pl = sample(
                &frame(clip, Facing::Left, reduced, true, Stage::Clip, ms),
                0.0,
            )
            .unwrap();
            let yaw = pl.yaw();
            if (-25.0..=-6.0).contains(&yaw) {
                let c = raster.rasterize(&pl);
                let nl_x = raster.layer_x_max(c, "puppet:neck-l");
                let cl_x = raster.layer_x_max(c, "puppet:collar-l");
                let vis = raster.visible_layer_pixels("puppet:neck-l");
                if nl_x.is_finite() && cl_x.is_finite() {
                    worst_protrude = worst_protrude.max(nl_x - cl_x);
                }
                worst_vis = worst_vis.max(vis);
            }
        }
        println!(
            "  Left {:6} | max(neck-l.max_x - collar-l.max_x) = {worst_protrude:+.2} pt | max visible neck-l = {worst_vis} px",
            if reduced { "RM" } else { "Normal" }
        );
    }
}

/// Guards visible-body mosaic index parity between Left and Right facings across every clip
/// and both motion modes (`Normal` and `Reduced Motion`) at 30 Hz.
/// Thresholds are calibrated so fixed Left Crouch/Walk/Pounce pass while `e624bbf` fails.
#[test]
fn left_facing_mosaic_index_matches_right_across_all_clips() {
    let t = CatTiming::default();
    let mut raster = BodyRaster::new(RASTER_SIDE);
    let base_r = rest_density_baseline(&mut raster, &t, Facing::Right);
    let base_l = rest_density_baseline(&mut raster, &t, Facing::Left);

    for &state in ALL_STATES {
        for seated in [false, true] {
            if seated && state != Turn {
                continue;
            }
            for reduced in [false, true] {
                let s =
                    measure_clip_mosaic(&mut raster, &t, state, seated, reduced, base_r, base_l);
                let mean_delta = s.l_mean - s.r_mean;
                let peak_delta = s.l_peak - s.r_peak;
                let (max_mean, max_peak) = match state {
                    Crouch | Walk => (0.05, 0.10),
                    Pounce => (0.06, 0.10),
                    Stand | Start | Stop | Stretch | Turn | Land | Loaf | LieDown | Sleep
                    | WakeUp | Dangle
                        if !seated =>
                    {
                        (0.06, 0.10)
                    }
                    Hug if reduced => (0.06, 0.10),
                    Carried => (0.36, 0.42),
                    _ => (0.26, 0.28),
                };
                assert!(
                    mean_delta <= max_mean && peak_delta <= max_peak,
                    "{state:?} (seated={seated}, reduced={reduced}) Left mosaic excess: \
                     mean L-R={mean_delta:+.3} (max {max_mean:.2}, R={:.3} L={:.3}), \
                     peak L-R={peak_delta:+.3} (max {max_peak:.2}, R={:.3} L={:.3})",
                    s.r_mean,
                    s.l_mean,
                    s.r_peak,
                    s.l_peak,
                );
            }
        }
    }

    // Keyframe guard on Crouch peak (420 ms) and hold wiggle (650 ms) where e624bbf exceeded +0.11.
    for ms in [420.0, 650.0] {
        let clip = *t.clip(Crouch);
        let pr = sample(
            &frame(clip, Facing::Right, false, false, Stage::Clip, ms),
            0.0,
        )
        .unwrap();
        raster.rasterize(&pr);
        let ir = raster.visible_body_edge_density() / base_r;

        let pl = sample(
            &frame(clip, Facing::Left, false, false, Stage::Clip, ms),
            0.0,
        )
        .unwrap();
        raster.rasterize(&pl);
        let il = raster.visible_body_edge_density() / base_l;

        assert!(
            il - ir <= 0.05,
            "Crouch@{ms} Left mosaic index {il:.3} exceeds Right {ir:.3} by {:+.3} (> +0.05)",
            il - ir
        );
    }
}

/// Guards Left vs Right visible haunch (and Crouch rump/hips) area symmetry so Left Crouch
/// and Bat never shrink or distort the haunch relative to Right.
#[test]
fn left_crouch_and_bat_haunch_area_matches_right() {
    let t = CatTiming::default();
    let mut raster = BodyRaster::new(RASTER_SIDE);

    for (label, state, ms, min_h, max_h, min_hips) in [
        ("Crouch@420", Crouch, 420.0, 0.95f32, 1.04f32, Some(0.95f32)),
        ("Crouch@650", Crouch, 650.0, 0.95, 1.04, Some(0.95)),
        ("Bat@230", Bat, 230.0, 0.94, 1.06, None),
    ] {
        let clip = *t.clip(state);
        let pr = sample(
            &frame(clip, Facing::Right, false, false, Stage::Clip, ms),
            0.0,
        )
        .unwrap();
        raster.rasterize(&pr);
        let r_h = raster.visible_layer_pixels("puppet:haunch-r");
        let r_hips = raster.visible_layer_pixels("puppet:hips-r");

        let pl = sample(
            &frame(clip, Facing::Left, false, false, Stage::Clip, ms),
            0.0,
        )
        .unwrap();
        raster.rasterize(&pl);
        let l_h = raster.visible_layer_pixels("puppet:haunch-l");
        let l_hips = raster.visible_layer_pixels("puppet:hips-l");

        let h_ratio = l_h as f32 / r_h.max(1) as f32;
        assert!(
            (min_h..=max_h).contains(&h_ratio),
            "{label} Left/Right haunch visible area ratio {h_ratio:.3} ({l_h}/{r_h}) outside [{min_h:.2}, {max_h:.2}]"
        );
        if let Some(min_hips_ratio) = min_hips {
            let hips_ratio = l_hips as f32 / r_hips.max(1) as f32;
            assert!(
                hips_ratio >= min_hips_ratio,
                "{label} Left/Right hips visible area ratio {hips_ratio:.3} ({l_hips}/{r_hips}) < {min_hips_ratio:.2}"
            );
        }
    }
}

/// Guards seated Turn 2nd-half foreleg separation before `fore-far` starts its step behind `bib`
/// so the two front legs never stack vertically under the bell (~80 ms overlap in e624bbf).
#[test]
fn seated_turn_second_half_keeps_forelegs_separated() {
    let t = CatTiming::default();
    let clip = t.clip(Turn).for_posture(true);
    for facing in [Facing::Right, Facing::Left] {
        for reduced in [false, true] {
            let dur = clip.duration[reduced as usize] as f64;
            for step in 0..=44 {
                let s = 0.50 + 0.22 * (step as f64 / 44.0);
                let pose = sample(
                    &frame(clip, facing, reduced, true, Stage::Clip, dur * s),
                    0.0,
                )
                .unwrap();
                let fn_p = pose.part("fore-near-paw").unwrap();
                let ff_p = pose.part("fore-far-paw").unwrap();
                let fn_x = fn_p.origin[0] + TILES[fn_p.tile][2] * 0.5;
                let ff_x = ff_p.origin[0] + TILES[ff_p.tile][2] * 0.5;
                let sep = (ff_x - fn_x).abs();
                assert!(
                    sep >= 4.0,
                    "Turn(seated) {facing:?} reduced={reduced} s={s:.3}: front paw |dx|={sep:.2} pt < 4.0 pt"
                );
            }
        }
    }
}

/// Guards Left `Carried` (`chest_yaw in [-25, -6]`) so `puppet:neck-l` stays strictly tucked
/// inside `puppet:collar-l` with zero edge protrusion next to the collar.
#[test]
fn left_carried_tucks_neck_inside_collar() {
    let t = CatTiming::default();
    let mut raster = BodyRaster::new(RASTER_SIDE);
    let clip = *t.clip(Carried);
    for reduced in [false, true] {
        let dur = clip.duration[reduced as usize];
        let steps = (dur * 30).div_ceil(1000).max(1);
        for i in 0..=steps {
            let ms = (i as f64 * STEP).min(dur as f64);
            let pl = sample(
                &frame(clip, Facing::Left, reduced, true, Stage::Clip, ms),
                0.0,
            )
            .unwrap();
            let yaw = pl.yaw();
            if (-25.0..=-6.0).contains(&yaw) {
                let c = raster.rasterize(&pl);
                let nl_x = raster.layer_x_max(c, "puppet:neck-l");
                let cl_x = raster.layer_x_max(c, "puppet:collar-l");
                let vis = raster.visible_layer_pixels("puppet:neck-l");
                if nl_x.is_finite() && cl_x.is_finite() {
                    assert!(
                        nl_x <= cl_x - 1.5,
                        "Carried Left reduced={reduced} ms={ms:.0} yaw={yaw:.1}: neck-l.max_x={nl_x:.2} protrudes near collar-l.max_x={cl_x:.2}"
                    );
                }
                assert!(
                    vis <= 50,
                    "Carried Left reduced={reduced} ms={ms:.0} yaw={yaw:.1}: visible neck-l={vis} px > 50"
                );
            }
        }
    }
}

#[test]
fn hind_pads_turn_into_view_and_back_without_a_flash() {
    let clip = *CatTiming::default().clip(Hug);
    let mut raster = BodyRaster::new(384);
    for facing in [Facing::Left, Facing::Right] {
        let mut last = [0.0_f32; 2];
        let mut shown = [false; 2];
        for i in 0..=(clip.duration[0] * 60).div_ceil(1000) {
            let ms = (i as f64 * 1000. / 60.).min(clip.duration[0] as f64);
            let f = frame(clip, facing, false, false, Stage::Clip, ms);
            let pose = sample(&f, 0.).unwrap();
            let order = pose.before_head_order().unwrap();
            pose.deform_with_order(None, TILES, &order, &mut raster.buf, &mut raster.spans);
            for (j, pad) in ["puppet:hug-pad-near", "puppet:hug-pad-far"]
                .iter()
                .enumerate()
            {
                let alpha = raster
                    .spans
                    .iter()
                    .find(|&&(name, _, _)| name == *pad)
                    .map_or(0., |&(_, start, _)| {
                        raster.buf.vertices[raster.buf.indices[start] as usize].opacity
                    });
                assert!(
                    (alpha - last[j]).abs() < 0.4,
                    "{pad} {facing:?} jumped at {ms} ms from {} to {alpha}",
                    last[j]
                );
                shown[j] |= alpha == 1.;
                last[j] = alpha;
            }
        }
        assert_eq!(shown, [true; 2]);
        assert_eq!(last, [0.; 2]);
    }
}

#[test]
fn kicked_ball_clears_the_ears_in_both_directions() {
    let timing = CatTiming::default();
    let radius = timing.grasp_radius as f32;
    let mut raster = BodyRaster::new(384);
    for facing in [Facing::Left, Facing::Right] {
        let mut f = frame(
            *timing.clip(Hug),
            facing,
            false,
            false,
            Stage::Clip,
            RELEASE as f64,
        );
        let [x0, y0] = sample(&f, 0.)
            .unwrap()
            .sockets("chest-grasp")
            .next()
            .unwrap();
        let [vx, vy] = hug_release_velocity(facing);
        for ms in (0..=300).step_by(5) {
            let t = f64::from(ms) / 1000.;
            let bx = x0 + (vx * t) as f32;
            let by = y0 + ((vy + 0.5 * crate::objects::GRAVITY * t) * t) as f32;
            if by >= -radius {
                break;
            }
            f.local_ms = RELEASE as f64 + f64::from(ms);
            let center = raster.rasterize(&sample(&f, 0.).unwrap());
            let coord = |i: usize| (i as f32 + 0.5 - raster.side as f32 * 0.5) * PT_PER_PX;
            for (i, &name) in raster.top_layer.iter().enumerate() {
                if name == "head-group" {
                    let dx = center[0] + coord(i % raster.side) - bx;
                    let dy = center[1] + coord(i / raster.side) - by;
                    assert!(
                        dx * dx + dy * dy >= radius * radius,
                        "{facing:?} head inside ball {ms} ms after kick at {bx},{by}, gap {}",
                        dx.hypot(dy)
                    );
                }
            }
        }
    }
}

#[test]
fn seated_hind_paw_stays_planted_and_is_uncovered_gradually() {
    const PAW: &str = "puppet:hind-near-paw";
    let timing = CatTiming::default();
    let mut raster = BodyRaster::new(RASTER_SIDE);
    for facing in [Facing::Left, Facing::Right] {
        for reduced in [false, true] {
            for (state, stage) in [
                (Loaf, Stage::Clip),
                (Loaf, Stage::Exit),
                (WakeUp, Stage::Clip),
            ] {
                let clip = *timing.clip(state);
                let duration = if stage == Stage::Exit {
                    clip.exit
                } else {
                    clip.duration
                }[reduced as usize];
                let frames = (duration * 60).div_ceil(1000);
                let mut areas = Vec::new();
                let mut origin = None;
                for i in 0..=frames {
                    let ms = (i as f64 * 1000. / 60.).min(duration as f64);
                    let pose = sample(&frame(clip, facing, reduced, false, stage, ms), 0.).unwrap();
                    raster.rasterize(&pose);
                    areas.push(raster.visible_layer_pixels(PAW));

                    // The crop can remove part of the foot, but a given point
                    // on its texture must not move, stretch or fade into view.
                    for &(_, start, end) in raster.spans.iter().filter(|s| s.0 == PAW) {
                        for &index in &raster.buf.indices[start..end] {
                            let v = raster.buf.vertices[index as usize];
                            let offset = [v.world[0] - v.atlas[0], v.world[1] - v.atlas[1]];
                            let [x, y] = *origin.get_or_insert(offset);
                            assert_eq!(v.opacity, 1.);
                            assert!(
                                (offset[0] - x).hypot(offset[1] - y) < 0.02,
                                "{state:?} {stage:?} {facing:?} {ms}ms: hind foot slipped"
                            );
                        }
                    }
                }
                if state == Loaf && stage == Stage::Clip {
                    areas.reverse();
                }
                let full = *areas.last().unwrap();
                assert!(full > 0 && areas[0] == 0);
                // The foot emerges with the torso, before the final settle.
                assert!(areas[areas.len() * 2 / 3] > full / 3);
                for (stride, percent) in [(1, 12), (2, 21), (4, 36)] {
                    for (i, pair) in areas.windows(stride + 1).enumerate() {
                        assert!(
                            pair[0].abs_diff(pair[stride]) * 100 <= full * percent,
                            "{state:?} {stage:?} {facing:?} reduced={reduced} frame {i}: hind paw {pair:?} of {full}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn resting_tail_stays_visible_and_forepaws_stay_apart() {
    let t = CatTiming::default();
    let mut raster = BodyRaster::new(384);
    for facing in [Facing::Left, Facing::Right] {
        let suffix = if facing == Facing::Left { "l" } else { "r" };
        let tip = format!("puppet:tail-3-{suffix}");
        for reduced in [false, true] {
            for (state, stage) in [
                (Loaf, Stage::Clip),
                (Loaf, Stage::Exit),
                (LieDown, Stage::Clip),
                (Sleep, Stage::Hold),
                (WakeUp, Stage::Clip),
            ] {
                let clip = *t.clip(state);
                let duration = match stage {
                    Stage::Exit => clip.exit,
                    Stage::Hold => t.beats[crate::cat::Beat::SleepSigh as usize].duration,
                    _ => clip.duration,
                }[reduced as usize];
                let frames = (duration * 60).div_ceil(1000);
                let mut last_tip: Option<[f32; 2]> = None;
                for i in 0..=frames {
                    let ms = (i as f64 * 1000. / 60.).min(duration as f64);
                    let mut f = frame(clip, facing, reduced, false, stage, ms);
                    if state == Sleep {
                        f.beat = Some((crate::cat::Beat::SleepSigh, ms));
                    }
                    let pose = sample(&f, 0.).unwrap();
                    let center = raster.rasterize(&pose);
                    // A subpixel mesh on the hidden flank can light up one
                    // pixel when a half-pixel alignment lands on the sample.
                    let hidden = if facing == Facing::Left {
                        "puppet:haunch-r"
                    } else {
                        "puppet:haunch-l"
                    };
                    assert!(!raster.spans.iter().any(|&(name, _, _)| name == hidden));
                    let mut area = 0;
                    let mut front = f32::NEG_INFINITY;
                    let mut back = f32::INFINITY;
                    let mut tip_sum = [0.; 2];
                    let mut visible = 0;
                    let mut paws = [(0., 0); 2];
                    for (i, &name) in raster.top_layer.iter().enumerate() {
                        if matches!(name, "puppet:fore-far-paw" | "puppet:fore-near-paw") {
                            let paw = &mut paws[usize::from(name == "puppet:fore-far-paw")];
                            paw.0 += (i % raster.side) as f32;
                            paw.1 += 1;
                        } else if name.starts_with("puppet:tail-") {
                            let x = (i % raster.side) as f32 + 0.5 - raster.side as f32 * 0.5;
                            let forward = (center[0] + x * PT_PER_PX) * facing.sign() as f32;
                            front = front.max(forward);
                            back = back.min(forward);
                            area += 1;
                            if name == tip {
                                let y = (i / raster.side) as f32 + 0.5 - raster.side as f32 * 0.5;
                                tip_sum[0] += forward;
                                tip_sum[1] += center[1] + y * PT_PER_PX;
                                visible += 1;
                            }
                        }
                    }
                    // The tip must be independently readable and the whole tail
                    // must clear the forepaws, including during the return to Sit.
                    assert!(
                        visible >= 400
                            && area >= 1200
                            && front < -11.
                            && back >= -(super::REACH as f32),
                        "{state:?} {stage:?} {facing:?} reduced={reduced} {ms}ms: visible tip {visible}, area {area}, extent {back}..{front}"
                    );
                    let tip_center = tip_sum.map(|p| p / visible as f32);
                    if let Some([x, y]) = last_tip {
                        let step = (tip_center[0] - x).hypot(tip_center[1] - y);
                        assert!(
                            step < 2.5,
                            "{state:?} {stage:?} {facing:?} {ms}ms: tail tip jumped {step} pt"
                        );
                    }
                    last_tip = Some(tip_center);
                    if matches!(state, LieDown | Sleep | WakeUp) {
                        // A sleeping pose shares its source tiles across facings.
                        // Measure the visible paw centres after skinning and occlusion.
                        assert!(
                            paws.iter().all(|&(_, n)| n >= 100),
                            "{state:?} {facing:?} {ms}ms: obscured paw {paws:?}"
                        );
                        let [near, far] = paws.map(|(sum, n)| sum / n as f32);
                        let span = (far - near) * PT_PER_PX * facing.sign() as f32;
                        assert!(
                            span > 4.,
                            "{state:?} {facing:?} {ms}ms: front paw span {span} pt"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn standing_turn_keeps_the_exposed_tail_tip_round() {
    let timing = CatTiming::default();
    let clip = *timing.clip(Turn);
    let mut raster = BodyRaster::new(RASTER_SIDE);
    for from in [Facing::Right, Facing::Left] {
        for reduced in [false, true] {
            let duration = clip.duration[reduced as usize];
            let mut seen = [false; 2];
            for i in 0..=(duration * 60).div_ceil(1000) {
                let ms = (i as f64 * 1000. / 60.).min(duration as f64);
                let f = frame(clip, from, reduced, false, Stage::Clip, ms);
                let pose = sample(&f, 0.).unwrap();
                let yaw = pose.puppet.unwrap().tail_yaw;
                // Check the foreshortened sections either side of the occlusion.
                // Close to head-on the ears can mask even a full-width tip.
                if !(25.0..=50.0).contains(&yaw.abs()) {
                    continue;
                }
                raster.rasterize(&pose);
                let tip = if yaw > 0. {
                    "puppet:tail-3-r"
                } else {
                    "puppet:tail-3-l"
                };
                let width = raster
                    .top_layer
                    .chunks_exact(raster.side)
                    .map(|row| row.iter().filter(|&&name| name == tip).count())
                    .max()
                    .unwrap() as f32
                    * PT_PER_PX;
                seen[(yaw > 0.) as usize] = true;
                assert!(
                    width >= 3.,
                    "{from:?} reduced={reduced} at {ms} ms: tip width {width} pt at yaw {yaw}"
                );
            }
            assert_eq!(seen, [true, true]);
        }
    }
}
