//! Deterministic alpha-contour mesh generator for cat atlas tiles.
//!
//! Generates tile-local triangle meshes (1 unit = 1 pt, matching `cat.svg`)
//! whose boundaries stay at least 1 atlas pixel outside every coat's painted
//! alpha, with interior Steiner points at ~2-3 pt spacing and automatic
//! joint-blending skin weights.
//!
//! Usage:
//!   cargo run -p effects-core --example cat_mesh -- [--out PATH] [--tiles a,b,...] [--spacing 2.5] [--blend 3.0] [--check]

use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::io::Cursor;
use std::path::PathBuf;

const SCALE: usize = 3;
const MAX_GUTTER_PT: f32 = 0.5;
const MIN_ALPHA_MARGIN_PX: f32 = 1.0;

struct CoatSheets {
    width: usize,
    alpha: Vec<u8>,
}

impl CoatSheets {
    fn load(art_dir: &str) -> Self {
        let coats = ["ginger", "grey", "black", "white"];
        let mut width = 0;
        let mut height = 0;
        let mut alpha = Vec::new();
        for coat in coats {
            let path = format!("{art_dir}/Cat-{coat}.png");
            let bytes = fs::read(&path).unwrap_or_else(|e| panic!("read {path}: {e}"));
            let mut reader = png::Decoder::new(Cursor::new(bytes))
                .read_info()
                .expect("decode png header");
            let mut buf = vec![0u8; reader.output_buffer_size().unwrap()];
            let info = reader.next_frame(&mut buf).expect("decode png frame");
            assert_eq!(info.color_type, png::ColorType::Rgba);
            let (w, h) = (info.width as usize, info.height as usize);
            if alpha.is_empty() {
                width = w;
                height = h;
                alpha = vec![0u8; w * h];
            } else {
                assert_eq!((width, height), (w, h));
            }
            for i in 0..w * h {
                alpha[i] = alpha[i].max(buf[4 * i + 3]);
            }
        }
        Self { width, alpha }
    }

    fn tile_alpha(&self, bx: usize, by: usize, bw: usize, bh: usize) -> Vec<u8> {
        let (tw, th) = (bw * SCALE, bh * SCALE);
        let (sx, sy) = (bx * SCALE, by * SCALE);
        let mut out = vec![0u8; tw * th];
        for y in 0..th {
            for x in 0..tw {
                out[y * tw + x] = self.alpha[(sy + y) * self.width + (sx + x)];
            }
        }
        out
    }
}

fn round2(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

fn cross(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f32 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn dist_sq_point_segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let ap = [p[0] - a[0], p[1] - a[1]];
    let len2 = ab[0] * ab[0] + ab[1] * ab[1];
    if len2 <= 1e-12 {
        return ap[0] * ap[0] + ap[1] * ap[1];
    }
    let t = ((ap[0] * ab[0] + ap[1] * ab[1]) / len2).clamp(0.0, 1.0);
    let q = [a[0] + t * ab[0], a[1] + t * ab[1]];
    let d = [p[0] - q[0], p[1] - q[1]];
    d[0] * d[0] + d[1] * d[1]
}

fn segments_intersect_strict(a: [f32; 2], b: [f32; 2], c: [f32; 2], d: [f32; 2]) -> bool {
    let d1 = cross(a, b, c);
    let d2 = cross(a, b, d);
    let d3 = cross(c, d, a);
    let d4 = cross(c, d, b);
    if ((d1 > 1e-6 && d2 < -1e-6) || (d1 < -1e-6 && d2 > 1e-6))
        && ((d3 > 1e-6 && d4 < -1e-6) || (d3 < -1e-6 && d4 > 1e-6))
    {
        return true;
    }
    let on_seg = |p: [f32; 2], q: [f32; 2], r: [f32; 2]| {
        cross(p, q, r).abs() <= 1e-5
            && r[0] >= p[0].min(q[0]) - 1e-5
            && r[0] <= p[0].max(q[0]) + 1e-5
            && r[1] >= p[1].min(q[1]) - 1e-5
            && r[1] <= p[1].max(q[1]) + 1e-5
    };
    on_seg(a, b, c) || on_seg(a, b, d) || on_seg(c, d, a) || on_seg(c, d, b)
}

fn point_in_polygon(p: [f32; 2], poly: &[[f32; 2]]) -> bool {
    let mut inside = false;
    let n = poly.len();
    let mut j = n - 1;
    for i in 0..n {
        let [xi, yi] = poly[i];
        let [xj, yj] = poly[j];
        if ((yi > p[1]) != (yj > p[1])) && (p[0] < (xj - xi) * (p[1] - yi) / (yj - yi) + xi) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn point_in_triangle(p: [f32; 2], a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> bool {
    let eps = -1e-5;
    cross(a, b, p) >= eps && cross(b, c, p) >= eps && cross(c, a, p) >= eps
}

fn polygon_signed_area(poly: &[[f32; 2]]) -> f32 {
    let mut sum = 0.0;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        sum += a[0] * b[1] - b[0] * a[1];
    }
    0.5 * sum
}

fn clamp_to_gutter(p: [f32; 2], w: f32, h: f32) -> [f32; 2] {
    [
        round2(p[0].clamp(-MAX_GUTTER_PT, w + MAX_GUTTER_PT)),
        round2(p[1].clamp(-MAX_GUTTER_PT, h + MAX_GUTTER_PT)),
    ]
}

type ComponentLoops = (Vec<[f32; 2]>, Vec<[f32; 2]>);
type TileGeom = (Vec<[f32; 2]>, Vec<[u16; 3]>, Vec<[f32; 2]>);
type PolySpec<'a> = ([f32; 2], &'a [[f32; 2]]);
type BilateralLimb<'a> = (&'a str, &'a str, Option<PolySpec<'a>>, Option<(f32, f32)>);

fn extract_components(alpha: &[u8], bw: usize, bh: usize) -> Vec<ComponentLoops> {
    let tw = bw * SCALE;
    let th = bh * SCALE;
    let pad = 3usize;
    let gw = tw + 2 * pad;
    let gh = th + 2 * pad;

    // Dilate occupied alpha pixels by 2 px (disk r^2 <= 5) so boundary simplification
    // always keeps >= 1 px clearance around every alpha > 0 pixel.
    let mut mask = vec![false; gw * gh];
    for y in 0..th {
        for x in 0..tw {
            if alpha[y * tw + x] == 0 {
                continue;
            }
            for dy in -2i32..=2 {
                for dx in -2i32..=2 {
                    if dx * dx + dy * dy <= 5 {
                        let gx = (x as i32 + pad as i32 + dx) as usize;
                        let gy = (y as i32 + pad as i32 + dy) as usize;
                        mask[gy * gw + gx] = true;
                    }
                }
            }
        }
    }

    // Eliminate checkerboard diagonal pinches so every contour vertex has degree 2.
    loop {
        let mut changed = false;
        for y in 1..gh - 1 {
            for x in 1..gw - 1 {
                let a = mask[y * gw + x];
                let b = mask[y * gw + x + 1];
                let c = mask[(y + 1) * gw + x];
                let d = mask[(y + 1) * gw + x + 1];
                if (a && d && !b && !c) || (!a && !d && b && c) {
                    mask[y * gw + x] = true;
                    mask[y * gw + x + 1] = true;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }

    // Flood-fill exterior to fill any interior holes in every component.
    let mut exterior = vec![false; gw * gh];
    let mut q = VecDeque::new();
    for x in 0..gw {
        for y in [0, gh - 1] {
            if !mask[y * gw + x] && !exterior[y * gw + x] {
                exterior[y * gw + x] = true;
                q.push_back((x, y));
            }
        }
    }
    for y in 0..gh {
        for x in [0, gw - 1] {
            if !mask[y * gw + x] && !exterior[y * gw + x] {
                exterior[y * gw + x] = true;
                q.push_back((x, y));
            }
        }
    }
    while let Some((x, y)) = q.pop_front() {
        for (nx, ny) in [
            (x.wrapping_sub(1), y),
            (x + 1, y),
            (x, y.wrapping_sub(1)),
            (x, y + 1),
        ] {
            if nx < gw && ny < gh && !mask[ny * gw + nx] && !exterior[ny * gw + nx] {
                exterior[ny * gw + nx] = true;
                q.push_back((nx, ny));
            }
        }
    }
    for i in 0..gw * gh {
        if !exterior[i] {
            mask[i] = true;
        }
    }

    // Label 4-connected components deterministically in scanline order.
    let mut comp_id = vec![0usize; gw * gh];
    let mut comp_count = 0usize;
    for y in 0..gh {
        for x in 0..gw {
            if mask[y * gw + x] && comp_id[y * gw + x] == 0 {
                comp_count += 1;
                let id = comp_count;
                comp_id[y * gw + x] = id;
                let mut stack = vec![(x, y)];
                while let Some((cx, cy)) = stack.pop() {
                    for (nx, ny) in [
                        (cx.wrapping_sub(1), cy),
                        (cx + 1, cy),
                        (cx, cy.wrapping_sub(1)),
                        (cx, cy + 1),
                    ] {
                        if nx < gw && ny < gh && mask[ny * gw + nx] && comp_id[ny * gw + nx] == 0 {
                            comp_id[ny * gw + nx] = id;
                            stack.push((nx, ny));
                        }
                    }
                }
            }
        }
    }

    let mut result = Vec::new();
    for id in 1..=comp_count {
        // Collect only perimeter alpha pixels (those adjacent to alpha==0 or tile edge).
        // Keeping every perimeter pixel >= margin inside the contour guarantees every
        // interior painted pixel is also strictly inside.
        let mut painted = Vec::new();
        for py in 0..th {
            for px in 0..tw {
                if alpha[py * tw + px] > 0 && comp_id[(py + pad) * gw + (px + pad)] == id {
                    let is_edge = px == 0
                        || py == 0
                        || px + 1 == tw
                        || py + 1 == th
                        || alpha[py * tw + px - 1] == 0
                        || alpha[py * tw + px + 1] == 0
                        || alpha[(py - 1) * tw + px] == 0
                        || alpha[(py + 1) * tw + px] == 0;
                    if is_edge {
                        painted.push([
                            (px as f32 + 0.5) / SCALE as f32,
                            (py as f32 + 0.5) / SCALE as f32,
                        ]);
                    }
                }
            }
        }
        if painted.is_empty() {
            continue;
        }

        // Collect directed outer boundary edges (clockwise in +y-down = positive signed area).
        let mut next_edge: BTreeMap<(usize, usize), (usize, usize)> = BTreeMap::new();
        for y in 0..gh {
            for x in 0..gw {
                if comp_id[y * gw + x] != id {
                    continue;
                }
                if y == 0 || comp_id[(y - 1) * gw + x] != id {
                    assert!(next_edge.insert((x, y), (x + 1, y)).is_none());
                }
                if x + 1 == gw || comp_id[y * gw + x + 1] != id {
                    assert!(next_edge.insert((x + 1, y), (x + 1, y + 1)).is_none());
                }
                if y + 1 == gh || comp_id[(y + 1) * gw + x] != id {
                    assert!(next_edge.insert((x + 1, y + 1), (x, y + 1)).is_none());
                }
                if x == 0 || comp_id[y * gw + x - 1] != id {
                    assert!(next_edge.insert((x, y + 1), (x, y)).is_none());
                }
            }
        }

        let start = *next_edge.keys().next().unwrap();
        let mut raw_loop = Vec::new();
        let mut cur = start;
        loop {
            raw_loop.push(cur);
            cur = next_edge[&cur];
            if cur == start {
                break;
            }
        }
        assert_eq!(raw_loop.len(), next_edge.len());

        // Remove strictly collinear grid points and map to clamped tile-local pt.
        let mut poly: Vec<[f32; 2]> = Vec::new();
        let n = raw_loop.len();
        for i in 0..n {
            let prev = raw_loop[(i + n - 1) % n];
            let curr = raw_loop[i];
            let next = raw_loop[(i + 1) % n];
            let d1 = (curr.0 as i32 - prev.0 as i32, curr.1 as i32 - prev.1 as i32);
            let d2 = (next.0 as i32 - curr.0 as i32, next.1 as i32 - curr.1 as i32);
            if d1.0 * d2.1 - d1.1 * d2.0 != 0 {
                let pt = [
                    (curr.0 as f32 - pad as f32) / SCALE as f32,
                    (curr.1 as f32 - pad as f32) / SCALE as f32,
                ];
                let clamped = clamp_to_gutter(pt, bw as f32, bh as f32);
                if poly.last() != Some(&clamped) {
                    poly.push(clamped);
                }
            }
        }
        while poly.len() > 3 && poly.first() == poly.last() {
            poly.pop();
        }
        if polygon_signed_area(&poly) < 0.0 {
            poly.reverse();
        }
        result.push((poly, painted));
    }
    result
}

fn covers_all_with_margin(poly: &[[f32; 2]], painted: &[[f32; 2]], margin_pt: f32) -> bool {
    let m2 = margin_pt * margin_pt;
    let n = poly.len();
    for &p in painted {
        if !point_in_polygon(p, poly) {
            return false;
        }
        for i in 0..n {
            let a = poly[i];
            let b = poly[(i + 1) % n];
            if dist_sq_point_segment(p, a, b) < m2 {
                return false;
            }
        }
    }
    true
}

fn is_simple_after_removal(poly: &[[f32; 2]], remove_idx: usize) -> bool {
    let n = poly.len();
    if n <= 3 {
        return false;
    }
    let prev = (remove_idx + n - 1) % n;
    let next = (remove_idx + 1) % n;
    let a = poly[prev];
    let c = poly[next];
    if (a[0] - c[0]).hypot(a[1] - c[1]) < 0.05 {
        return false;
    }
    for i in 0..n {
        let j = (i + 1) % n;
        if i == prev || j == prev || i == remove_idx || j == remove_idx || i == next || j == next {
            continue;
        }
        if segments_intersect_strict(a, c, poly[i], poly[j]) {
            return false;
        }
    }
    true
}

fn simplify_and_subdivide(
    mut poly: Vec<[f32; 2]>,
    painted: &[[f32; 2]],
    max_edge: f32,
) -> Vec<[f32; 2]> {
    // Keep at least 1.05 atlas px (0.35 pt) clearance around every painted pixel center.
    let margin_pt = (MIN_ALPHA_MARGIN_PX + 0.08) / SCALE as f32;

    // Remove near-collinear / tiny steps greedily, smallest area first.
    loop {
        if poly.len() <= 4 {
            break;
        }
        let n = poly.len();
        let mut best: Option<(usize, f32)> = None;
        for i in 0..n {
            let a = poly[(i + n - 1) % n];
            let b = poly[i];
            let c = poly[(i + 1) % n];
            let chord = (c[0] - a[0]).hypot(c[1] - a[1]);
            if chord > max_edge {
                continue;
            }
            let area = cross(a, b, c).abs() * 0.5;
            let height = if chord > 1e-5 {
                2.0 * area / chord
            } else {
                0.0
            };
            if height > 0.42 {
                continue;
            }
            if best.is_some_and(|(_, best_area)| area >= best_area) {
                continue;
            }
            if !is_simple_after_removal(&poly, i) {
                continue;
            }
            let mut candidate = poly.clone();
            candidate.remove(i);
            if polygon_signed_area(&candidate) <= 0.1 {
                continue;
            }
            if covers_all_with_margin(&candidate, painted, margin_pt) {
                best = Some((i, area));
            }
        }
        let Some((idx, _)) = best else { break };
        poly.remove(idx);
    }

    // Subdivide any boundary edge longer than max_edge so curves bend smoothly.
    let mut out = Vec::with_capacity(poly.len() * 2);
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        out.push(a);
        let len = (b[0] - a[0]).hypot(b[1] - a[1]);
        if len > max_edge {
            let steps = (len / max_edge).ceil() as usize;
            for s in 1..steps {
                let t = s as f32 / steps as f32;
                let p = [
                    round2(a[0] + (b[0] - a[0]) * t),
                    round2(a[1] + (b[1] - a[1]) * t),
                ];
                if out.last() != Some(&p) && p != b {
                    out.push(p);
                }
            }
        }
    }
    out
}

fn interior_points(poly: &[[f32; 2]], spacing: f32) -> Vec<[f32; 2]> {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for &[x, y] in poly {
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    let dy = spacing * 0.866_025_4;
    let min_dist2 = (0.55 * spacing).powi(2);
    let mut points = Vec::new();
    let mut row = 0usize;
    let mut y = min_y + dy * 0.5;
    while y < max_y {
        let offset = if row % 2 == 1 { 0.5 * spacing } else { 0.0 };
        let mut x = min_x + spacing * 0.5 + offset;
        while x < max_x {
            let p = [round2(x), round2(y)];
            if point_in_polygon(p, poly) {
                let clear = (0..poly.len()).all(|i| {
                    dist_sq_point_segment(p, poly[i], poly[(i + 1) % poly.len()]) >= min_dist2
                });
                if clear {
                    points.push(p);
                }
            }
            x += spacing;
        }
        y += dy;
        row += 1;
    }
    points
}

fn ear_clip(poly: &[[f32; 2]]) -> Vec<[u16; 3]> {
    let mut idx: Vec<u16> = (0..poly.len() as u16).collect();
    let mut tris = Vec::with_capacity(poly.len().saturating_sub(2));
    let mut guard = 0usize;
    while idx.len() > 3 {
        let m = idx.len();
        let mut clipped = false;
        // Prefer ears with the largest minimum angle (well-shaped triangles).
        let mut best: Option<(usize, f32)> = None;
        for k in 0..m {
            let i0 = idx[(k + m - 1) % m] as usize;
            let i1 = idx[k] as usize;
            let i2 = idx[(k + 1) % m] as usize;
            let (a, b, c) = (poly[i0], poly[i1], poly[i2]);
            let area2 = cross(a, b, c);
            if area2 <= 1e-6 {
                continue;
            }
            let contains_other = idx.iter().any(|&v| {
                let vi = v as usize;
                vi != i0 && vi != i1 && vi != i2 && point_in_triangle(poly[vi], a, b, c)
            });
            if contains_other {
                continue;
            }
            let e0 = (b[0] - a[0]).hypot(b[1] - a[1]);
            let e1 = (c[0] - b[0]).hypot(c[1] - b[1]);
            let e2 = (a[0] - c[0]).hypot(a[1] - c[1]);
            let quality = area2 / (e0 * e0 + e1 * e1 + e2 * e2).max(1e-6);
            if best.is_none_or(|(_, q)| quality > q) {
                best = Some((k, quality));
            }
        }
        if let Some((k, _)) = best {
            let m = idx.len();
            let a = idx[(k + m - 1) % m];
            let b = idx[k];
            let c = idx[(k + 1) % m];
            tris.push([a, b, c]);
            idx.remove(k);
            clipped = true;
        }
        guard += 1;
        assert!(
            clipped && guard <= poly.len() * 2,
            "ear clipping stalled on polygon with {} verts",
            poly.len()
        );
    }
    if idx.len() == 3 {
        tris.push([idx[0], idx[1], idx[2]]);
    }
    tris
}

/// Positive if `d` lies strictly inside the circumcircle of positively oriented `(a, b, c)`.
fn in_circle(a: [f32; 2], b: [f32; 2], c: [f32; 2], d: [f32; 2]) -> f64 {
    let ax = f64::from(a[0] - d[0]);
    let ay = f64::from(a[1] - d[1]);
    let bx = f64::from(b[0] - d[0]);
    let by = f64::from(b[1] - d[1]);
    let cx = f64::from(c[0] - d[0]);
    let cy = f64::from(c[1] - d[1]);
    let a2 = ax * ax + ay * ay;
    let b2 = bx * bx + by * by;
    let c2 = cx * cx + cy * cy;
    ax * (by * c2 - b2 * cy) - ay * (bx * c2 - b2 * cx) + a2 * (bx * cy - by * cx)
}

fn edge_key(u: u16, v: u16) -> (u16, u16) {
    if u < v { (u, v) } else { (v, u) }
}

fn triangulate_component(boundary: &[[f32; 2]], spacing: f32) -> (Vec<[f32; 2]>, Vec<[u16; 3]>) {
    let mut verts = boundary.to_vec();
    let mut tris = ear_clip(&verts);
    let boundary_edges: BTreeSet<(u16, u16)> = (0..boundary.len())
        .map(|i| edge_key(i as u16, ((i + 1) % boundary.len()) as u16))
        .collect();

    // Insert interior Steiner points one by one.
    for p in interior_points(boundary, spacing) {
        let Some(ti) = tris.iter().position(|&[a, b, c]| {
            point_in_triangle(p, verts[a as usize], verts[b as usize], verts[c as usize])
        }) else {
            continue;
        };
        let [a, b, c] = tris[ti];
        let v = verts.len() as u16;
        // Check if `p` sits very close to an interior edge to avoid zero-area splits.
        let edges = [(a, b, c), (b, c, a), (c, a, b)];
        let on_edge = edges.iter().find(|&&(u, w, _)| {
            !boundary_edges.contains(&edge_key(u, w))
                && dist_sq_point_segment(p, verts[u as usize], verts[w as usize]) < 1e-6
        });
        if let Some(&(u, w, opp1)) = on_edge {
            if let Some(tj) = tris
                .iter()
                .enumerate()
                .find_map(|(j, t)| (j != ti && t.contains(&u) && t.contains(&w)).then_some(j))
            {
                let opp2 = *tris[tj].iter().find(|&&x| x != u && x != w).unwrap();
                verts.push(p);
                tris[ti] = [u, v, opp1];
                tris[tj] = [v, w, opp1];
                tris.push([w, v, opp2]);
                tris.push([v, u, opp2]);
                continue;
            }
        }
        if cross(verts[a as usize], verts[b as usize], p) <= 1e-5
            || cross(verts[b as usize], verts[c as usize], p) <= 1e-5
            || cross(verts[c as usize], verts[a as usize], p) <= 1e-5
        {
            continue;
        }
        verts.push(p);
        tris[ti] = [a, b, v];
        tris.push([b, c, v]);
        tris.push([c, a, v]);
    }

    // Lawson edge flipping on all non-boundary edges for Constrained Delaunay quality.
    for _ in 0..verts.len() * 8 {
        let mut flipped = false;
        let mut adj: BTreeMap<(u16, u16), Vec<(usize, u16)>> = BTreeMap::new();
        for (ti, &[a, b, c]) in tris.iter().enumerate() {
            for (u, v, opp) in [(a, b, c), (b, c, a), (c, a, b)] {
                adj.entry(edge_key(u, v)).or_default().push((ti, opp));
            }
        }
        for (&(u, v), incident) in &adj {
            if boundary_edges.contains(&(u, v)) || incident.len() != 2 {
                continue;
            }
            let (t0, opp0) = incident[0];
            let (t1, opp1) = incident[1];
            // Orient shared edge (u, v) consistently with t0 = (a, b, opp0).
            let [a0, b0, c0] = tris[t0];
            let (p0, p1) = if (a0 == u && b0 == v) || (b0 == u && c0 == v) || (c0 == u && a0 == v) {
                (u, v)
            } else {
                (v, u)
            };
            // Convex quad check before flipping (p0, p1) -> (opp0, opp1).
            let (vp0, vp1, vo0, vo1) = (
                verts[p0 as usize],
                verts[p1 as usize],
                verts[opp0 as usize],
                verts[opp1 as usize],
            );
            if cross(vo0, vp0, vo1) <= 1e-5 || cross(vo0, vo1, vp1) <= 1e-5 {
                continue;
            }
            if in_circle(vp0, vp1, vo0, vo1) > 1e-6 {
                tris[t0] = [opp0, p0, opp1];
                tris[t1] = [opp0, opp1, p1];
                flipped = true;
                break;
            }
        }
        if !flipped {
            break;
        }
    }

    // Ensure positive winding on every triangle.
    for tri in &mut tris {
        if cross(
            verts[tri[0] as usize],
            verts[tri[1] as usize],
            verts[tri[2] as usize],
        ) < 0.0
        {
            tri.swap(1, 2);
        }
    }
    (verts, tris)
}

fn generate_tile_mesh(sheets: &CoatSheets, box_pt: [usize; 4], base_spacing: f32) -> TileGeom {
    let [bx, by, bw, bh] = box_pt;
    let alpha = sheets.tile_alpha(bx, by, bw, bh);
    let spacing = if bw.min(bh) < 9 {
        base_spacing.min(2.0)
    } else if bw.max(bh) > 22 {
        base_spacing.max(2.6)
    } else {
        base_spacing
    };
    let max_edge = (spacing * 1.15).clamp(2.2, 3.2);

    let mut all_verts = Vec::new();
    let mut all_tris = Vec::new();
    let mut main_boundary = Vec::new();
    for (raw_poly, painted) in extract_components(&alpha, bw, bh) {
        let boundary = simplify_and_subdivide(raw_poly, &painted, max_edge);
        if boundary.len() > main_boundary.len() {
            main_boundary = boundary.clone();
        }
        let (verts, tris) = triangulate_component(&boundary, spacing);
        let base = all_verts.len() as u16;
        all_verts.extend(verts);
        for [a, b, c] in tris {
            all_tris.push([base + a, base + b, base + c]);
        }
    }
    assert!(!all_verts.is_empty() && !all_tris.is_empty());

    // Verify every alpha > 0 pixel across all four coats lies inside the mesh with >= 1 px margin.
    let tw = bw * SCALE;
    let th = bh * SCALE;
    let offsets = [
        [0.0, 0.0],
        [-MIN_ALPHA_MARGIN_PX / SCALE as f32, 0.0],
        [MIN_ALPHA_MARGIN_PX / SCALE as f32, 0.0],
        [0.0, -MIN_ALPHA_MARGIN_PX / SCALE as f32],
        [0.0, MIN_ALPHA_MARGIN_PX / SCALE as f32],
    ];
    for py in 0..th {
        for px in 0..tw {
            if alpha[py * tw + px] == 0 {
                continue;
            }
            let cx = (px as f32 + 0.5) / SCALE as f32;
            let cy = (py as f32 + 0.5) / SCALE as f32;
            for [ox, oy] in offsets {
                let p = [cx + ox, cy + oy];
                let hit = all_tris.iter().any(|&[a, b, c]| {
                    point_in_triangle(
                        p,
                        all_verts[a as usize],
                        all_verts[b as usize],
                        all_verts[c as usize],
                    )
                });
                assert!(
                    hit,
                    "pixel ({px},{py}) + ({ox:.2},{oy:.2}) outside mesh for box {box_pt:?}"
                );
            }
        }
    }

    (all_verts, all_tris, main_boundary)
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn should_blend_parent(part: &str) -> bool {
    matches!(
        part,
        "tail-1"
            | "tail-2"
            | "tail-3"
            | "hind-far-thigh"
            | "hind-far-shin"
            | "fore-far-upper"
            | "fore-far-fore"
            | "hind-near-thigh"
            | "hind-near-shin"
            | "fore-near-upper"
            | "fore-near-fore"
            | "neck"
    )
}

fn compute_auto_weights(
    part: &str,
    parent: &str,
    origin: [f32; 2],
    pivot: [f32; 2],
    verts: &[[f32; 2]],
    blend_radius: f32,
    waist_neighbor: Option<(&str, f32)>,
) -> Vec<Vec<(String, f32)>> {
    // Compute child centroid relative to pivot to establish the bone axis.
    let mut sum = [0.0f32; 2];
    for &v in verts {
        sum[0] += origin[0] + v[0];
        sum[1] += origin[1] + v[1];
    }
    let inv = 1.0 / verts.len().max(1) as f32;
    let centroid = [sum[0] * inv, sum[1] * inv];
    let axis = [centroid[0] - pivot[0], centroid[1] - pivot[1]];
    let axis_len = axis[0].hypot(axis[1]).max(1e-4);
    let dir = [axis[0] / axis_len, axis[1] / axis_len];

    verts
        .iter()
        .map(|&v| {
            let p = [origin[0] + v[0], origin[1] + v[1]];
            if let Some((neighbor, waist_x)) = waist_neighbor {
                // Blend hips and chest smoothly across the waist overlap zone.
                let half = 4.0f32;
                let signed = if centroid[0] < waist_x {
                    p[0] - waist_x
                } else {
                    waist_x - p[0]
                };
                let w_other = 0.5 * smoothstep(-half, half, signed);
                if w_other > 0.01 {
                    let w_other = round2(w_other);
                    let w_self = round2(1.0 - w_other);
                    return vec![(part.to_owned(), w_self), (neighbor.to_owned(), w_other)];
                }
                return vec![(part.to_owned(), 1.0)];
            }
            if parent == "root" || !should_blend_parent(part) || blend_radius <= 0.0 {
                return vec![(part.to_owned(), 1.0)];
            }
            let rel = [p[0] - pivot[0], p[1] - pivot[1]];
            let dist = rel[0].hypot(rel[1]);
            let along = rel[0] * dir[0] + rel[1] * dir[1];
            // Proximal vertices near or behind the pivot blend smoothly toward the parent.
            if dist > blend_radius * 1.6 && along > blend_radius {
                return vec![(part.to_owned(), 1.0)];
            }
            let w_parent = 1.0 - smoothstep(-blend_radius * 0.65, blend_radius, along);
            let radial = 1.0 - smoothstep(blend_radius * 0.8, blend_radius * 1.6, dist);
            let wp = round2((w_parent * radial).clamp(0.0, 0.85));
            if wp < 0.02 {
                vec![(part.to_owned(), 1.0)]
            } else {
                vec![(part.to_owned(), round2(1.0 - wp)), (parent.to_owned(), wp)]
            }
        })
        .collect()
}

fn overlay(base: &mut Value, patch: &Value) {
    if let (Some(base), Some(patch)) = (base.as_object_mut(), patch.as_object()) {
        for (k, v) in patch {
            overlay(base.entry(k).or_insert(Value::Null), v);
        }
    } else {
        *base = patch.clone();
    }
}

fn num(v: &Value) -> f32 {
    v.as_f64().unwrap() as f32
}

fn round2_pt(p: [f32; 2]) -> [f32; 2] {
    [round2(p[0]), round2(p[1])]
}

fn key_offsets(verts: &[[f32; 2]], f: impl Fn([f32; 2]) -> [f32; 2]) -> Vec<[f32; 2]> {
    verts
        .iter()
        .map(|&v| {
            let t = f(v);
            round2_pt([t[0] - v[0], t[1] - v[1]])
        })
        .collect()
}

fn zero_offsets(n: usize) -> Vec<[f32; 2]> {
    vec![[0.0, 0.0]; n]
}

fn shape_track(param: &str, keys: Vec<(f32, Vec<[f32; 2]>)>) -> Value {
    let ks: Vec<Value> = keys
        .into_iter()
        .map(|(at, offsets)| json!({ "at": at, "offsets": offsets }))
        .collect();
    json!({ "param": param, "keys": ks })
}

fn part_origin_pivot(data: &Value, part_name: &str) -> ([f32; 2], [f32; 2]) {
    let p = &data["parts"][part_name];
    let tile = p["symbol"].as_str().unwrap();
    let vb = data["atlas"]["cropPt"].get(tile).unwrap_or(&p["viewBox"]);
    let reg = if p["registration"].is_array() {
        [num(&p["registration"][0]), num(&p["registration"][1])]
    } else {
        [0.0, 0.0]
    };
    let origin = [num(&vb[0]) + reg[0], num(&vb[1]) + reg[1]];
    let pivot = [num(&p["pivot"][0]), num(&p["pivot"][1])];
    (origin, pivot)
}

fn ray_polygon_dist(origin: [f32; 2], dir: [f32; 2], poly: &[[f32; 2]]) -> f32 {
    let mut best = f32::INFINITY;
    let n = poly.len();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let ab = [b[0] - a[0], b[1] - a[1]];
        let ao = [a[0] - origin[0], a[1] - origin[1]];
        let denom = dir[0] * ab[1] - dir[1] * ab[0];
        if denom.abs() < 1e-7 {
            continue;
        }
        let t = (ao[0] * ab[1] - ao[1] * ab[0]) / denom;
        let u = (ao[0] * dir[1] - ao[1] * dir[0]) / denom;
        if t > 1e-5 && (-1e-4..=1.0 + 1e-4).contains(&u) {
            best = best.min(t);
        }
    }
    assert!(
        best.is_finite(),
        "ray from {origin:?} dir {dir:?} missed polygon"
    );
    best
}

fn rotate_pt(p: [f32; 2], origin: [f32; 2], rad: f32) -> [f32; 2] {
    let (s, c) = rad.sin_cos();
    let dx = p[0] - origin[0];
    let dy = p[1] - origin[1];
    [origin[0] + c * dx - s * dy, origin[1] + s * dx + c * dy]
}

fn inflate_poly(poly: &[[f32; 2]], center: [f32; 2], margin: f32) -> Vec<[f32; 2]> {
    poly.iter()
        .map(|&[x, y]| {
            let dx = x - center[0];
            let dy = y - center[1];
            let r = dx.hypot(dy).max(1e-4);
            [x + dx / r * margin, y + dy / r * margin]
        })
        .collect()
}

fn poly_centroid(poly: &[[f32; 2]]) -> [f32; 2] {
    let mut sx = 0.0;
    let mut sy = 0.0;
    for &[x, y] in poly {
        sx += x;
        sy += y;
    }
    let inv = 1.0 / poly.len().max(1) as f32;
    [sx * inv, sy * inv]
}

fn radial_warp_pt(
    v: [f32; 2],
    src_c: [f32; 2],
    src_boundary: &[[f32; 2]],
    tgt_c: [f32; 2],
    tgt_poly: &[[f32; 2]],
    pre_rot_rad: f32,
) -> [f32; 2] {
    let vr = if pre_rot_rad.abs() > 1e-6 {
        rotate_pt(v, src_c, pre_rot_rad)
    } else {
        v
    };
    let dx = vr[0] - src_c[0];
    let dy = vr[1] - src_c[1];
    let r = dx.hypot(dy);
    if r < 1e-5 {
        return tgt_c;
    }
    let dir = [dx / r, dy / r];
    let rs = if pre_rot_rad.abs() > 1e-6 {
        let mut best = f32::INFINITY;
        let n = src_boundary.len();
        for i in 0..n {
            let a = rotate_pt(src_boundary[i], src_c, pre_rot_rad);
            let b = rotate_pt(src_boundary[(i + 1) % n], src_c, pre_rot_rad);
            let ab = [b[0] - a[0], b[1] - a[1]];
            let ao = [a[0] - src_c[0], a[1] - src_c[1]];
            let denom = dir[0] * ab[1] - dir[1] * ab[0];
            if denom.abs() < 1e-7 {
                continue;
            }
            let t = (ao[0] * ab[1] - ao[1] * ab[0]) / denom;
            let u = (ao[0] * dir[1] - ao[1] * dir[0]) / denom;
            if t > 1e-5 && (-1e-4..=1.0 + 1e-4).contains(&u) {
                best = best.min(t);
            }
        }
        assert!(best.is_finite(), "rotated ray missed src boundary");
        best
    } else {
        ray_polygon_dist(src_c, dir, src_boundary)
    };
    let rt = ray_polygon_dist(tgt_c, dir, tgt_poly);
    let scale = (r / rs).min(1.0) * rt;
    [tgt_c[0] + dir[0] * scale, tgt_c[1] + dir[1] * scale]
}

fn sit_offsets_from(
    verts: &[[f32; 2]],
    yaw_off: &[[f32; 2]],
    f: impl Fn([f32; 2]) -> [f32; 2],
) -> Vec<[f32; 2]> {
    verts
        .iter()
        .zip(yaw_off)
        .map(|(&v, &yo)| {
            let t = f(v);
            round2_pt([t[0] - v[0] - yo[0], t[1] - v[1] - yo[1]])
        })
        .collect()
}

fn assert_positive_winding(
    id: &str,
    verts: &[[f32; 2]],
    tris: &[[u16; 3]],
    yaw_off: &[[f32; 2]],
    sit_off: &[[f32; 2]],
) {
    for &[a, b, c] in tris {
        let p = |i: u16| {
            let k = i as usize;
            [
                verts[k][0] + yaw_off[k][0] + sit_off[k][0],
                verts[k][1] + yaw_off[k][1] + sit_off[k][1],
            ]
        };
        let area2 = cross(p(a), p(b), p(c));
        assert!(
            area2 > -0.15,
            "{id}: inverted triangle ({a},{b},{c}) area2={area2:.4}"
        );
    }
}

fn mirror_poly_x(poly: &[[f32; 2]], axis: f32) -> Vec<[f32; 2]> {
    let mut out: Vec<[f32; 2]> = poly.iter().map(|&[x, y]| [axis - x, y]).collect();
    out.reverse();
    out
}

fn shift_poly(poly: &[[f32; 2]], dx: f32, dy: f32) -> Vec<[f32; 2]> {
    poly.iter().map(|&[x, y]| [x + dx, y + dy]).collect()
}

/// Emits the unified body puppet meshes (`puppet:*`) with deterministic `yaw` and `sit`
/// shape keys. All standing, walking, turning, and sit/stand clips share this fixed
/// body layer stack without ever swapping a body tile or fading opacity.
fn emit_unified_body_puppet(
    art: &Value,
    left_art: &Value,
    sheets: &CoatSheets,
    tile_geom: &BTreeMap<String, TileGeom>,
    _blend: f32,
    meshes: &mut Vec<Value>,
) {
    let box_wh = |tile: &str| -> [f32; 2] {
        let b = art["atlas"]["boxes"][tile].as_array().unwrap();
        [num(&b[2]), num(&b[3])]
    };

    let push_mesh = |meshes: &mut Vec<Value>,
                     id: &str,
                     tile: &str,
                     part: &str,
                     weights: Vec<Vec<(String, f32)>>,
                     tracks: Vec<Value>| {
        let (verts, tris, _) = &tile_geom[tile];
        let mut entry = Map::new();
        entry.insert("id".into(), json!(id));
        entry.insert("tile".into(), json!(tile));
        entry.insert("part".into(), json!(part));
        entry.insert("vertices".into(), json!(verts));
        entry.insert("triangles".into(), json!(tris));
        entry.insert("weights".into(), json!(weights));
        if !tracks.is_empty() {
            entry.insert("shapeKeys".into(), Value::Array(tracks));
        }
        meshes.push(Value::Object(entry));
    };

    let rigid_weights =
        |part: &str, n: usize| -> Vec<Vec<(String, f32)>> { vec![vec![(part.to_owned(), 1.0)]; n] };

    let map_x_round = |verts: &[[f32; 2]],
                       w: f32,
                       h: f32,
                       cx: f32,
                       cy: f32,
                       x0: f32,
                       x1: f32,
                       y_scale: f32,
                       dy: f32,
                       round_left: f32,
                       round_right: f32| {
        key_offsets(verts, |[vx, vy]| {
            let u = (vx / w).clamp(-0.1, 1.1);
            let vn = ((vy - cy) / (h * 0.5)).clamp(-1.1, 1.1);
            let curve = vn * vn;
            let ex0 = x0 + round_left * curve;
            let ex1 = x1 - round_right * curve;
            let nx = cx + ex0 + u * (ex1 - ex0);
            let ny = cy + (vy - cy) * y_scale + dy;
            [nx, ny]
        })
    };

    let map_x =
        |verts: &[[f32; 2]], w: f32, cx: f32, x0: f32, x1: f32, y_scale: f32, dy: f32, cy: f32| {
            map_x_round(verts, w, 1.0, cx, cy, x0, x1, y_scale, dy, 0.0, 0.0)
        };

    // Chest flank map that tucks the lower white belly (v > 0.55) inward behind the bib
    // near front views so outer shoulders stay solid warm orange with zero hanging white sliver.
    let map_chest_flank = |verts: &[[f32; 2]],
                           w: f32,
                           h: f32,
                           cx: f32,
                           cy: f32,
                           x0: f32,
                           x1: f32,
                           y_scale: f32,
                           dy: f32,
                           round_outer: f32,
                           belly_tuck: f32,
                           is_left: bool| {
        key_offsets(verts, |[vx, vy]| {
            let u = (vx / w).clamp(-0.1, 1.1);
            let v = (vy / h).clamp(0.0, 1.0);
            let vn = ((vy - cy) / (h * 0.5)).clamp(-1.1, 1.1);
            let curve = vn * vn;
            let bt = smoothstep(0.50, 0.88, v) * belly_tuck;
            let (ex0, ex1) = if is_left {
                (x0, x1 - round_outer * curve - bt * 5.2)
            } else {
                (x0 + round_outer * curve + bt * 5.2, x1)
            };
            let nx = cx + ex0 + u * (ex1 - ex0);
            let outer = if is_left { u } else { 1.0 - u };
            let ny = cy + (vy - cy) * y_scale + dy - bt * (2.0 + 2.2 * outer);
            [nx, ny]
        })
    };

    let collapse_pt = |verts: &[[f32; 2]], target: [f32; 2]| key_offsets(verts, |_| target);

    // --- 1. CHEST FLANKS (cat-chest / cat-left-chest, 25x23, center (12.5, 11.5)) ---
    {
        let tile = "cat-chest";
        let (verts, tris, _) = &tile_geom[tile];
        let [w, h] = box_wh(tile);
        let (cx, cy) = (w * 0.5, h * 0.5);
        // Stay collapsed strictly inside the opaque bib until yaw crosses -12 deg,
        // and tuck the lower white belly behind the bib across front angles.
        let yaw_45 = map_chest_flank(verts, w, h, cx, cy, -10.5, 6.0, 1.0, 0.0, 0.8, 0.15, false);
        let yaw_keys = vec![
            (-90.0, collapse_pt(verts, [cx - 2.0, cy - 1.5])),
            (-45.0, collapse_pt(verts, [cx - 2.0, cy - 1.5])),
            (-12.0, collapse_pt(verts, [cx - 2.0, cy - 1.5])),
            (
                0.0,
                map_chest_flank(verts, w, h, cx, cy, -9.6, 0.5, 0.94, 0.0, 2.2, 1.0, false),
            ),
            (
                20.0,
                map_chest_flank(verts, w, h, cx, cy, -10.5, 3.5, 0.98, 0.0, 1.6, 0.75, false),
            ),
            (45.0, yaw_45.clone()),
            (90.0, zero_offsets(verts.len())),
        ];
        // At sit=1 (Sit Right, yaw=+45): tuck strictly inside cat-sit-hips U cat-sit-chest
        // so zero chest flank protrudes above the smooth seated back line.
        let sit_1 = sit_offsets_from(verts, &yaw_45, |[vx, vy]| {
            let u = (vx / w).clamp(0.0, 1.0);
            let v = (vy / h).clamp(0.0, 1.0);
            [cx - 6.0 + u * 12.0, cy - 6.0 + v * 11.0]
        });
        assert_positive_winding("puppet:chest-r", verts, tris, &yaw_45, &sit_1);
        push_mesh(
            meshes,
            "puppet:chest-r",
            tile,
            "chest",
            rigid_weights("chest", verts.len()),
            vec![
                shape_track("yaw", yaw_keys),
                shape_track("sit", vec![(0.0, zero_offsets(verts.len())), (1.0, sit_1)]),
            ],
        );
    }
    {
        let tile = "cat-left-chest";
        let (verts, tris, _) = &tile_geom[tile];
        let [w, h] = box_wh(tile);
        let (cx, cy) = (w * 0.5, h * 0.5);
        let yaw_m45 = map_chest_flank(verts, w, h, cx, cy, -6.0, 10.5, 1.0, 0.0, 0.8, 0.15, true);
        let yaw_keys = vec![
            (-90.0, zero_offsets(verts.len())),
            (-45.0, yaw_m45.clone()),
            (
                -20.0,
                map_chest_flank(verts, w, h, cx, cy, -3.5, 10.5, 0.98, 0.0, 1.6, 0.75, true),
            ),
            (
                0.0,
                map_chest_flank(verts, w, h, cx, cy, -0.5, 9.6, 0.94, 0.0, 2.2, 1.0, true),
            ),
            (12.0, collapse_pt(verts, [cx + 2.0, cy - 1.5])),
            (45.0, collapse_pt(verts, [cx + 2.0, cy - 1.5])),
            (90.0, collapse_pt(verts, [cx + 2.0, cy - 1.5])),
        ];
        let sit_1 = sit_offsets_from(verts, &yaw_m45, |[vx, vy]| {
            let u = (vx / w).clamp(0.0, 1.0);
            let v = (vy / h).clamp(0.0, 1.0);
            [cx - 6.0 + u * 12.0, cy - 6.0 + v * 11.0]
        });
        assert_positive_winding("puppet:chest-l", verts, tris, &yaw_m45, &sit_1);
        push_mesh(
            meshes,
            "puppet:chest-l",
            tile,
            "chest",
            rigid_weights("chest", verts.len()),
            vec![
                shape_track("yaw", yaw_keys),
                shape_track("sit", vec![(0.0, zero_offsets(verts.len())), (1.0, sit_1)]),
            ],
        );
    }

    // --- 2. FRONT CHEST BIB (cat-sit-chest, 18x18, bilateral white faceted chest shield) ---
    {
        let tile = "cat-sit-chest";
        let (verts, _, _) = &tile_geom[tile];
        let [w, h] = box_wh(tile);
        let (cx, cy) = (w * 0.5, h * 0.5);
        // Collapse inside the standing chest's opaque white breast (cx ± 5.0, cy - 0.5)
        // and keep the 65..78 deg emergence tucked cleanly inside the chest contour so
        // no white triangle ever hangs below the bell during StandToSit or Turn.
        let yaw_keys = vec![
            (-90.0, collapse_pt(verts, [cx - 5.0, cy - 0.5])),
            (-78.0, map_x(verts, w, cx, -6.5, -2.5, 0.52, -0.8, cy)),
            (-65.0, map_x(verts, w, cx, -7.8, -0.5, 0.74, -0.6, cy)),
            (-45.0, zero_offsets(verts.len())),
            (0.0, map_x(verts, w, cx, -8.8, 8.8, 0.98, 0.3, cy)),
            (45.0, zero_offsets(verts.len())),
            (65.0, map_x(verts, w, cx, 0.5, 7.8, 0.74, -0.6, cy)),
            (78.0, map_x(verts, w, cx, 2.5, 6.5, 0.52, -0.8, cy)),
            (90.0, collapse_pt(verts, [cx + 5.0, cy - 0.5])),
        ];
        push_mesh(
            meshes,
            "puppet:bib",
            tile,
            "chest",
            rigid_weights("chest", verts.len()),
            vec![shape_track("yaw", yaw_keys)],
        );
    }

    // --- 3. HIPS FLANKS (cat-hips 20x20 / cat-left-hips 20x19) ---
    // Approved cat-sit-hips world polygon (SVG - [48, 52]) relative to wp[HIPS] = [-4.0, -15.5].
    const GUTTER: f32 = 0.55;
    let sit_hips_rel_r: &[[f32; 2]] = &[
        [-13.0, 0.5],
        [-11.0, -4.5],
        [-2.0, -10.5],
        [2.0, -12.5],
        [13.0, -8.5],
        [16.0, -1.5],
        [13.0, 6.5],
        [9.0, 11.5],
        [3.5, 13.0],
        [-6.0, 11.5],
    ];
    {
        let tile = "cat-hips";
        let (verts, tris, boundary) = &tile_geom[tile];
        let [w, h] = box_wh(tile);
        let (cx, cy) = (w * 0.5, h * 0.5);
        let yaw_45 = map_x(verts, w, cx, -9.2, 6.8, 1.0, 0.0, cy);
        let yaw_keys = vec![
            (-90.0, collapse_pt(verts, [cx - 3.0, cy])),
            (-45.0, collapse_pt(verts, [cx - 3.0, cy])),
            (-20.0, collapse_pt(verts, [cx - 3.0, cy])),
            (
                0.0,
                map_x_round(verts, w, h, cx, cy, -8.0, -1.2, 0.94, 0.3, 1.5, 0.0),
            ),
            (25.0, map_x(verts, w, cx, -8.8, 4.2, 0.98, 0.0, cy)),
            (45.0, yaw_45.clone()),
            (90.0, zero_offsets(verts.len())),
        ];
        let tgt_c = [cx + 1.0, cy];
        let tgt_poly = inflate_poly(&shift_poly(sit_hips_rel_r, cx, cy), tgt_c, GUTTER);
        let src_c = poly_centroid(boundary);
        let sit_1 = sit_offsets_from(verts, &yaw_45, |v| {
            radial_warp_pt(v, src_c, boundary, tgt_c, &tgt_poly, 0.0)
        });
        assert_positive_winding("puppet:hips-r", verts, tris, &yaw_45, &sit_1);
        push_mesh(
            meshes,
            "puppet:hips-r",
            tile,
            "hips",
            rigid_weights("hips", verts.len()),
            vec![
                shape_track("yaw", yaw_keys),
                shape_track("sit", vec![(0.0, zero_offsets(verts.len())), (1.0, sit_1)]),
            ],
        );
    }
    {
        let tile = "cat-left-hips";
        let (verts, tris, boundary) = &tile_geom[tile];
        let [w, h] = box_wh(tile);
        let (cx, cy) = (w * 0.5, h * 0.5);
        let yaw_m45 = map_x(verts, w, cx, -6.8, 9.2, 1.0, 0.0, cy);
        let yaw_keys = vec![
            (-90.0, zero_offsets(verts.len())),
            (-45.0, yaw_m45.clone()),
            (-25.0, map_x(verts, w, cx, -4.2, 8.8, 0.98, 0.0, cy)),
            (
                0.0,
                map_x_round(verts, w, h, cx, cy, 1.2, 8.0, 0.94, 0.3, 0.0, 1.5),
            ),
            (20.0, collapse_pt(verts, [cx + 3.0, cy])),
            (45.0, collapse_pt(verts, [cx + 3.0, cy])),
            (90.0, collapse_pt(verts, [cx + 3.0, cy])),
        ];
        let tgt_c = [cx - 1.0, cy];
        let tgt_l = inflate_poly(
            &shift_poly(&mirror_poly_x(sit_hips_rel_r, 0.0), cx, cy),
            tgt_c,
            GUTTER,
        );
        let src_c = poly_centroid(boundary);
        let sit_1 = sit_offsets_from(verts, &yaw_m45, |v| {
            radial_warp_pt(v, src_c, boundary, tgt_c, &tgt_l, 0.0)
        });
        assert_positive_winding("puppet:hips-l", verts, tris, &yaw_m45, &sit_1);
        push_mesh(
            meshes,
            "puppet:hips-l",
            tile,
            "hips",
            rigid_weights("hips", verts.len()),
            vec![
                shape_track("yaw", yaw_keys),
                shape_track("sit", vec![(0.0, zero_offsets(verts.len())), (1.0, sit_1)]),
            ],
        );
    }

    // --- 4. HAUNCH FLANKS (cat-haunch 18x17 / cat-left-haunch 18x17) ---
    // Approved cat-sit-hind-near-thigh world polygon relative to wp[HAUNCH] = [-10.5, -10.5].
    let sit_haunch_rel_r: &[[f32; 2]] = &[
        [-9.0, 1.5],
        [-8.0, -3.5],
        [-4.5, -7.5],
        [0.5, -9.5],
        [5.5, -8.5],
        [8.5, -4.5],
        [9.0, 0.5],
        [6.5, 4.5],
        [1.5, 8.0],
        [-3.5, 9.0],
        [-7.5, 6.5],
    ];
    {
        let tile = "cat-haunch";
        let (verts, tris, boundary) = &tile_geom[tile];
        let [w, h] = box_wh(tile);
        let (cx, cy) = (w * 0.5, h * 0.5);
        let yaw_45 = map_x(verts, w, cx, -8.5, 6.8, 1.0, 0.0, cy);
        let yaw_keys = vec![
            (-90.0, collapse_pt(verts, [cx - 3.0, cy])),
            (-45.0, collapse_pt(verts, [cx - 3.0, cy])),
            (-15.0, collapse_pt(verts, [cx - 3.0, cy])),
            (0.0, map_x(verts, w, cx, -7.2, -3.0, 0.92, 0.5, cy)),
            (20.0, map_x(verts, w, cx, -7.8, 1.8, 0.96, 0.0, cy)),
            (45.0, yaw_45.clone()),
            (90.0, zero_offsets(verts.len())),
        ];
        let tgt_c = [cx, cy];
        let tgt_poly = inflate_poly(&shift_poly(sit_haunch_rel_r, cx, cy), tgt_c, GUTTER);
        let src_c = poly_centroid(boundary);
        let sit_1 = sit_offsets_from(verts, &yaw_45, |v| {
            radial_warp_pt(v, src_c, boundary, tgt_c, &tgt_poly, 0.0)
        });
        assert_positive_winding("puppet:haunch-r", verts, tris, &yaw_45, &sit_1);
        push_mesh(
            meshes,
            "puppet:haunch-r",
            tile,
            "haunch",
            rigid_weights("haunch", verts.len()),
            vec![
                shape_track("yaw", yaw_keys),
                shape_track("sit", vec![(0.0, zero_offsets(verts.len())), (1.0, sit_1)]),
            ],
        );
    }
    {
        let tile = "cat-left-haunch";
        let (verts, tris, boundary) = &tile_geom[tile];
        let [w, h] = box_wh(tile);
        let (cx, cy) = (w * 0.5, h * 0.5);
        let yaw_m45 = map_x(verts, w, cx, -6.8, 8.5, 1.0, 0.0, cy);
        let yaw_keys = vec![
            (-90.0, zero_offsets(verts.len())),
            (-45.0, yaw_m45.clone()),
            (-20.0, map_x(verts, w, cx, -1.8, 7.8, 0.96, 0.0, cy)),
            (0.0, map_x(verts, w, cx, 3.0, 7.2, 0.92, 0.5, cy)),
            (15.0, collapse_pt(verts, [cx + 3.0, cy])),
            (45.0, collapse_pt(verts, [cx + 3.0, cy])),
            (90.0, collapse_pt(verts, [cx + 3.0, cy])),
        ];
        // Shift target centroid toward the rear-bottom shadow bevel so the lit warm upper dome
        // expands smoothly across the seated haunch while keeping the exact outer silhouette.
        let tgt_c = [cx + 2.4, cy + 1.4];
        let tgt_l = inflate_poly(
            &shift_poly(&mirror_poly_x(sit_haunch_rel_r, 0.0), cx, cy),
            [cx, cy],
            GUTTER,
        );
        let src_c = poly_centroid(boundary);
        let sit_1 = sit_offsets_from(verts, &yaw_m45, |v| {
            radial_warp_pt(v, src_c, boundary, tgt_c, &tgt_l, 0.0)
        });
        assert_positive_winding("puppet:haunch-l", verts, tris, &yaw_m45, &sit_1);
        push_mesh(
            meshes,
            "puppet:haunch-l",
            tile,
            "haunch",
            rigid_weights("haunch", verts.len()),
            vec![
                shape_track("yaw", yaw_keys),
                shape_track("sit", vec![(0.0, zero_offsets(verts.len())), (1.0, sit_1)]),
            ],
        );
    }

    // --- 5. NECK & COLLAR CYLINDRICAL WRAP ---
    // Approved cat-sit-collar polygon (SVG - [48,52]) relative to wp[COLLAR] = [2.5, -22.2],
    // shifted slightly lower below the puppet chin so the visible mint band matches approved Sit.
    let sit_collar_rel_r: &[[f32; 2]] = &[
        [-10.5, -3.2],
        [-7.5, -2.4],
        [3.5, -1.6],
        [8.5, -2.2],
        [10.5, 2.4],
        [5.5, 5.0],
        [-0.5, 5.5],
        [-8.5, 3.4],
    ];
    // Approved cat-sit-neck polygon relative to wp[NECK] = [2.5, -22.0] (tucked neatly behind collar).
    let sit_neck_rel_r: &[[f32; 2]] = &[
        [-10.2, -4.2],
        [7.2, -2.6],
        [10.0, 2.0],
        [6.0, 4.4],
        [0.5, 5.8],
        [-7.5, 4.1],
    ];
    {
        let tile = "cat-collar";
        let (verts, tris, boundary) = &tile_geom[tile];
        let [w, h] = box_wh(tile);
        let (cx, cy) = (w * 0.5, h * 0.5);
        let ribbon = |x_start: f32, x_end: f32, y_outer: f32, y_inner: f32, thick: f32| {
            key_offsets(verts, |[vx, vy]| {
                let s = (((vx - 2.0) + (vy - 2.0)) / 20.0).clamp(-0.1, 1.1);
                let t = (((vy - 2.0) - (vx - 2.0)) / 10.0).clamp(-0.55, 0.55);
                let x = cx + x_start + s * (x_end - x_start);
                let y = cy + y_outer + s * (y_inner - y_outer) + t * thick;
                [x, y]
            })
        };
        let yaw_45 = ribbon(-9.0, 4.0, -0.5, 1.6, 5.5);
        let yaw_keys = vec![
            (-90.0, collapse_pt(verts, [cx - 8.5, cy + 0.5])),
            (-65.0, collapse_pt(verts, [cx - 8.5, cy + 0.5])),
            (-45.0, ribbon(-9.0, -2.0, -0.4, 1.6, 5.4)),
            (0.0, ribbon(-8.8, 1.4, -0.5, 1.8, 5.5)),
            (45.0, yaw_45.clone()),
            (90.0, zero_offsets(verts.len())),
        ];
        let tgt_c = [cx, cy + 0.2];
        let tgt_poly = inflate_poly(&shift_poly(sit_collar_rel_r, cx, cy), tgt_c, GUTTER);
        let src_c = poly_centroid(boundary);
        let sit_1 = sit_offsets_from(verts, &yaw_45, |v| {
            radial_warp_pt(
                v,
                src_c,
                boundary,
                tgt_c,
                &tgt_poly,
                (-42.0f32).to_radians(),
            )
        });
        assert_positive_winding("puppet:collar-r", verts, tris, &yaw_45, &sit_1);
        push_mesh(
            meshes,
            "puppet:collar-r",
            tile,
            "collar",
            rigid_weights("collar", verts.len()),
            vec![
                shape_track("yaw", yaw_keys),
                shape_track("sit", vec![(0.0, zero_offsets(verts.len())), (1.0, sit_1)]),
            ],
        );
    }
    {
        let tile = "cat-left-collar";
        let (verts, tris, boundary) = &tile_geom[tile];
        let [w, h] = box_wh(tile);
        let (cx, cy) = (w * 0.5, h * 0.5);
        let ribbon = |x_start: f32, x_end: f32, y_outer: f32, y_inner: f32, thick: f32| {
            key_offsets(verts, |[vx, vy]| {
                let s = (((12.0 - vx) + (vy - 2.0)) / 20.0).clamp(-0.1, 1.1);
                let t = (((vy - 2.0) - (12.0 - vx)) / 10.0).clamp(-0.55, 0.55);
                let x = cx + x_start + s * (x_end - x_start);
                let y = cy + y_outer + s * (y_inner - y_outer) + t * thick;
                [x, y]
            })
        };
        let yaw_m45 = ribbon(9.0, -4.0, -0.5, 1.6, 5.5);
        let yaw_keys = vec![
            (-90.0, zero_offsets(verts.len())),
            (-45.0, yaw_m45.clone()),
            (0.0, ribbon(8.8, -1.4, -0.5, 1.8, 5.5)),
            (45.0, ribbon(9.0, 2.0, -0.4, 1.6, 5.4)),
            (65.0, collapse_pt(verts, [cx + 8.5, cy + 0.5])),
            (90.0, collapse_pt(verts, [cx + 8.5, cy + 0.5])),
        ];
        let tgt_c = [cx, cy + 0.2];
        let tgt_l = inflate_poly(
            &shift_poly(&mirror_poly_x(sit_collar_rel_r, 0.0), cx, cy),
            tgt_c,
            GUTTER,
        );
        let src_c = poly_centroid(boundary);
        let sit_1 = sit_offsets_from(verts, &yaw_m45, |v| {
            radial_warp_pt(v, src_c, boundary, tgt_c, &tgt_l, 42.0f32.to_radians())
        });
        assert_positive_winding("puppet:collar-l", verts, tris, &yaw_m45, &sit_1);
        push_mesh(
            meshes,
            "puppet:collar-l",
            tile,
            "collar",
            rigid_weights("collar", verts.len()),
            vec![
                shape_track("yaw", yaw_keys),
                shape_track("sit", vec![(0.0, zero_offsets(verts.len())), (1.0, sit_1)]),
            ],
        );
    }
    {
        let tile = "cat-neck";
        let (verts, tris, boundary) = &tile_geom[tile];
        let [w, h] = box_wh(tile);
        let (cx, cy) = (w * 0.5, h * 0.5);
        let yaw_45 = map_x(verts, w, cx, -9.0, 3.0, 0.72, 0.2, cy);
        let yaw_keys = vec![
            (-90.0, collapse_pt(verts, [cx - 8.5, cy])),
            (-65.0, collapse_pt(verts, [cx - 8.5, cy])),
            (-45.0, map_x(verts, w, cx, -9.0, -2.5, 0.66, 0.4, cy)),
            (0.0, map_x(verts, w, cx, -8.5, 0.5, 0.68, 0.4, cy)),
            (45.0, yaw_45.clone()),
            (90.0, zero_offsets(verts.len())),
        ];
        let tgt_c = [cx, cy + 0.4];
        let tgt_poly = inflate_poly(&shift_poly(sit_neck_rel_r, cx, cy), tgt_c, GUTTER);
        let src_c = poly_centroid(boundary);
        let sit_1 = sit_offsets_from(verts, &yaw_45, |v| {
            radial_warp_pt(
                v,
                src_c,
                boundary,
                tgt_c,
                &tgt_poly,
                (-42.0f32).to_radians(),
            )
        });
        assert_positive_winding("puppet:neck-r", verts, tris, &yaw_45, &sit_1);
        push_mesh(
            meshes,
            "puppet:neck-r",
            tile,
            "neck",
            rigid_weights("neck", verts.len()),
            vec![
                shape_track("yaw", yaw_keys),
                shape_track("sit", vec![(0.0, zero_offsets(verts.len())), (1.0, sit_1)]),
            ],
        );
    }
    {
        let tile = "cat-left-neck";
        let (verts, tris, boundary) = &tile_geom[tile];
        let [w, h] = box_wh(tile);
        let (cx, cy) = (w * 0.5, h * 0.5);
        let yaw_m45 = map_x(verts, w, cx, -3.0, 9.0, 0.72, 0.2, cy);
        let yaw_keys = vec![
            (-90.0, zero_offsets(verts.len())),
            (-45.0, yaw_m45.clone()),
            (0.0, map_x(verts, w, cx, -0.5, 8.5, 0.68, 0.4, cy)),
            (45.0, map_x(verts, w, cx, 2.5, 9.0, 0.66, 0.4, cy)),
            (65.0, collapse_pt(verts, [cx + 8.5, cy])),
            (90.0, collapse_pt(verts, [cx + 8.5, cy])),
        ];
        let tgt_c = [cx, cy + 0.4];
        let tgt_l = inflate_poly(
            &shift_poly(&mirror_poly_x(sit_neck_rel_r, 0.0), cx, cy),
            tgt_c,
            GUTTER,
        );
        let src_c = poly_centroid(boundary);
        let sit_1 = sit_offsets_from(verts, &yaw_m45, |v| {
            radial_warp_pt(v, src_c, boundary, tgt_c, &tgt_l, 42.0f32.to_radians())
        });
        assert_positive_winding("puppet:neck-l", verts, tris, &yaw_m45, &sit_1);
        push_mesh(
            meshes,
            "puppet:neck-l",
            tile,
            "neck",
            rigid_weights("neck", verts.len()),
            vec![
                shape_track("yaw", yaw_keys),
                shape_track("sit", vec![(0.0, zero_offsets(verts.len())), (1.0, sit_1)]),
            ],
        );
    }

    // --- 6. TAIL (gradual yaw emergence across 0..90 deg + alpha-ribbon seated C-curl warp) ---
    //
    // Why a shared curvilinear alpha-ribbon warp instead of per-tile `radial_warp_pt`:
    // 1. `cat-tail-2` has a stepped top clip-path (`cat-tail-2-cut`) exposing a bright cream
    //    overlap wedge at local `(0..1.33, 0.33..1.67)` above its dark stripe (hidden under
    //    `cat-tail-3` in `Stand`/`Walk`). Warping the dilated mesh boundary radially pulled
    //    that overlap corner straight out past the dark stripe on the outer-left curve of `Sit`.
    // 2. Rotating `cat-tail-3` / `cat-left-tail-3` rigidly by `pre_rot_deg = ±84°` swung the
    //    horizontal bottom joint-cut edge (including `cat-tail-3-cut`'s 0.5 pt tab) sideways
    //    onto the exposed outer silhouette, leaving a ~1.5-2.0 pt recessed step/notch at the
    //    `tail-2`/`tail-3` join on both facings.
    // Mapping each tile's painted alpha cross-section along its smooth Bézier spine onto one
    // shared Catmull-Rom ribbon matching approved `#cat-tail` / `#cat-left-curled` keeps the
    // white tip non-singular (parallel rails over the already-rounded alpha tip), keeps the
    // `tail-3` base horizontal at its seated pivot (`y ≈ -18`), and tucks `cat-tail-2`'s top
    // overlap tab strictly inside `tail-3`'s opaque dark-brown base even under ±12° `TailSwish`.
    struct BezierSpine {
        pts: Vec<[f32; 2]>,
        arc: Vec<f32>,
        tans: Vec<[f32; 2]>,
    }

    impl BezierSpine {
        fn eval_pts(ctrl: &[[f32; 2]], t: f32) -> [f32; 2] {
            let mut work: Vec<[f32; 2]> = ctrl.to_vec();
            while work.len() > 1 {
                for i in 0..work.len() - 1 {
                    work[i] = [
                        work[i][0] + (work[i + 1][0] - work[i][0]) * t,
                        work[i][1] + (work[i + 1][1] - work[i][1]) * t,
                    ];
                }
                work.pop();
            }
            work[0]
        }

        fn eval_deriv(ctrl: &[[f32; 2]], t: f32) -> [f32; 2] {
            let n = (ctrl.len() - 1) as f32;
            let dctrl: Vec<[f32; 2]> = ctrl
                .windows(2)
                .map(|w| [n * (w[1][0] - w[0][0]), n * (w[1][1] - w[0][1])])
                .collect();
            Self::eval_pts(&dctrl, t)
        }

        fn new(ctrl: &[[f32; 2]]) -> Self {
            const SAMPLES: usize = 128;
            let mut pts = Vec::with_capacity(SAMPLES + 1);
            let mut tans = Vec::with_capacity(SAMPLES + 1);
            for i in 0..=SAMPLES {
                let t = i as f32 / SAMPLES as f32;
                pts.push(Self::eval_pts(ctrl, t));
                let d = Self::eval_deriv(ctrl, t);
                let len = d[0].hypot(d[1]).max(1e-6);
                tans.push([d[0] / len, d[1] / len]);
            }
            let mut arc = Vec::with_capacity(SAMPLES + 1);
            arc.push(0.0);
            for i in 0..SAMPLES {
                let seg = (pts[i + 1][0] - pts[i][0]).hypot(pts[i + 1][1] - pts[i][1]);
                arc.push(arc[i] + seg);
            }
            Self { pts, arc, tans }
        }

        /// Projects `p` onto the spine, returning `(arc_s_pt, signed_normal_pt)` where
        /// `N = (-Ty, Tx)` points right of tangent `T` in `+y`-down coordinates.
        fn project(&self, p: [f32; 2]) -> (f32, f32) {
            let n_segs = self.pts.len() - 1;
            let mut best_d2 = f32::INFINITY;
            let mut best_s = 0.0;
            let mut best_n = 0.0;
            for i in 0..n_segs {
                let a = self.pts[i];
                let b = self.pts[i + 1];
                let ab = [b[0] - a[0], b[1] - a[1]];
                let l2 = ab[0] * ab[0] + ab[1] * ab[1];
                let ap = [p[0] - a[0], p[1] - a[1]];
                let t_raw = if l2 > 1e-12 {
                    (ap[0] * ab[0] + ap[1] * ab[1]) / l2
                } else {
                    0.0
                };
                let tc = if (i == 0 && t_raw < 0.0) || (i + 1 == n_segs && t_raw > 1.0) {
                    t_raw
                } else {
                    t_raw.clamp(0.0, 1.0)
                };
                let q = [a[0] + tc * ab[0], a[1] + tc * ab[1]];
                let d = [p[0] - q[0], p[1] - q[1]];
                let d2 = d[0] * d[0] + d[1] * d[1];
                if d2 < best_d2 {
                    best_d2 = d2;
                    let tan = if i == 0 && tc < 0.0 {
                        self.tans[0]
                    } else if i + 1 == n_segs && tc > 1.0 {
                        self.tans[n_segs]
                    } else {
                        let t0 = self.tans[i];
                        let t1 = self.tans[i + 1];
                        let tx = t0[0] + (t1[0] - t0[0]) * tc;
                        let ty = t0[1] + (t1[1] - t0[1]) * tc;
                        let ln = tx.hypot(ty).max(1e-6);
                        [tx / ln, ty / ln]
                    };
                    best_s = self.arc[i] + tc * (self.arc[i + 1] - self.arc[i]);
                    best_n = d[0] * (-tan[1]) + d[1] * tan[0];
                }
            }
            (best_s, best_n)
        }
    }

    struct RibbonProfile {
        s0: f32,
        s1: f32,
        u_lo: f32,
        u_hi: f32,
        spans: Vec<(f32, f32)>,
    }

    impl RibbonProfile {
        fn from_alpha(
            spine: &BezierSpine,
            sheets: &CoatSheets,
            box_pt: [usize; 4],
            u_lo: f32,
            u_hi: f32,
        ) -> Self {
            const BINS: usize = 64;
            let [bx, by, bw, bh] = box_pt;
            let alpha = sheets.tile_alpha(bx, by, bw, bh);
            let (tw, th) = (bw * SCALE, bh * SCALE);
            let mut proj = Vec::new();
            let mut s0 = f32::INFINITY;
            let mut s1 = f32::NEG_INFINITY;
            for py in 0..th {
                for px in 0..tw {
                    if alpha[py * tw + px] >= 128 {
                        let p = [
                            (px as f32 + 0.5) / SCALE as f32,
                            (py as f32 + 0.5) / SCALE as f32,
                        ];
                        let (s, n) = spine.project(p);
                        s0 = s0.min(s);
                        s1 = s1.max(s);
                        proj.push((s, n));
                    }
                }
            }
            let pad = 0.5 / SCALE as f32 + 0.05;
            s0 -= pad;
            s1 += pad;
            let h = (s1 - s0).max(0.5);
            let mut spans = vec![(f32::INFINITY, f32::NEG_INFINITY); BINS];
            for &(s, n) in &proj {
                let idx = (((s - s0) / h) * (BINS - 1) as f32)
                    .round()
                    .clamp(0.0, (BINS - 1) as f32) as usize;
                spans[idx].0 = spans[idx].0.min(n - pad);
                spans[idx].1 = spans[idx].1.max(n + pad);
            }
            let valid: Vec<usize> = (0..BINS).filter(|&i| spans[i].0 <= spans[i].1).collect();
            for i in 0..BINS {
                if spans[i].0 > spans[i].1 {
                    let near = *valid
                        .iter()
                        .min_by_key(|&&j| i.abs_diff(j))
                        .expect("non-empty tail alpha profile");
                    spans[i] = spans[near];
                }
            }
            for _ in 0..3 {
                let prev = spans.clone();
                for i in 0..BINS {
                    let l = prev[i.saturating_sub(1)];
                    let c = prev[i];
                    let r = prev[(i + 1).min(BINS - 1)];
                    spans[i] = (
                        0.25 * l.0 + 0.5 * c.0 + 0.25 * r.0,
                        0.25 * l.1 + 0.5 * c.1 + 0.25 * r.1,
                    );
                }
            }
            Self {
                s0,
                s1,
                u_lo,
                u_hi,
                spans,
            }
        }

        fn span_at(&self, u: f32) -> (f32, f32) {
            let uc = u.clamp(self.u_lo, self.u_hi);
            let n = self.spans.len() - 1;
            let f = uc * n as f32;
            let i0 = (f.floor() as usize).min(n);
            let i1 = (i0 + 1).min(n);
            let t = f - i0 as f32;
            let a = self.spans[i0];
            let b = self.spans[i1];
            (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
        }
    }

    // Continuous approved seated tail ribbon in world coordinates (`#cat-tail`, SVG - [48, 52]).
    // Parallel full-width rails at the tip (`t = 0.91..1.00`) keep the already-rounded white
    // alpha cap of `cat-tail-3` / `cat-left-tail-3` non-singular and smooth.
    const SIT_TAIL_RIBBON_R: &[(f32, [f32; 2], [f32; 2])] = &[
        (0.00, [-12.0, -6.0], [-13.0, -13.0]),
        (0.11, [-16.0, -3.0], [-19.0, -11.0]),
        (0.22, [-21.0, -2.0], [-24.0, -10.0]),
        (0.34, [-27.0, -2.5], [-26.6, -10.5]),
        (0.45, [-32.0, -5.0], [-27.8, -11.1]),
        (0.55, [-35.2, -8.5], [-29.1, -12.4]),
        (0.65, [-36.8, -13.0], [-29.6, -13.9]),
        (0.74, [-36.3, -17.0], [-29.1, -16.6]),
        (0.78, [-35.4, -18.8], [-28.3, -17.9]),
        (0.84, [-33.8, -21.2], [-26.8, -19.8]),
        (0.91, [-31.0, -24.1], [-25.3, -22.2]),
        (1.00, [-29.4, -27.8], [-24.4, -26.4]),
    ];

    let catmull_rom =
        |p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], p3: [f32; 2], t: f32| -> [f32; 2] {
            let t2 = t * t;
            let t3 = t2 * t;
            let eval = |a: f32, b: f32, c: f32, d: f32| {
                0.5 * ((2.0 * b)
                    + (-a + c) * t
                    + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2
                    + (-a + 3.0 * b - 3.0 * c + d) * t3)
            };
            [
                eval(p0[0], p1[0], p2[0], p3[0]),
                eval(p0[1], p1[1], p2[1], p3[1]),
            ]
        };

    let sample_tail_ribbon_clamped = |t: f32, s_sign: f32| -> ([f32; 2], [f32; 2]) {
        let tc = t.clamp(0.0, 1.0);
        let mut i = 0usize;
        while i + 1 < SIT_TAIL_RIBBON_R.len() - 1 && SIT_TAIL_RIBBON_R[i + 1].0 < tc {
            i += 1;
        }
        let (t0, o0, in0) = SIT_TAIL_RIBBON_R[i];
        let (t1, o1, in1) = SIT_TAIL_RIBBON_R[i + 1];
        let f = (tc - t0) / (t1 - t0).max(1e-6);
        let i_prev = i.saturating_sub(1);
        let i_next = (i + 2).min(SIT_TAIL_RIBBON_R.len() - 1);
        let mut outer = catmull_rom(
            SIT_TAIL_RIBBON_R[i_prev].1,
            o0,
            o1,
            SIT_TAIL_RIBBON_R[i_next].1,
            f,
        );
        let mut inner = catmull_rom(
            SIT_TAIL_RIBBON_R[i_prev].2,
            in0,
            in1,
            SIT_TAIL_RIBBON_R[i_next].2,
            f,
        );
        if s_sign < 0.0 {
            outer[0] = -outer[0];
            inner[0] = -inner[0];
        }
        (outer, inner)
    };

    let sample_tail_ribbon = |t: f32, s_sign: f32| -> ([f32; 2], [f32; 2]) {
        if (0.0..=1.0).contains(&t) {
            return sample_tail_ribbon_clamped(t, s_sign);
        }
        let eps = 0.01;
        if t < 0.0 {
            let (o0, i0) = sample_tail_ribbon_clamped(0.0, s_sign);
            let (o1, i1) = sample_tail_ribbon_clamped(eps, s_sign);
            let d = t / eps;
            (
                [o0[0] + (o1[0] - o0[0]) * d, o0[1] + (o1[1] - o0[1]) * d],
                [i0[0] + (i1[0] - i0[0]) * d, i0[1] + (i1[1] - i0[1]) * d],
            )
        } else {
            let (o0, i0) = sample_tail_ribbon_clamped(1.0 - eps, s_sign);
            let (o1, i1) = sample_tail_ribbon_clamped(1.0, s_sign);
            let d = (t - 1.0) / eps;
            (
                [o1[0] + (o1[0] - o0[0]) * d, o1[1] + (o1[1] - o0[1]) * d],
                [i1[0] + (i1[0] - i0[0]) * d, i1[1] + (i1[1] - i0[1]) * d],
            )
        }
    };

    struct TailSegSpec<'a> {
        part: &'a str,
        tile_r: &'a str,
        tile_l: &'a str,
        sit_wp_r: [f32; 2],
        spine_r: &'a [[f32; 2]],
        prof_clamp: (f32, f32),
        t_range: (f32, f32),
    }

    let box_u4 = |tile: &str| -> [usize; 4] {
        let b = art["atlas"]["boxes"][tile].as_array().unwrap();
        [
            b[0].as_u64().unwrap() as usize,
            b[1].as_u64().unwrap() as usize,
            b[2].as_u64().unwrap() as usize,
            b[3].as_u64().unwrap() as usize,
        ]
    };

    let tail_specs = [
        TailSegSpec {
            part: "tail-1",
            tile_r: "cat-tail-1",
            tile_l: "cat-left-tail-1",
            sit_wp_r: [-16.0, -7.0],
            spine_r: &[[17.6, 9.2], [11.5, 6.8], [5.0, 0.5]],
            prof_clamp: (0.06, 0.88),
            t_range: (0.00, 0.52),
        },
        TailSegSpec {
            part: "tail-2",
            tile_r: "cat-tail-2",
            tile_l: "cat-left-tail-2",
            sit_wp_r: [-31.0, -9.0],
            spine_r: &[[5.4, 10.5], [4.5, 6.8], [3.8, 3.2], [4.0, 0.5]],
            prof_clamp: (0.14, 0.80),
            t_range: (0.42, 0.81),
        },
        TailSegSpec {
            part: "tail-3",
            tile_r: "cat-tail-3",
            tile_l: "cat-left-tail-3",
            sit_wp_r: [-32.0, -18.0],
            spine_r: &[[10.7, 10.8], [10.5, 6.2], [7.2, 3.2], [0.5, 2.4]],
            prof_clamp: (0.08, 0.72),
            t_range: (0.755, 1.00),
        },
    ];

    for spec in &tail_specs {
        for (is_right, tile, data) in [(true, spec.tile_r, art), (false, spec.tile_l, left_art)] {
            let s_sign = if is_right { 1.0f32 } else { -1.0f32 };
            let (verts, tris, _) = &tile_geom[tile];
            let (orig, piv) = part_origin_pivot(data, spec.part);
            let px = piv[0] - orig[0];
            let py = piv[1] - orig[1];
            let scale_rot_piv = |sx: f32, sy: f32, rot_deg: f32| {
                let (sr, cr) = rot_deg.to_radians().sin_cos();
                key_offsets(verts, |[vx, vy]| {
                    let dx = (vx - px) * sx;
                    let dy = (vy - py) * sy;
                    [px + cr * dx - sr * dy, py + sr * dx + cr * dy]
                })
            };
            let (r22, r45, r68) = if spec.part == "tail-1" {
                (10.0 * s_sign, 8.0 * s_sign, 4.0 * s_sign)
            } else {
                (0.0, 0.0, 0.0)
            };
            let yaw_mid = scale_rot_piv(0.50, 0.90, r45);
            let yaw_keys = if is_right {
                vec![
                    (-90.0, scale_rot_piv(0.0, 0.80, 0.0)),
                    (-16.0, scale_rot_piv(0.0, 0.80, 0.0)),
                    (0.0, scale_rot_piv(0.0, 0.80, 0.0)),
                    (22.0, scale_rot_piv(0.24, 0.85, r22)),
                    (45.0, yaw_mid.clone()),
                    (68.0, scale_rot_piv(0.76, 0.95, r68)),
                    (90.0, zero_offsets(verts.len())),
                ]
            } else {
                vec![
                    (-90.0, zero_offsets(verts.len())),
                    (-68.0, scale_rot_piv(0.76, 0.95, r68)),
                    (-45.0, yaw_mid.clone()),
                    (-22.0, scale_rot_piv(0.24, 0.85, r22)),
                    (0.0, scale_rot_piv(0.0, 0.80, 0.0)),
                    (16.0, scale_rot_piv(0.0, 0.80, 0.0)),
                    (90.0, scale_rot_piv(0.0, 0.80, 0.0)),
                ]
            };

            let b = box_u4(tile);
            let bw = b[2] as f32;
            let ctrl: Vec<[f32; 2]> = if is_right {
                spec.spine_r.to_vec()
            } else {
                spec.spine_r.iter().map(|&[x, y]| [bw - x, y]).collect()
            };
            let spine = BezierSpine::new(&ctrl);
            let prof =
                RibbonProfile::from_alpha(&spine, sheets, b, spec.prof_clamp.0, spec.prof_clamp.1);
            let src_h = (prof.s1 - prof.s0).max(0.5);
            let (t_start, t_end) = spec.t_range;
            let wp = [spec.sit_wp_r[0] * s_sign, spec.sit_wp_r[1]];

            let sit_1 = sit_offsets_from(verts, &yaw_mid, |v| {
                let (s_val, n_val) = spine.project(v);
                let u_raw = (s_val - prof.s0) / src_h;
                // Slightly compress the distal white tip of `cat-tail-3` / `cat-left-tail-3`
                // (38% of tile length) to match approved `cat-sit-tail-3`'s compact white tip.
                let u_mapped = if spec.part == "tail-3" && (0.0..=1.0).contains(&u_raw) {
                    u_raw + 0.24 * u_raw * (1.0 - u_raw)
                } else {
                    u_raw
                };
                let t_param = t_start + u_mapped * (t_end - t_start);
                let (n0, n1) = prof.span_at(u_raw);
                let nw = (n1 - n0).max(1.0);
                let w_raw = if is_right {
                    (n_val - n0) / nw
                } else {
                    (n1 - n_val) / nw
                };
                let (mut outer, mut inner) = sample_tail_ribbon(t_param, s_sign);
                let inset = |o: &mut [f32; 2], inn: &mut [f32; 2], fo: f32, fi: f32| {
                    let dx = inn[0] - o[0];
                    let dy = inn[1] - o[1];
                    o[0] += dx * fo;
                    o[1] += dy * fo;
                    inn[0] -= dx * fi;
                    inn[1] -= dy * fi;
                };
                match spec.part {
                    "tail-1" => {
                        let tuck = smoothstep(0.84, 1.00, u_raw);
                        if tuck > 0.0 {
                            inset(&mut outer, &mut inner, 0.14 * tuck, 0.14 * tuck);
                        }
                    }
                    "tail-2" => {
                        // Tuck top joint-overlap tab (local y < 2.8, holding cat-tail-2's cream
                        // corner at y < 1.8) smoothly inside tail-3's opaque dark-brown base.
                        let tuck_top = smoothstep(0.68, 1.00, u_raw);
                        if tuck_top > 0.0 {
                            inset(&mut outer, &mut inner, 0.30 * tuck_top, 0.28 * tuck_top);
                        }
                        // Softly round bottom cut corners so cat-left-tail-2's rectangular base
                        // blends cleanly over tail-1 at rest and during TailSwish.
                        let tuck_bot = 1.0 - smoothstep(0.00, 0.22, u_raw);
                        if tuck_bot > 0.0 {
                            inset(&mut outer, &mut inner, 0.14 * tuck_bot, 0.14 * tuck_bot);
                        }
                    }
                    "tail-3" => {
                        // Softly bevel proximal base corners right on the seated pivot (y ≈ -18).
                        let tuck_bot = 1.0 - smoothstep(0.00, 0.12, u_raw);
                        if tuck_bot > 0.0 {
                            inset(&mut outer, &mut inner, 0.07 * tuck_bot, 0.05 * tuck_bot);
                        }
                    }
                    _ => {}
                }
                let wx = outer[0] + (inner[0] - outer[0]) * w_raw;
                let wy = outer[1] + (inner[1] - outer[1]) * w_raw;
                [px + (wx - wp[0]), py + (wy - wp[1])]
            });
            let suffix = if is_right { "r" } else { "l" };
            let id = format!("puppet:{}-{suffix}", spec.part);
            assert_positive_winding(&id, verts, tris, &yaw_mid, &sit_1);
            for frac in [0.25f32, 0.50, 0.75] {
                let mid_sit: Vec<[f32; 2]> =
                    sit_1.iter().map(|&[x, y]| [x * frac, y * frac]).collect();
                assert_positive_winding(
                    &format!("{id}@sit={frac}"),
                    verts,
                    tris,
                    &yaw_mid,
                    &mid_sit,
                );
            }
            push_mesh(
                meshes,
                &id,
                tile,
                spec.part,
                rigid_weights(spec.part, verts.len()),
                vec![
                    shape_track("yaw", yaw_keys),
                    shape_track("sit", vec![(0.0, zero_offsets(verts.len())), (1.0, sit_1)]),
                ],
            );
        }
    }

    // --- 7. HIND THIGHS (right & left flanks) ---
    // Approved cat-sit-hind-near-shin world polygon relative to wp[HIND_NEAR_THIGH] = [-10.0, -13.0].
    let sit_hind_shin_rel_r: &[[f32; 2]] = &[
        [-8.0, 9.0],
        [0.0, 8.0],
        [6.0, 5.0],
        [9.0, 9.0],
        [6.0, 12.0],
        [-3.0, 12.0],
        [-6.0, 11.0],
    ];
    for (part, tile_r, tile_l, is_far) in [
        (
            "hind-near-thigh",
            "cat-hind-near-thigh",
            "cat-left-hind-near-thigh",
            false,
        ),
        (
            "hind-far-thigh",
            "cat-hind-far-thigh",
            "cat-left-hind-far-thigh",
            true,
        ),
    ] {
        // Right flank hind thigh
        {
            let (verts, tris, boundary) = &tile_geom[tile_r];
            let (orig, piv) = part_origin_pivot(art, part);
            let px = piv[0] - orig[0];
            let py = piv[1] - orig[1];
            let sx_at = |sx: f32| key_offsets(verts, |[vx, vy]| [px + (vx - px) * sx, vy]);
            let yaw_45 = sx_at(0.86);
            let yaw_keys = vec![
                (-90.0, collapse_pt(verts, [px, py])),
                (-25.0, collapse_pt(verts, [px, py])),
                (0.0, sx_at(0.55)),
                (45.0, yaw_45.clone()),
                (90.0, zero_offsets(verts.len())),
            ];
            let sit_1 = if is_far {
                sit_offsets_from(verts, &yaw_45, |_| [px, py])
            } else {
                let tgt_c = [px + 1.0, py + 9.2];
                let tgt = inflate_poly(&shift_poly(sit_hind_shin_rel_r, px, py), tgt_c, GUTTER);
                let src_c = poly_centroid(boundary);
                let out = sit_offsets_from(verts, &yaw_45, |v| {
                    radial_warp_pt(v, src_c, boundary, tgt_c, &tgt, 0.0)
                });
                assert_positive_winding("puppet:hind-near-thigh-r", verts, tris, &yaw_45, &out);
                out
            };
            push_mesh(
                meshes,
                &format!("puppet:{part}-r"),
                tile_r,
                part,
                rigid_weights(part, verts.len()),
                vec![
                    shape_track("yaw", yaw_keys),
                    shape_track("sit", vec![(0.0, zero_offsets(verts.len())), (1.0, sit_1)]),
                ],
            );
        }
        // Left flank hind thigh
        {
            let (verts, tris, boundary) = &tile_geom[tile_l];
            let (orig, piv) = part_origin_pivot(left_art, part);
            let px = piv[0] - orig[0];
            let py = piv[1] - orig[1];
            let sx_at = |sx: f32| key_offsets(verts, |[vx, vy]| [px + (vx - px) * sx, vy]);
            let yaw_m45 = sx_at(0.86);
            let yaw_keys = vec![
                (-90.0, zero_offsets(verts.len())),
                (-45.0, yaw_m45.clone()),
                (0.0, sx_at(0.55)),
                (25.0, collapse_pt(verts, [px, py])),
                (90.0, collapse_pt(verts, [px, py])),
            ];
            let sit_1 = if is_far {
                sit_offsets_from(verts, &yaw_m45, |_| [px, py])
            } else {
                let tgt_c = [px - 1.0, py + 9.2];
                let tgt = inflate_poly(
                    &shift_poly(&mirror_poly_x(sit_hind_shin_rel_r, 0.0), px, py),
                    tgt_c,
                    GUTTER,
                );
                let src_c = poly_centroid(boundary);
                let out = sit_offsets_from(verts, &yaw_m45, |v| {
                    radial_warp_pt(v, src_c, boundary, tgt_c, &tgt, 0.0)
                });
                assert_positive_winding("puppet:hind-near-thigh-l", verts, tris, &yaw_m45, &out);
                out
            };
            push_mesh(
                meshes,
                &format!("puppet:{part}-l"),
                tile_l,
                part,
                rigid_weights(part, verts.len()),
                vec![
                    shape_track("yaw", yaw_keys),
                    shape_track("sit", vec![(0.0, zero_offsets(verts.len())), (1.0, sit_1)]),
                ],
            );
        }
    }

    // --- 8. BILATERAL LIMBS & DETAILS ---
    // Approved bilateral cat-sit-fore-* targets (relative to seated pivots at y = -16, -9.5).
    let fnu_sit: &[[f32; 2]] = &[
        [-4.5, 2.0],
        [-3.5, -2.0],
        [0.0, -3.0],
        [3.0, -1.0],
        [4.5, 4.0],
        [4.4, 6.0],
        [0.0, 9.0],
        [-4.0, 7.0],
    ];
    let fnf_sit: &[[f32; 2]] = &[
        [-4.0, 0.5],
        [0.0, -1.5],
        [4.4, -0.5],
        [4.0, 5.5],
        [-2.0, 6.5],
    ];
    let ffu_sit: &[[f32; 2]] = &[
        [-4.0, -1.0],
        [0.0, -4.0],
        [3.0, 0.0],
        [3.5, 4.0],
        [3.1, 6.0],
        [-1.0, 9.0],
        [-4.5, 6.0],
    ];
    let fff_sit: &[[f32; 2]] = &[
        [-4.5, -0.5],
        [0.0, -1.5],
        [3.1, -0.5],
        [2.0, 5.5],
        [-4.0, 6.5],
    ];

    let bilateral_limbs: &[BilateralLimb<'_>] = &[
        (
            "fore-near-upper",
            "cat-fore-near-upper",
            Some(([0.0, 3.0], fnu_sit)),
            None,
        ),
        (
            "fore-near-fore",
            "cat-fore-near-fore",
            Some(([0.2, 2.5], fnf_sit)),
            None,
        ),
        ("fore-near-paw", "cat-fore-near-paw", None, None),
        (
            "fore-far-upper",
            "cat-fore-far-upper",
            Some(([-0.5, 3.0], ffu_sit)),
            None,
        ),
        (
            "fore-far-fore",
            "cat-fore-far-fore",
            Some(([-0.5, 2.5], fff_sit)),
            None,
        ),
        ("fore-far-paw", "cat-fore-far-paw", None, None),
        (
            "hind-near-shin",
            "cat-hind-near-shin",
            None,
            Some((0.22, 0.22)),
        ),
        ("hind-near-paw", "cat-fore-near-paw", None, None),
        ("hind-far-shin", "cat-hind-far-shin", None, Some((0.0, 0.0))),
        ("hind-far-paw", "cat-fore-far-paw", None, Some((0.0, 0.0))),
        ("bell", "cat-bell", None, None),
        ("snow-back", "cat-snow-back", None, None),
    ];

    for &(part, tile, sit_poly, sit_scale) in bilateral_limbs {
        let (verts, tris, boundary) = &tile_geom[tile];
        let (orig_r, piv_r) = part_origin_pivot(art, part);
        let (orig_l, piv_l) = part_origin_pivot(left_art, part);
        let rel_r = [orig_r[0] - piv_r[0], orig_r[1] - piv_r[1]];
        let rel_l = [orig_l[0] - piv_l[0], orig_l[1] - piv_l[1]];
        let delta = [rel_l[0] - rel_r[0], rel_l[1] - rel_r[1]];
        let mut tracks = Vec::new();
        let is_fore_arm = sit_poly.is_some();
        let mut yaw_at_45 = zero_offsets(verts.len());
        if delta[0].abs() > 0.02 || delta[1].abs() > 0.02 {
            let shift = |frac: f32| {
                key_offsets(verts, |[vx, vy]| {
                    [vx + delta[0] * frac, vy + delta[1] * frac]
                })
            };
            let is_hind_shin = matches!(part, "hind-near-shin" | "hind-far-shin");
            if is_fore_arm {
                yaw_at_45 = shift(0.5);
                // Mirror asymmetric Right-authored sit foreleg X offsets onto Left facing
                // (`yaw = -45`) without altering Stand/Walk (`±90`), Front (`0`), or Right (`+45`).
                let left_sit_dx = match part {
                    "fore-far-upper" => 1.00,
                    "fore-far-fore" => 1.25,
                    "fore-near-fore" => -0.35,
                    _ => 0.0,
                };
                let yaw_at_m45 = if left_sit_dx != 0.0 {
                    yaw_at_45
                        .iter()
                        .map(|o| [round2(o[0] + left_sit_dx), o[1]])
                        .collect()
                } else {
                    yaw_at_45.clone()
                };
                tracks.push(shape_track(
                    "yaw",
                    vec![
                        (-90.0, shift(1.0)),
                        (-45.0, yaw_at_m45),
                        (0.0, yaw_at_45.clone()),
                        (45.0, yaw_at_45.clone()),
                        (90.0, zero_offsets(verts.len())),
                    ],
                ));
            } else if is_hind_shin {
                // Foreshorten only the lower hind shin (`vy > py`) across `[-45°, +45°]`
                // (standing `Turn` where IK knee projects straight above the ankle) while leaving
                // `vy <= py` untouched so `Hug->Land` righting keeps its knee-to-paw overlap intact
                // and `±90°` (`Stand`/`Walk`) stays unchanged; `sit` is relative to `±45°`.
                let (sy_45, sy_0) = if part == "hind-far-shin" {
                    (0.65f32, 0.44f32)
                } else {
                    (0.85f32, 0.60f32)
                };
                let py = piv_r[1] - orig_r[1];
                let scale_y_shift = |sy: f32, frac: f32| {
                    key_offsets(verts, |[vx, vy]| {
                        let ny = if vy > py { py + (vy - py) * sy } else { vy };
                        [vx + delta[0] * frac, ny + delta[1] * frac]
                    })
                };
                yaw_at_45 = scale_y_shift(sy_45, 0.25);
                tracks.push(shape_track(
                    "yaw",
                    vec![
                        (-90.0, shift(1.0)),
                        (-45.0, scale_y_shift(sy_45, 0.75)),
                        (0.0, scale_y_shift(sy_0, 0.50)),
                        (45.0, yaw_at_45.clone()),
                        (90.0, zero_offsets(verts.len())),
                    ],
                ));
            } else {
                tracks.push(shape_track(
                    "yaw",
                    vec![
                        (-90.0, shift(1.0)),
                        (0.0, shift(0.5)),
                        (90.0, zero_offsets(verts.len())),
                    ],
                ));
            }
        }
        if let Some((tgt_c_rel, tgt_rel)) = sit_poly {
            let px = piv_r[0] - orig_r[0];
            let py = piv_r[1] - orig_r[1];
            let tgt_c = [px + tgt_c_rel[0], py + tgt_c_rel[1]];
            let tgt_p = inflate_poly(&shift_poly(tgt_rel, px, py), tgt_c, GUTTER);
            let src_c = poly_centroid(boundary);
            let sit_1 = sit_offsets_from(verts, &yaw_at_45, |v| {
                radial_warp_pt(v, src_c, boundary, tgt_c, &tgt_p, 0.0)
            });
            assert_positive_winding(&format!("puppet:{part}"), verts, tris, &yaw_at_45, &sit_1);
            tracks.push(shape_track(
                "sit",
                vec![(0.0, zero_offsets(verts.len())), (1.0, sit_1)],
            ));
        } else if let Some((sx, sy)) = sit_scale {
            let [w, _] = box_wh(tile);
            let px = w * 0.5;
            let py = piv_r[1] - orig_r[1];
            let sit_1 = if matches!(part, "hind-near-shin" | "hind-far-shin") {
                // Compute relative to yaw=±45° foreshortening so seated shins hit exact `sit_scale`.
                let base_y: Vec<[f32; 2]> = yaw_at_45.iter().map(|o| [0.0, o[1]]).collect();
                sit_offsets_from(verts, &base_y, |[vx, vy]| {
                    [px + (vx - px) * sx, py + (vy - py) * sy]
                })
            } else {
                key_offsets(verts, |[vx, vy]| [px + (vx - px) * sx, py + (vy - py) * sy])
            };
            tracks.push(shape_track(
                "sit",
                vec![(0.0, zero_offsets(verts.len())), (1.0, sit_1)],
            ));
        }
        push_mesh(
            meshes,
            &format!("puppet:{part}"),
            tile,
            part,
            rigid_weights(part, verts.len()),
            tracks,
        );
    }

    // --- 9. FOUR SMALL SOCKET CAPS (visible in Walk/Stand; collapse cleanly in Turn/Sit) ---
    for (part, tile) in [
        ("hind-far-hip", "cat-hind-far-hip"),
        ("fore-far-shoulder", "cat-fore-far-shoulder"),
        ("hind-near-hip", "cat-hind-near-hip"),
        ("fore-near-shoulder", "cat-fore-near-shoulder"),
    ] {
        let (verts, _, _) = &tile_geom[tile];
        let [w, h] = box_wh(tile);
        let (cx, cy) = (w * 0.5, h * 0.5);
        let collapsed = collapse_pt(verts, [cx, cy]);
        let (orig_r, piv_r) = part_origin_pivot(art, part);
        let (orig_l, piv_l) = part_origin_pivot(left_art, part);
        let delta = [
            (orig_l[0] - piv_l[0]) - (orig_r[0] - piv_r[0]),
            (orig_l[1] - piv_l[1]) - (orig_r[1] - piv_r[1]),
        ];
        let left_shift = key_offsets(verts, |[vx, vy]| [vx + delta[0], vy + delta[1]]);
        let yaw_keys = vec![
            (-90.0, left_shift),
            (-65.0, collapsed.clone()),
            (0.0, collapsed.clone()),
            (65.0, collapsed.clone()),
            (90.0, zero_offsets(verts.len())),
        ];
        push_mesh(
            meshes,
            &format!("puppet:{part}"),
            tile,
            part,
            rigid_weights(part, verts.len()),
            vec![shape_track("yaw", yaw_keys)],
        );
    }
}

/// Appends `crouch`, `bat`, and `hug` shape-key tracks to existing `puppet:*` body meshes.
///
/// Each track uses signed parameter values (`-1.0` Left, `0.0` Neutral, `+1.0` Right)
/// and fits the exact painted alpha contour of the approved play key poses (`crouch@420`,
/// `bat@230`, `hug@1550`) in both facings via monotonic scanline warping and exact
/// dual-complex skinning inversion.
fn append_play_shape_keys(
    art: &Value,
    left_art: &Value,
    sheets: &CoatSheets,
    meshes: &mut [Value],
) {
    #[derive(Clone)]
    struct SolvedTarget {
        sym: String,
        orig: [f32; 2],
        rpiv: [f32; 2],
        wpiv: [f32; 2],
        wang: f32,
    }

    #[derive(Clone, Copy)]
    struct Jtf {
        cos: f32,
        sin: f32,
        tx: f32,
        ty: f32,
        r: [f32; 2],
        d: [f32; 2],
    }

    impl Jtf {
        fn from_pivots(rp: [f32; 2], wp: [f32; 2], ang_deg: f32) -> Self {
            let (sin, cos) = ang_deg.to_radians().sin_cos();
            let tx = wp[0] - (cos * rp[0] - sin * rp[1]);
            let ty = wp[1] - (sin * rp[0] + cos * rp[1]);
            let half = sin.atan2(cos) * 0.5;
            let (rs, rc) = half.sin_cos();
            Self {
                cos,
                sin,
                tx,
                ty,
                r: [rc, rs],
                d: [0.5 * (tx * rc + ty * rs), 0.5 * (ty * rc - tx * rs)],
            }
        }
    }

    fn inv_skin_point(
        world: [f32; 2],
        sw: &[(String, f32)],
        tfs: &BTreeMap<String, Jtf>,
    ) -> [f32; 2] {
        let j0 = tfs[&sw[0].0];
        let (c, s, tx, ty) = if sw.len() == 1 || sw[1].1 == 0.0 {
            (j0.cos, j0.sin, j0.tx, j0.ty)
        } else {
            let mut rx = j0.r[0] * sw[0].1;
            let mut ry = j0.r[1] * sw[0].1;
            let mut dx = j0.d[0] * sw[0].1;
            let mut dy = j0.d[1] * sw[0].1;
            for (jn, w) in &sw[1..] {
                if *w == 0.0 {
                    continue;
                }
                let jm = tfs[jn];
                let sign = if j0.r[0] * jm.r[0] + j0.r[1] * jm.r[1] < 0.0 {
                    -*w
                } else {
                    *w
                };
                rx += jm.r[0] * sign;
                ry += jm.r[1] * sign;
                dx += jm.d[0] * sign;
                dy += jm.d[1] * sign;
            }
            let inv = rx.hypot(ry).max(1e-6).recip();
            rx *= inv;
            ry *= inv;
            dx *= inv;
            dy *= inv;
            (
                rx * rx - ry * ry,
                2.0 * rx * ry,
                2.0 * (dx * rx - dy * ry),
                2.0 * (dy * rx + dx * ry),
            )
        };
        let ux = world[0] - tx;
        let uy = world[1] - ty;
        [c * ux + s * uy, -s * ux + c * uy]
    }

    fn catmull_slope(d_prev: f32, d_next: f32, central: f32) -> f32 {
        if d_prev * d_next <= 0.0 {
            return 0.0;
        }
        let limit = 3.0 * d_prev.abs().min(d_next.abs());
        central.clamp(-limit, limit)
    }

    fn eval_yaw_at(mesh: &Value, yaw: f32) -> Vec<[f32; 2]> {
        let verts: Vec<[f32; 2]> = mesh["vertices"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| [num(&p[0]), num(&p[1])])
            .collect();
        let Some(tracks) = mesh.get("shapeKeys").and_then(Value::as_array) else {
            return verts;
        };
        let Some(track) = tracks.iter().find(|t| t["param"].as_str() == Some("yaw")) else {
            return verts;
        };
        let keys: Vec<(f32, Vec<[f32; 2]>)> = track["keys"]
            .as_array()
            .unwrap()
            .iter()
            .map(|k| {
                let at = num(&k["at"]);
                let offs = k["offsets"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|p| [num(&p[0]), num(&p[1])])
                    .collect();
                (at, offs)
            })
            .collect();
        if keys.is_empty() {
            return verts;
        }
        let add_offs = |offs: &[[f32; 2]]| -> Vec<[f32; 2]> {
            verts
                .iter()
                .zip(offs)
                .map(|(v, o)| [v[0] + o[0], v[1] + o[1]])
                .collect()
        };
        if keys.len() == 1 || yaw <= keys[0].0 {
            return add_offs(&keys[0].1);
        }
        let last = keys.len() - 1;
        if yaw >= keys[last].0 {
            return add_offs(&keys[last].1);
        }
        let mut seg = 0;
        while seg + 1 < last && yaw > keys[seg + 1].0 {
            seg += 1;
        }
        let h = keys[seg + 1].0 - keys[seg].0;
        if h <= 1e-6 {
            return add_offs(&keys[seg].1);
        }
        let t = ((yaw - keys[seg].0) / h).clamp(0.0, 1.0);
        let t2 = t * t;
        let t3 = t2 * t;
        let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
        let h10 = t3 - 2.0 * t2 + t;
        let h01 = -2.0 * t3 + 3.0 * t2;
        let h11 = t3 - t2;
        verts
            .iter()
            .enumerate()
            .map(|(vi, v)| {
                let y0 = keys[seg].1[vi];
                let y1 = keys[seg + 1].1[vi];
                let mut off = [0.0f32; 2];
                for axis in 0..2 {
                    let d = (y1[axis] - y0[axis]) / h;
                    let m0 = if seg == 0 {
                        0.5 * d
                    } else {
                        let prev = keys[seg - 1].1[vi][axis];
                        let d_prev = (y0[axis] - prev) / (keys[seg].0 - keys[seg - 1].0);
                        catmull_slope(
                            d_prev,
                            d,
                            (y1[axis] - prev) / (keys[seg + 1].0 - keys[seg - 1].0),
                        )
                    };
                    let m1 = if seg + 1 == last {
                        0.5 * d
                    } else {
                        let next = keys[seg + 2].1[vi][axis];
                        let d_next = (next - y1[axis]) / (keys[seg + 2].0 - keys[seg + 1].0);
                        catmull_slope(
                            d,
                            d_next,
                            (next - y0[axis]) / (keys[seg + 2].0 - keys[seg].0),
                        )
                    };
                    off[axis] = h00 * y0[axis] + h10 * h * m0 + h01 * y1[axis] + h11 * h * m1;
                }
                [v[0] + off[0], v[1] + off[1]]
            })
            .collect()
    }

    fn solve_legacy_keyframe(data: &Value, state: &str, ms: i64) -> BTreeMap<String, SolvedTarget> {
        let st = &data["states"][state];
        let kf = st["keyframes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|k| k["ms"].as_i64() == Some(ms))
            .unwrap_or_else(|| panic!("missing keyframe {state}@{ms}"));
        let bname = kf
            .get("bodyTile")
            .or_else(|| st.get("bodyTile"))
            .and_then(Value::as_str)
            .unwrap_or("rig");
        let anchor = [num(&data["anchor"][0]), num(&data["anchor"][1])];
        let (order, bt_parts) = if bname == "rig" {
            (data["paintOrder"].as_array().unwrap(), None)
        } else {
            let bt = &data["bodyTiles"][bname];
            (bt["paintOrder"].as_array().unwrap(), Some(&bt["parts"]))
        };
        let mut merged: BTreeMap<String, Value> = BTreeMap::new();
        for p in order {
            let name = p.as_str().unwrap();
            let mut val = data["parts"][name].clone();
            if let Some(ov) = bt_parts.and_then(|bp| bp.get(name)) {
                overlay(&mut val, ov);
            }
            merged.insert(name.to_owned(), val);
        }
        let ch = kf.get("channels").and_then(Value::as_object);
        let root = kf.get("root").map_or([0.0, 0.0], |r| {
            [r.get("dx").map_or(0.0, num), r.get("dy").map_or(0.0, num)]
        });

        let mut out: BTreeMap<String, SolvedTarget> = BTreeMap::new();
        fn resolve(
            name: &str,
            data: &Value,
            merged: &BTreeMap<String, Value>,
            ch: Option<&Map<String, Value>>,
            root: [f32; 2],
            anchor: [f32; 2],
            out: &mut BTreeMap<String, SolvedTarget>,
        ) -> SolvedTarget {
            if let Some(existing) = out.get(name) {
                return existing.clone();
            }
            let p = &merged[name];
            let sym = p["symbol"].as_str().unwrap().to_owned();
            let vb = data["atlas"]["cropPt"].get(&sym).unwrap_or(&p["viewBox"]);
            let reg = if p["registration"].is_array() {
                [num(&p["registration"][0]), num(&p["registration"][1])]
            } else {
                [0.0, 0.0]
            };
            let orig = [num(&vb[0]) + reg[0], num(&vb[1]) + reg[1]];
            let rpiv = [num(&p["pivot"][0]), num(&p["pivot"][1])];
            let parent = p["parent"].as_str().unwrap();
            let local_ang = ch.and_then(|m| m.get(name)).map_or(0.0, num).to_radians();
            let (wpiv, wang) = if parent == "root" || !merged.contains_key(parent) {
                (
                    [rpiv[0] - anchor[0] + root[0], rpiv[1] - anchor[1] + root[1]],
                    local_ang,
                )
            } else {
                let par = resolve(parent, data, merged, ch, root, anchor, out);
                let dx = rpiv[0] - par.rpiv[0];
                let dy = rpiv[1] - par.rpiv[1];
                let (s, c) = par.wang.sin_cos();
                (
                    [par.wpiv[0] + c * dx - s * dy, par.wpiv[1] + s * dx + c * dy],
                    par.wang + local_ang,
                )
            };
            let res = SolvedTarget {
                sym,
                orig,
                rpiv,
                wpiv,
                wang,
            };
            out.insert(name.to_owned(), res.clone());
            res
        }

        for p in order {
            let name = p.as_str().unwrap();
            resolve(name, data, &merged, ch, root, anchor, &mut out);
        }
        out
    }

    struct Profile {
        y0: f32,
        y1: f32,
        spans: Vec<(f32, f32)>,
    }

    impl Profile {
        fn from_points(pts: &[[f32; 2]]) -> Self {
            const BINS: usize = 64;
            let mut y0 = f32::INFINITY;
            let mut y1 = f32::NEG_INFINITY;
            for &[_, y] in pts {
                y0 = y0.min(y);
                y1 = y1.max(y);
            }
            // Account for painted pixel half-width (0.5 / 3 pt) plus tiny 0.16 pt chord-sag recovery.
            let pad = 0.5 / SCALE as f32 + 0.16;
            y0 -= pad;
            y1 += pad;
            let h = (y1 - y0).max(0.5);
            let mut spans = vec![(f32::INFINITY, f32::NEG_INFINITY); BINS];
            for &[x, y] in pts {
                let idx = (((y - y0) / h) * (BINS - 1) as f32)
                    .round()
                    .clamp(0.0, (BINS - 1) as f32) as usize;
                spans[idx].0 = spans[idx].0.min(x - pad);
                spans[idx].1 = spans[idx].1.max(x + pad);
            }
            // Fill any empty bins from nearest populated bin.
            let valid: Vec<usize> = (0..BINS).filter(|&i| spans[i].0 <= spans[i].1).collect();
            for i in 0..BINS {
                if spans[i].0 > spans[i].1 {
                    let near = *valid
                        .iter()
                        .min_by_key(|&&j| i.abs_diff(j))
                        .expect("non-empty alpha profile");
                    spans[i] = spans[near];
                }
            }
            // Single 3-tap smoothing pass removes stair-stepping while keeping silhouette corners crisp.
            let prev = spans.clone();
            for i in 0..BINS {
                let l = prev[i.saturating_sub(1)];
                let c = prev[i];
                let r = prev[(i + 1).min(BINS - 1)];
                spans[i] = (
                    0.25 * l.0 + 0.5 * c.0 + 0.25 * r.0,
                    0.25 * l.1 + 0.5 * c.1 + 0.25 * r.1,
                );
            }
            Self { y0, y1, spans }
        }

        fn span_at(&self, v: f32) -> (f32, f32) {
            let n = self.spans.len() - 1;
            let f = v.clamp(0.0, 1.0) * n as f32;
            let i0 = (f.floor() as usize).min(n);
            let i1 = (i0 + 1).min(n);
            let t = f - i0 as f32;
            let a = self.spans[i0];
            let b = self.spans[i1];
            (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
        }
    }

    let tile_box = |tile: &str| -> [usize; 4] {
        let b = art["atlas"]["boxes"][tile].as_array().unwrap();
        [
            b[0].as_u64().unwrap() as usize,
            b[1].as_u64().unwrap() as usize,
            b[2].as_u64().unwrap() as usize,
            b[3].as_u64().unwrap() as usize,
        ]
    };

    let collect_tile_pts = |tile: &str, align_rad: f32| -> Vec<[f32; 2]> {
        let [bx, by, bw, bh] = tile_box(tile);
        let alpha = sheets.tile_alpha(bx, by, bw, bh);
        let (tw, th) = (bw * SCALE, bh * SCALE);
        let (s, c) = (-align_rad).sin_cos();
        let mut pts = Vec::new();
        for py in 0..th {
            for px in 0..tw {
                if alpha[py * tw + px] >= 128 {
                    let lx = (px as f32 + 0.5) / SCALE as f32;
                    let ly = (py as f32 + 0.5) / SCALE as f32;
                    pts.push([c * lx - s * ly, s * lx + c * ly]);
                }
            }
        }
        pts
    };

    let collect_target_pts_x = |targets: &[&SolvedTarget],
                                mirror_x: bool,
                                x_clip: Option<(f32, f32)>,
                                y_clip: Option<(f32, f32)>,
                                align_rad: f32|
     -> Vec<[f32; 2]> {
        let (sa, ca) = (-align_rad).sin_cos();
        let mut pts = Vec::new();
        for tgt in targets {
            let [bx, by, bw, bh] = tile_box(&tgt.sym);
            let alpha = sheets.tile_alpha(bx, by, bw, bh);
            let (tw, th) = (bw * SCALE, bh * SCALE);
            let (st, ct) = tgt.wang.sin_cos();
            for py in 0..th {
                for px in 0..tw {
                    if alpha[py * tw + px] >= 128 {
                        let lx = (px as f32 + 0.5) / SCALE as f32;
                        let ly = (py as f32 + 0.5) / SCALE as f32;
                        let rx = tgt.orig[0] + lx - tgt.rpiv[0];
                        let ry = tgt.orig[1] + ly - tgt.rpiv[1];
                        let mut wx = tgt.wpiv[0] + ct * rx - st * ry;
                        let wy = tgt.wpiv[1] + st * rx + ct * ry;
                        if mirror_x {
                            wx = -wx;
                        }
                        if let Some((x0, x1)) = x_clip
                            && (wx < x0 || wx > x1)
                        {
                            continue;
                        }
                        if let Some((y0, y1)) = y_clip
                            && (wy < y0 || wy > y1)
                        {
                            continue;
                        }
                        pts.push([ca * wx - sa * wy, sa * wx + ca * wy]);
                    }
                }
            }
        }
        pts
    };
    let collect_target_pts = |targets: &[&SolvedTarget],
                              x_clip: Option<(f32, f32)>,
                              y_clip: Option<(f32, f32)>,
                              align_rad: f32|
     -> Vec<[f32; 2]> {
        collect_target_pts_x(targets, false, x_clip, y_clip, align_rad)
    };

    let is_center_part = |p: &str| matches!(p, "hips" | "chest" | "haunch" | "neck" | "collar");

    let rest_pivot_of = |data: &Value, part: &str| -> [f32; 2] {
        let (orig, piv) = part_origin_pivot(data, part);
        if is_center_part(part) {
            let sym = data["parts"][part]["symbol"].as_str().unwrap();
            let [_, _, bw, bh] = tile_box(sym);
            [orig[0] + bw as f32 * 0.5, orig[1] + bh as f32 * 0.5]
        } else {
            piv
        }
    };

    let paw_sole_off = |part: &str, yaw: f32| -> [f32; 2] {
        let (or_r, pv_r) = part_origin_pivot(art, part);
        let (or_l, pv_l) = part_origin_pivot(left_art, part);
        let rr = [or_r[0] - pv_r[0], or_r[1] - pv_r[1]];
        let rl = [or_l[0] - pv_l[0], or_l[1] - pv_l[1]];
        let frac = ((90.0 - yaw) / 180.0).clamp(0.0, 1.0);
        [
            rr[0] + (rl[0] - rr[0]) * frac + 4.5,
            rr[1] + (rl[1] - rr[1]) * frac + 5.5,
        ]
    };

    // Canonical key-pose skeletons matching `crates/effects-core/src/cat/art/puppet/play.rs`.
    let build_key_tfs = |pose: &str, s: f32, data: &Value| -> BTreeMap<String, Jtf> {
        let yaw = 45.0 * s;
        let sub2 = |a: [f32; 2], b: [f32; 2]| [a[0] - b[0], a[1] - b[1]];
        let specs: Vec<(&str, [f32; 2], f32)> = match pose {
            "crouch" => vec![
                ("hips", [-11.0 * s, -14.5], 0.0),
                ("chest", [5.0 * s, -14.5], 0.0),
                ("haunch", [-17.0 * s, -15.0], -8.0 * s),
                ("neck", [3.0 * s, -16.5], 0.0),
                ("collar", [3.0 * s, -18.0], 0.0),
                ("bell", [9.0 * s, -12.0], 0.0),
                ("snow-back", [-17.0 * s, -25.0], 0.0),
                ("fore-near-upper", [-4.0 * s, -11.0], -35.0 * s),
                ("fore-near-fore", [2.0 * s, -6.0], -72.0 * s),
                (
                    "fore-near-paw",
                    sub2([13.25 * s, 0.0], paw_sole_off("fore-near-paw", yaw)),
                    0.0,
                ),
                ("fore-far-upper", [10.0 * s, -9.0], -50.0 * s),
                ("fore-far-fore", [16.0 * s, -5.5], -55.0 * s),
                (
                    "fore-far-paw",
                    sub2([21.75 * s, -1.0], paw_sole_off("fore-far-paw", yaw)),
                    0.0,
                ),
                ("hind-near-thigh", [-20.5 * s, -12.5], -8.0 * s),
                ("hind-near-shin", [-17.0 * s, -7.0], 0.0),
                (
                    "hind-near-paw",
                    sub2([-11.75 * s, -0.5], paw_sole_off("hind-near-paw", yaw)),
                    0.0,
                ),
                ("hind-far-thigh", [-12.0 * s, -14.0], 0.0),
                ("hind-far-shin", [-12.0 * s, -11.0], 0.0),
                ("hind-far-paw", [-12.0 * s, -9.0], 0.0),
                ("tail-1", [-21.0 * s, -17.0], 0.0),
                ("tail-2", [-31.0 * s, -19.0], 0.0),
                ("tail-3", [-37.0 * s, -27.0], 0.0),
                ("hind-far-hip", [-12.0 * s, -14.0], 0.0),
                ("hind-near-hip", [-16.0 * s, -14.0], 0.0),
                ("fore-far-shoulder", [8.0 * s, -12.0], 0.0),
                ("fore-near-shoulder", [-4.0 * s, -12.0], 0.0),
            ],
            "bat" => vec![
                ("hips", [-6.0 * s, -14.0], 0.0),
                ("chest", [1.0 * s, -14.0], 0.0),
                ("haunch", [-15.5 * s, -10.5], 0.0),
                ("neck", [0.0, -21.0], 0.0),
                ("collar", [0.0, -21.0], 0.0),
                ("bell", [3.0 * s, -18.0], 0.0),
                ("snow-back", [-16.0 * s, -17.0], -18.0 * s),
                ("fore-near-upper", [-4.0 * s, -15.0], -42.0 * s),
                ("fore-near-fore", [4.0 * s, -9.0], -86.0 * s),
                ("fore-near-paw", [18.5 * s, -10.0], 18.0 * s),
                ("fore-far-upper", [2.0 * s, -15.0], 0.0),
                ("fore-far-fore", [1.8 * s, -8.0], 0.0),
                (
                    "fore-far-paw",
                    sub2([1.75 * s, 0.0], paw_sole_off("fore-far-paw", yaw)),
                    0.0,
                ),
                ("hind-near-thigh", [-15.0 * s, -13.0], 20.0 * s),
                ("hind-near-shin", [-14.0 * s, -5.0], 0.0),
                (
                    "hind-near-paw",
                    sub2([-12.75 * s, -1.0], paw_sole_off("hind-near-paw", yaw)),
                    0.0,
                ),
                ("hind-far-thigh", [-10.0 * s, -14.0], 0.0),
                ("hind-far-shin", [-10.0 * s, -11.0], 0.0),
                ("hind-far-paw", [-10.0 * s, -9.0], 0.0),
                ("tail-1", [-16.0 * s, -8.0], 21.0 * s),
                ("tail-2", [-29.6 * s, -14.3], 21.0 * s),
                ("tail-3", [-27.4 * s, -23.1], 21.0 * s),
                ("hind-far-hip", [-10.0 * s, -14.0], 0.0),
                ("hind-near-hip", [-15.0 * s, -13.0], 0.0),
                ("fore-far-shoulder", [2.0 * s, -15.0], 0.0),
                ("fore-near-shoulder", [-4.0 * s, -15.0], 0.0),
            ],
            "hug" => vec![
                ("hips", [-6.0 * s, -7.0], 0.0),
                ("chest", [-5.0 * s, -22.5], 0.0),
                ("haunch", [-20.5 * s, -15.5], 0.0),
                ("neck", [12.0 * s, -13.0], 66.0 * s),
                ("collar", [12.0 * s, -13.0], 66.0 * s),
                ("bell", [13.626_946 * s, -9.345_818], 66.0 * s),
                ("snow-back", [-6.0 * s, -12.0], 0.0),
                ("fore-near-upper", [7.0 * s, -14.0], 0.0),
                ("fore-near-fore", [2.0 * s, -16.0], 0.0),
                ("fore-near-paw", [0.0, -17.0], 39.0 * s),
                ("fore-far-upper", [7.0 * s, -20.0], 0.0),
                ("fore-far-fore", [2.0 * s, -26.0], 0.0),
                ("fore-far-paw", [-0.5 * s, -30.0], 20.0 * s),
                ("hind-near-thigh", [-21.0 * s, -14.0], 0.0),
                ("hind-near-shin", [-17.0 * s, -16.0], 0.0),
                ("hind-near-paw", [-14.0 * s, -18.0], 43.0 * s),
                ("hind-far-thigh", [-22.0 * s, -19.0], 0.0),
                ("hind-far-shin", [-18.0 * s, -24.0], 0.0),
                ("hind-far-paw", [-15.0 * s, -29.0], 16.0 * s),
                ("tail-1", [-28.0 * s, -12.0], 0.0),
                ("tail-2", [-18.0 * s, -7.0], 0.0),
                ("tail-3", [-8.0 * s, -5.0], 0.0),
                ("hind-far-hip", [-20.0 * s, -16.0], 0.0),
                ("hind-near-hip", [-20.0 * s, -15.0], 0.0),
                ("fore-far-shoulder", [7.0 * s, -20.0], 0.0),
                ("fore-near-shoulder", [7.0 * s, -14.0], 0.0),
            ],
            _ => unreachable!(),
        };
        specs
            .into_iter()
            .map(|(part, wp, ang)| {
                let rp = rest_pivot_of(data, part);
                (part.to_owned(), Jtf::from_pivots(rp, wp, ang))
            })
            .collect()
    };

    enum WarpSpec<'a> {
        Collapse([f32; 2]),
        Exact(&'a str),
        ExactWorld(&'a str),
        /// Orientation-preserving 2D similarity transform (uniform scale + rotation + translation)
        /// fitted to a single approved target part, keeping paw tiles strictly rigid.
        RigidFit {
            target: &'a str,
            dst_align_deg: f32,
            ground_flush: bool,
        },
        Fit {
            targets: &'a [&'a str],
            x_clip: Option<(f32, f32)>,
            y_clip: Option<(f32, f32)>,
            src_align_deg: f32,
            dst_align_deg: f32,
            inset: f32,
        },
        FitStyled {
            targets: &'a [&'a str],
            mirror_right: bool,
            x_clip: Option<(f32, f32)>,
            y_clip: Option<(f32, f32)>,
            src_align_deg: f32,
            dst_align_deg: f32,
            inset: f32,
            u_curve: f32,
            v_curve: f32,
        },
    }

    let solve_pose_offsets = |mesh: &Value,
                              side_data: &Value,
                              yaw: f32,
                              tfs: &BTreeMap<String, Jtf>,
                              legacy: &BTreeMap<String, SolvedTarget>,
                              mirror_src: &BTreeMap<String, SolvedTarget>,
                              spec: WarpSpec<'_>|
     -> Vec<[f32; 2]> {
        let id = mesh["id"].as_str().unwrap();
        let tile = mesh["tile"].as_str().unwrap();
        let part = mesh["part"].as_str().unwrap();
        let verts: Vec<[f32; 2]> = mesh["vertices"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| [num(&p[0]), num(&p[1])])
            .collect();
        let weights: Vec<Vec<(String, f32)>> = mesh["weights"]
            .as_array()
            .unwrap()
            .iter()
            .map(|list| {
                list.as_array()
                    .unwrap()
                    .iter()
                    .map(|pair| {
                        let arr = pair.as_array().unwrap();
                        (arr[0].as_str().unwrap().to_owned(), num(&arr[1]))
                    })
                    .collect()
            })
            .collect();
        let base_at_yaw = eval_yaw_at(mesh, yaw);
        let src_orig = if id == "puppet:bib" {
            let chest_c = rest_pivot_of(art, "chest");
            let [_, _, bw, bh] = tile_box(tile);
            [chest_c[0] - bw as f32 * 0.5, chest_c[1] - bh as f32 * 0.5]
        } else {
            part_origin_pivot(side_data, part).0
        };

        match spec {
            WarpSpec::Collapse(world_pt) => verts
                .iter()
                .enumerate()
                .map(|(vi, _)| {
                    let rest = inv_skin_point(world_pt, &weights[vi], tfs);
                    let desired_local = [rest[0] - src_orig[0], rest[1] - src_orig[1]];
                    round2_pt([
                        desired_local[0] - base_at_yaw[vi][0],
                        desired_local[1] - base_at_yaw[vi][1],
                    ])
                })
                .collect(),
            WarpSpec::Exact(target_part) => {
                let tgt = &legacy[target_part];
                let rp = rest_pivot_of(side_data, part);
                let shift = [
                    (tgt.orig[0] - tgt.rpiv[0]) - (src_orig[0] - rp[0]),
                    (tgt.orig[1] - tgt.rpiv[1]) - (src_orig[1] - rp[1]),
                ];
                verts
                    .iter()
                    .enumerate()
                    .map(|(vi, &v)| {
                        round2_pt([
                            v[0] + shift[0] - base_at_yaw[vi][0],
                            v[1] + shift[1] - base_at_yaw[vi][1],
                        ])
                    })
                    .collect()
            }
            WarpSpec::ExactWorld(target_part) => {
                let tgt = &legacy[target_part];
                let (st, ct) = tgt.wang.sin_cos();
                verts
                    .iter()
                    .enumerate()
                    .map(|(vi, &v)| {
                        let rx = tgt.orig[0] + v[0] - tgt.rpiv[0];
                        let ry = tgt.orig[1] + v[1] - tgt.rpiv[1];
                        let world = [
                            tgt.wpiv[0] + ct * rx - st * ry,
                            tgt.wpiv[1] + st * rx + ct * ry,
                        ];
                        let rest = inv_skin_point(world, &weights[vi], tfs);
                        let desired_local = [rest[0] - src_orig[0], rest[1] - src_orig[1]];
                        round2_pt([
                            desired_local[0] - base_at_yaw[vi][0],
                            desired_local[1] - base_at_yaw[vi][1],
                        ])
                    })
                    .collect()
            }
            WarpSpec::RigidFit {
                target,
                dst_align_deg,
                ground_flush,
            } => {
                let dst_rad = dst_align_deg.to_radians();
                let src_pts = collect_tile_pts(tile, 0.0);
                let src_prof = Profile::from_points(&src_pts);
                let dst_pts = collect_target_pts(&[&legacy[target]], None, None, dst_rad);
                let dst_prof = Profile::from_points(&dst_pts);
                let (mut sx0, mut sx1) = (f32::INFINITY, f32::NEG_INFINITY);
                for &[x, _] in &src_pts {
                    sx0 = sx0.min(x);
                    sx1 = sx1.max(x);
                }
                let (mut dx0, mut dx1) = (f32::INFINITY, f32::NEG_INFINITY);
                for &[x, _] in &dst_pts {
                    dx0 = dx0.min(x);
                    dx1 = dx1.max(x);
                }
                let sw = (sx1 - sx0).max(0.5);
                let sh = (src_prof.y1 - src_prof.y0).max(0.5);
                let dw = (dx1 - dx0).max(0.5);
                let dh = (dst_prof.y1 - dst_prof.y0).max(0.5);
                let scale = ((dw * dh) / (sw * sh)).sqrt().clamp(0.75, 1.25);
                let scx = 0.5 * (sx0 + sx1);
                let scy = 0.5 * (src_prof.y0 + src_prof.y1);
                let dcx = 0.5 * (dx0 + dx1);
                let dcy = if ground_flush && dst_align_deg.abs() < 1e-3 {
                    // Align paw sole flush to target bottom so grounded paws neither sink nor hover.
                    dst_prof.y1 - (src_prof.y1 - scy) * scale
                } else {
                    0.5 * (dst_prof.y0 + dst_prof.y1)
                };
                let (ds, dc) = dst_rad.sin_cos();

                verts
                    .iter()
                    .enumerate()
                    .map(|(vi, &v)| {
                        let ax = dcx + (v[0] - scx) * scale;
                        let ay = dcy + (v[1] - scy) * scale;
                        let world = [dc * ax - ds * ay, ds * ax + dc * ay];
                        let rest = inv_skin_point(world, &weights[vi], tfs);
                        let desired_local = [rest[0] - src_orig[0], rest[1] - src_orig[1]];
                        round2_pt([
                            desired_local[0] - base_at_yaw[vi][0],
                            desired_local[1] - base_at_yaw[vi][1],
                        ])
                    })
                    .collect()
            }
            WarpSpec::Fit {
                targets,
                x_clip,
                y_clip,
                src_align_deg,
                dst_align_deg,
                inset,
            } => {
                let src_rad = src_align_deg.to_radians();
                let dst_rad = dst_align_deg.to_radians();
                let src_pts = collect_tile_pts(tile, src_rad);
                let src_prof = Profile::from_points(&src_pts);
                let tgt_refs: Vec<&SolvedTarget> = targets.iter().map(|t| &legacy[*t]).collect();
                let dst_pts = collect_target_pts(&tgt_refs, x_clip, y_clip, dst_rad);
                let dst_prof = Profile::from_points(&dst_pts);

                let src_h = (src_prof.y1 - src_prof.y0).max(0.5);
                let dst_y0 = dst_prof.y0 + inset;
                let dst_y1 = (dst_prof.y1 - inset).max(dst_y0 + 0.5);
                let dst_h = dst_y1 - dst_y0;
                let (ss, sc) = (-src_rad).sin_cos();
                let (ds, dc) = dst_rad.sin_cos();

                verts
                    .iter()
                    .enumerate()
                    .map(|(vi, &v)| {
                        let sx = sc * v[0] - ss * v[1];
                        let sy = ss * v[0] + sc * v[1];
                        let vn_raw = (sy - src_prof.y0) / src_h;
                        // Keep outer 1-px transparent gutter margin proportional without distortion.
                        let ay = if vn_raw < 0.0 {
                            dst_y0 + (sy - src_prof.y0).clamp(-0.6, 0.0)
                        } else if vn_raw > 1.0 {
                            dst_y1 + (sy - src_prof.y1).clamp(0.0, 0.6)
                        } else {
                            dst_y0 + vn_raw * dst_h
                        };
                        let (sx0, sx1) = src_prof.span_at(vn_raw);
                        let sw_w = (sx1 - sx0).max(0.5);
                        let (mut tx0, mut tx1) = dst_prof.span_at(vn_raw);
                        if tx1 - tx0 > 2.0 * inset + 0.5 {
                            tx0 += inset;
                            tx1 -= inset;
                        }
                        let tw_w = (tx1 - tx0).max(0.5);
                        let un_raw = (sx - sx0) / sw_w;
                        let ax = if un_raw < 0.0 {
                            tx0 + (sx - sx0).clamp(-0.6, 0.0)
                        } else if un_raw > 1.0 {
                            tx1 + (sx - sx1).clamp(0.0, 0.6)
                        } else {
                            tx0 + un_raw * tw_w
                        };
                        let world = [dc * ax - ds * ay, ds * ax + dc * ay];
                        let rest = inv_skin_point(world, &weights[vi], tfs);
                        let desired_local = [rest[0] - src_orig[0], rest[1] - src_orig[1]];
                        round2_pt([
                            desired_local[0] - base_at_yaw[vi][0],
                            desired_local[1] - base_at_yaw[vi][1],
                        ])
                    })
                    .collect()
            }
            WarpSpec::FitStyled {
                targets,
                mirror_right,
                x_clip,
                y_clip,
                src_align_deg,
                dst_align_deg,
                inset,
                u_curve,
                v_curve,
            } => {
                let src_rad = src_align_deg.to_radians();
                let dst_rad = dst_align_deg.to_radians();
                let src_pts = collect_tile_pts(tile, src_rad);
                let src_prof = Profile::from_points(&src_pts);
                let tgt_map = if mirror_right { mirror_src } else { legacy };
                let tgt_refs: Vec<&SolvedTarget> = targets.iter().map(|t| &tgt_map[*t]).collect();
                let dst_pts =
                    collect_target_pts_x(&tgt_refs, mirror_right, x_clip, y_clip, dst_rad);
                let dst_prof = Profile::from_points(&dst_pts);

                let src_h = (src_prof.y1 - src_prof.y0).max(0.5);
                let dst_y0 = dst_prof.y0 + inset;
                let dst_y1 = (dst_prof.y1 - inset).max(dst_y0 + 0.5);
                let dst_h = dst_y1 - dst_y0;
                let (ss, sc) = (-src_rad).sin_cos();
                let (ds, dc) = dst_rad.sin_cos();

                let mut world_pts = Vec::with_capacity(verts.len());
                let mut inside_uv = Vec::with_capacity(verts.len());
                let out: Vec<[f32; 2]> = verts
                    .iter()
                    .enumerate()
                    .map(|(vi, &v)| {
                        let sx = sc * v[0] - ss * v[1];
                        let sy = ss * v[0] + sc * v[1];
                        let vn_raw = (sy - src_prof.y0) / src_h;
                        let vn = if vn_raw <= 0.0 || vn_raw >= 1.0 {
                            vn_raw
                        } else {
                            vn_raw + v_curve * vn_raw * (1.0 - vn_raw)
                        };
                        let ay = if vn_raw < 0.0 {
                            dst_y0 + (sy - src_prof.y0).clamp(-0.6, 0.0)
                        } else if vn_raw > 1.0 {
                            dst_y1 + (sy - src_prof.y1).clamp(0.0, 0.6)
                        } else {
                            dst_y0 + vn * dst_h
                        };
                        let (sx0, sx1) = src_prof.span_at(vn_raw);
                        let sw_w = (sx1 - sx0).max(0.5);
                        let (mut tx0, mut tx1) = dst_prof.span_at(vn);
                        if tx1 - tx0 > 2.0 * inset + 0.5 {
                            tx0 += inset;
                            tx1 -= inset;
                        }
                        let tw_w = (tx1 - tx0).max(0.5);
                        let un_raw = (sx - sx0) / sw_w;
                        let un = if un_raw <= 0.0 || un_raw >= 1.0 {
                            un_raw
                        } else {
                            un_raw + u_curve * un_raw * (1.0 - un_raw)
                        };
                        let ax = if un_raw < 0.0 {
                            tx0 + (sx - sx0).clamp(-0.6, 0.0)
                        } else if un_raw > 1.0 {
                            tx1 + (sx - sx1).clamp(0.0, 0.6)
                        } else {
                            tx0 + un * tw_w
                        };
                        let world = [dc * ax - ds * ay, ds * ax + dc * ay];
                        world_pts.push(world);
                        inside_uv.push(
                            (0.02..=0.98).contains(&un_raw) && (0.02..=0.98).contains(&vn_raw),
                        );
                        let rest = inv_skin_point(world, &weights[vi], tfs);
                        let desired_local = [rest[0] - src_orig[0], rest[1] - src_orig[1]];
                        round2_pt([
                            desired_local[0] - base_at_yaw[vi][0],
                            desired_local[1] - base_at_yaw[vi][1],
                        ])
                    })
                    .collect();
                let interior_tris: Vec<[u16; 3]> = mesh["triangles"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|t| {
                        [
                            t[0].as_u64().unwrap() as u16,
                            t[1].as_u64().unwrap() as u16,
                            t[2].as_u64().unwrap() as u16,
                        ]
                    })
                    .filter(|&[a, b, c]| {
                        inside_uv[a as usize] && inside_uv[b as usize] && inside_uv[c as usize]
                    })
                    .collect();
                let zeros = zero_offsets(verts.len());
                assert_positive_winding(
                    &format!("{id}:fit_styled"),
                    &world_pts,
                    &interior_tris,
                    &zeros,
                    &zeros,
                );
                out
            }
        }
    };

    let leg_r_crouch = solve_legacy_keyframe(art, "crouch", 420);
    let leg_l_crouch = solve_legacy_keyframe(left_art, "crouch", 420);
    let leg_r_bat = solve_legacy_keyframe(art, "bat", 230);
    let leg_l_bat = solve_legacy_keyframe(left_art, "bat", 230);
    let leg_r_hug = solve_legacy_keyframe(art, "hug", 1550);
    let leg_l_hug = solve_legacy_keyframe(left_art, "hug", 1550);

    let tfs_r_crouch = build_key_tfs("crouch", 1.0, art);
    let tfs_l_crouch = build_key_tfs("crouch", -1.0, left_art);
    let tfs_r_crouch_bilat = build_key_tfs("crouch", -1.0, art);
    let tfs_r_bat = build_key_tfs("bat", 1.0, art);
    let tfs_l_bat = build_key_tfs("bat", -1.0, left_art);
    let tfs_r_bat_bilat = build_key_tfs("bat", -1.0, art);
    let tfs_r_hug = build_key_tfs("hug", 1.0, art);
    let tfs_l_hug = build_key_tfs("hug", -1.0, left_art);
    let tfs_r_hug_bilat = build_key_tfs("hug", -1.0, art);

    let crouch_spec = |id: &str, s: f32| -> Option<WarpSpec<'static>> {
        let clip_x = |a: f32, b: f32| -> (f32, f32) {
            let (x0, x1) = (a * s, b * s);
            (x0.min(x1), x0.max(x1))
        };
        match id {
            "puppet:hips-r" => Some(WarpSpec::Fit {
                targets: &["hips"],
                x_clip: Some(clip_x(-30.0, 2.0)),
                y_clip: Some((-40.0, -0.35)),
                src_align_deg: 0.0,
                dst_align_deg: 0.0,
                inset: -0.25,
            }),
            // Mirror Right cat-coil so Left back arch stays smooth behind haunch without protruding
            // outside approved Left coil+haunch rump contour.
            "puppet:hips-l" => Some(WarpSpec::FitStyled {
                targets: &["hips"],
                mirror_right: true,
                x_clip: Some((-2.0, 22.5)),
                y_clip: Some((-40.0, -0.35)),
                src_align_deg: 0.0,
                dst_align_deg: 0.0,
                inset: -0.25,
                u_curve: 0.0,
                v_curve: 0.0,
            }),
            "puppet:chest-r" => Some(WarpSpec::Fit {
                targets: &["hips"],
                x_clip: Some(clip_x(-4.0, 22.0)),
                y_clip: Some((-40.0, -0.35)),
                src_align_deg: 0.0,
                dst_align_deg: 0.0,
                inset: -0.25,
            }),
            // Clip chest-l rear edge behind collar-l so its bright highlight does not clash with hips-l.
            "puppet:chest-l" => Some(WarpSpec::FitStyled {
                targets: &["hips"],
                mirror_right: true,
                x_clip: Some((-22.0, 1.0)),
                y_clip: Some((-40.0, -0.35)),
                src_align_deg: 0.0,
                dst_align_deg: 0.0,
                inset: -0.25,
                u_curve: 0.0,
                v_curve: 0.0,
            }),
            "puppet:bib" => Some(WarpSpec::Collapse([5.0 * s, -14.5])),
            "puppet:haunch-r" => Some(WarpSpec::Fit {
                targets: &["hind-near-thigh"],
                x_clip: None,
                y_clip: Some((-40.0, -0.35)),
                src_align_deg: 0.0,
                dst_align_deg: 0.0,
                inset: -0.25,
            }),
            // Smooth monotonic curve expands cat-left-haunch's rounded lit dome and stripes across the
            // crouched thigh instead of inflating its flat rear-bottom shadow bevel.
            "puppet:haunch-l" => Some(WarpSpec::FitStyled {
                targets: &["hind-near-thigh"],
                mirror_right: false,
                x_clip: None,
                y_clip: Some((-40.0, -0.35)),
                src_align_deg: 0.0,
                dst_align_deg: -12.0,
                inset: -0.25,
                u_curve: 0.52,
                v_curve: 0.35,
            }),
            "puppet:hind-near-thigh-r" | "puppet:hind-near-thigh-l" => {
                Some(WarpSpec::Collapse([-17.0 * s, -14.0]))
            }
            "puppet:hind-near-shin" if s < 0.0 => Some(WarpSpec::FitStyled {
                targets: &["hind-near-shin"],
                mirror_right: true,
                x_clip: None,
                y_clip: Some((-40.0, -1.10)),
                src_align_deg: 0.0,
                dst_align_deg: 65.0,
                inset: 0.0,
                u_curve: 0.0,
                v_curve: 0.0,
            }),
            "puppet:hind-near-shin" => Some(WarpSpec::Fit {
                targets: &["hind-near-shin"],
                x_clip: None,
                y_clip: Some((-40.0, -1.10)),
                src_align_deg: 0.0,
                dst_align_deg: -65.0 * s,
                inset: 0.0,
            }),
            "puppet:hind-near-paw" => Some(WarpSpec::RigidFit {
                target: "hind-near-paw",
                dst_align_deg: 0.0,
                ground_flush: true,
            }),
            "puppet:hind-far-thigh-r"
            | "puppet:hind-far-thigh-l"
            | "puppet:hind-far-shin"
            | "puppet:hind-far-paw" => Some(WarpSpec::Collapse([-12.0 * s, -14.0])),
            "puppet:fore-near-upper" if s < 0.0 => Some(WarpSpec::FitStyled {
                targets: &["fore-near-upper"],
                mirror_right: true,
                x_clip: None,
                y_clip: Some((-40.0, -0.35)),
                src_align_deg: 0.0,
                dst_align_deg: 35.0,
                inset: -0.25,
                u_curve: 0.45,
                v_curve: 0.0,
            }),
            "puppet:fore-near-upper" => Some(WarpSpec::Fit {
                targets: &["fore-near-upper"],
                x_clip: None,
                y_clip: Some((-40.0, -0.35)),
                src_align_deg: 0.0,
                dst_align_deg: -35.0 * s,
                inset: -0.25,
            }),
            "puppet:fore-near-fore" if s < 0.0 => Some(WarpSpec::FitStyled {
                targets: &["fore-near-fore"],
                mirror_right: true,
                x_clip: None,
                y_clip: Some((-40.0, -0.35)),
                src_align_deg: 0.0,
                dst_align_deg: 85.0,
                inset: -0.25,
                u_curve: 0.0,
                v_curve: 0.0,
            }),
            "puppet:fore-near-fore" => Some(WarpSpec::Fit {
                targets: &["fore-near-fore"],
                x_clip: None,
                y_clip: Some((-40.0, -0.35)),
                src_align_deg: 0.0,
                dst_align_deg: -85.0 * s,
                inset: -0.25,
            }),
            "puppet:fore-near-paw" => Some(WarpSpec::RigidFit {
                target: "fore-near-paw",
                dst_align_deg: 0.0,
                ground_flush: true,
            }),
            "puppet:fore-far-upper" if s < 0.0 => Some(WarpSpec::FitStyled {
                targets: &["fore-far-upper"],
                mirror_right: true,
                x_clip: None,
                y_clip: Some((-40.0, -0.35)),
                src_align_deg: 0.0,
                dst_align_deg: 58.0,
                inset: -0.25,
                u_curve: 0.0,
                v_curve: 0.0,
            }),
            "puppet:fore-far-upper" => Some(WarpSpec::Fit {
                targets: &["fore-far-upper"],
                x_clip: None,
                y_clip: Some((-40.0, -0.35)),
                src_align_deg: 0.0,
                dst_align_deg: -58.0 * s,
                inset: -0.25,
            }),
            "puppet:fore-far-fore" => Some(WarpSpec::Collapse([16.0 * s, -5.5])),
            "puppet:fore-far-paw" => Some(WarpSpec::RigidFit {
                target: "fore-far-paw",
                dst_align_deg: 0.0,
                ground_flush: true,
            }),
            "puppet:neck-r" => Some(WarpSpec::Fit {
                targets: &["chest"],
                x_clip: None,
                y_clip: None,
                src_align_deg: 0.0,
                dst_align_deg: 0.0,
                inset: -0.20,
            }),
            // Tuck dark neck-l behind collar-l so no dark wedge leaks onto the upper back.
            "puppet:neck-l" => Some(WarpSpec::Fit {
                targets: &["chest"],
                x_clip: None,
                y_clip: None,
                src_align_deg: 0.0,
                dst_align_deg: 0.0,
                inset: 0.80,
            }),
            "puppet:collar-r" | "puppet:collar-l" => Some(WarpSpec::Fit {
                targets: &["collar"],
                x_clip: None,
                y_clip: None,
                src_align_deg: -45.0 * s,
                dst_align_deg: -45.0 * s,
                inset: -0.20,
            }),
            "puppet:tail-1-r" => Some(WarpSpec::Fit {
                targets: &["tail-1"],
                x_clip: None,
                y_clip: None,
                src_align_deg: 45.0,
                dst_align_deg: 45.0,
                inset: -0.25,
            }),
            // Left coil already uses cat-left-tail-1/2/3 rotated +19/+24/+4 deg; map rigidly so
            // segments keep full thickness with zero dark root seam or mid-tail shear.
            "puppet:tail-1-l" => Some(WarpSpec::ExactWorld("tail-1")),
            "puppet:tail-2-r" => Some(WarpSpec::Fit {
                targets: &["tail-2"],
                x_clip: None,
                y_clip: None,
                src_align_deg: 25.0,
                dst_align_deg: 25.0,
                inset: -0.25,
            }),
            "puppet:tail-2-l" => Some(WarpSpec::ExactWorld("tail-2")),
            "puppet:tail-3-r" => Some(WarpSpec::Fit {
                targets: &["tail-3"],
                x_clip: None,
                y_clip: None,
                src_align_deg: 10.0,
                dst_align_deg: 10.0,
                inset: -0.25,
            }),
            "puppet:tail-3-l" => Some(WarpSpec::ExactWorld("tail-3")),
            _ => None,
        }
    };

    let bat_spec = |id: &str, s: f32| -> Option<WarpSpec<'static>> {
        let clip_x = |a: f32, b: f32| -> (f32, f32) {
            let (x0, x1) = (a * s, b * s);
            (x0.min(x1), x0.max(x1))
        };
        match id {
            "puppet:hips-r" | "puppet:hips-l" => Some(WarpSpec::Fit {
                targets: &["hips"],
                x_clip: None,
                y_clip: None,
                src_align_deg: 0.0,
                dst_align_deg: 0.0,
                inset: 0.0,
            }),
            "puppet:chest-r" | "puppet:chest-l" => Some(WarpSpec::Fit {
                targets: &["hips"],
                x_clip: Some(clip_x(-8.0, 12.0)),
                y_clip: None,
                src_align_deg: 0.0,
                dst_align_deg: 0.0,
                inset: 0.8,
            }),
            "puppet:bib" => Some(WarpSpec::Fit {
                targets: &["hips"],
                x_clip: Some(clip_x(-4.0, 12.0)),
                y_clip: Some((-22.0, -5.0)),
                src_align_deg: 0.0,
                dst_align_deg: 0.0,
                inset: 0.8,
            }),
            "puppet:haunch-r" => Some(WarpSpec::Fit {
                targets: &["hind-near-thigh"],
                x_clip: None,
                y_clip: None,
                src_align_deg: 0.0,
                dst_align_deg: 0.0,
                inset: 0.0,
            }),
            "puppet:haunch-l" => Some(WarpSpec::FitStyled {
                targets: &["hind-near-thigh"],
                mirror_right: false,
                x_clip: None,
                y_clip: None,
                src_align_deg: 0.0,
                dst_align_deg: -6.0,
                inset: -0.15,
                u_curve: 0.52,
                v_curve: 0.35,
            }),
            "puppet:hind-near-thigh-r" | "puppet:hind-near-thigh-l" => {
                Some(WarpSpec::Collapse([-15.0 * s, -12.0]))
            }
            "puppet:hind-near-shin" => Some(WarpSpec::Fit {
                targets: &["hind-near-shin"],
                x_clip: None,
                y_clip: None,
                src_align_deg: 0.0,
                dst_align_deg: -75.0 * s,
                inset: 0.0,
            }),
            "puppet:hind-far-thigh-r"
            | "puppet:hind-far-thigh-l"
            | "puppet:hind-far-shin"
            | "puppet:hind-far-paw" => Some(WarpSpec::Collapse([-10.0 * s, -14.0])),
            "puppet:fore-near-upper" if s < 0.0 => Some(WarpSpec::FitStyled {
                targets: &["fore-near-upper"],
                mirror_right: true,
                x_clip: None,
                y_clip: None,
                src_align_deg: 0.0,
                dst_align_deg: 42.0,
                inset: -0.15,
                u_curve: 0.15,
                v_curve: 0.0,
            }),
            "puppet:fore-near-upper" => Some(WarpSpec::Fit {
                targets: &["fore-near-upper"],
                x_clip: None,
                y_clip: None,
                src_align_deg: 0.0,
                dst_align_deg: -42.0 * s,
                inset: 0.0,
            }),
            "puppet:fore-near-fore" => Some(WarpSpec::Fit {
                targets: &["fore-near-fore"],
                x_clip: None,
                y_clip: None,
                src_align_deg: 0.0,
                dst_align_deg: -86.0 * s,
                inset: 0.0,
            }),
            "puppet:fore-near-paw" => Some(WarpSpec::RigidFit {
                target: "fore-near-paw",
                dst_align_deg: 18.0 * s,
                ground_flush: false,
            }),
            "puppet:fore-far-upper" => Some(WarpSpec::Fit {
                targets: &["fore-far-upper"],
                x_clip: None,
                y_clip: None,
                src_align_deg: 0.0,
                dst_align_deg: 0.0,
                inset: 0.0,
            }),
            "puppet:fore-far-fore" => Some(WarpSpec::Collapse([1.8 * s, -8.0])),
            "puppet:neck-r" | "puppet:neck-l" => Some(WarpSpec::Fit {
                targets: &["neck"],
                x_clip: None,
                y_clip: None,
                src_align_deg: 0.0,
                dst_align_deg: 0.0,
                inset: 0.0,
            }),
            "puppet:collar-r" | "puppet:collar-l" => Some(WarpSpec::Fit {
                targets: &["collar"],
                x_clip: None,
                y_clip: None,
                src_align_deg: 90.0 * s,
                dst_align_deg: 90.0 * s,
                inset: 0.0,
            }),
            "puppet:tail-1-r" | "puppet:tail-1-l" => Some(WarpSpec::Fit {
                targets: &["tail-1"],
                x_clip: None,
                y_clip: None,
                src_align_deg: 90.0 * s,
                dst_align_deg: (90.0 + 21.0) * s,
                inset: 0.0,
            }),
            "puppet:tail-2-r" | "puppet:tail-2-l" => Some(WarpSpec::Fit {
                targets: &["tail-2"],
                x_clip: None,
                y_clip: None,
                src_align_deg: 0.0,
                dst_align_deg: 21.0 * s,
                inset: 0.0,
            }),
            "puppet:tail-3-r" | "puppet:tail-3-l" => Some(WarpSpec::Fit {
                targets: &["tail-3"],
                x_clip: None,
                y_clip: None,
                src_align_deg: 0.0,
                dst_align_deg: 21.0 * s,
                inset: 0.0,
            }),
            _ => None,
        }
    };

    let hug_spec = |id: &str, s: f32| -> Option<WarpSpec<'static>> {
        match id {
            // Collapse standing/profile layers cleanly inside the supine cradle silhouette
            // (dedicated `puppet:hug-*` layers carry the approved supine back, belly, cradle
            // hollow, curled limbs, and pink paw pads). Keep `cat-bell` at its exact cradle offset.
            "puppet:hips-r" | "puppet:hips-l" => Some(WarpSpec::Collapse([-6.0 * s, -14.0])),
            "puppet:chest-r" | "puppet:chest-l" => Some(WarpSpec::Collapse([4.0 * s, -15.0])),
            "puppet:bib" => Some(WarpSpec::Collapse([2.0 * s, -15.0])),
            "puppet:haunch-r" | "puppet:haunch-l" => Some(WarpSpec::Collapse([-18.0 * s, -14.0])),
            "puppet:hind-near-thigh-r" | "puppet:hind-near-thigh-l" => {
                Some(WarpSpec::Collapse([-18.0 * s, -15.0]))
            }
            "puppet:hind-near-shin" => Some(WarpSpec::Collapse([-16.0 * s, -16.0])),
            "puppet:hind-near-paw" => Some(WarpSpec::Collapse([-14.0 * s, -18.0])),
            "puppet:hind-far-thigh-r" | "puppet:hind-far-thigh-l" => {
                Some(WarpSpec::Collapse([-20.0 * s, -19.0]))
            }
            "puppet:hind-far-shin" => Some(WarpSpec::Collapse([-18.0 * s, -24.0])),
            "puppet:hind-far-paw" => Some(WarpSpec::Collapse([-15.0 * s, -29.0])),
            "puppet:fore-near-upper" => Some(WarpSpec::Collapse([6.0 * s, -14.0])),
            "puppet:fore-near-fore" => Some(WarpSpec::Collapse([4.0 * s, -15.0])),
            "puppet:fore-near-paw" => Some(WarpSpec::Collapse([0.0, -17.0])),
            "puppet:fore-far-upper" => Some(WarpSpec::Collapse([6.0 * s, -20.0])),
            "puppet:fore-far-fore" => Some(WarpSpec::Collapse([3.0 * s, -25.0])),
            "puppet:fore-far-paw" => Some(WarpSpec::Collapse([-0.5 * s, -30.0])),
            "puppet:neck-r" | "puppet:neck-l" => Some(WarpSpec::Collapse([12.0 * s, -13.0])),
            "puppet:collar-r" | "puppet:collar-l" => Some(WarpSpec::Collapse([12.0 * s, -13.0])),
            "puppet:bell" => Some(WarpSpec::Exact("bell")),
            "puppet:tail-1-r" | "puppet:tail-1-l" => Some(WarpSpec::Collapse([-26.0 * s, -12.0])),
            "puppet:tail-2-r" | "puppet:tail-2-l" => Some(WarpSpec::Collapse([-24.0 * s, -10.0])),
            "puppet:tail-3-r" | "puppet:tail-3-l" => Some(WarpSpec::Collapse([-20.0 * s, -9.0])),
            _ => None,
        }
    };

    for mesh in meshes.iter_mut() {
        let Some(id) = mesh.get("id").and_then(Value::as_str).map(str::to_owned) else {
            continue;
        };
        if !id.starts_with("puppet:") {
            continue;
        }
        let n = mesh["vertices"].as_array().unwrap().len();
        let is_right = id.ends_with("-r");
        let is_left = id.ends_with("-l");

        let mut new_tracks = Vec::new();
        for (param_name, spec_fn, leg_r, leg_l, tfs_r, tfs_l, tfs_l_bilat) in [
            (
                "crouch",
                &crouch_spec as &dyn Fn(&str, f32) -> Option<WarpSpec<'static>>,
                &leg_r_crouch,
                &leg_l_crouch,
                &tfs_r_crouch,
                &tfs_l_crouch,
                &tfs_r_crouch_bilat,
            ),
            (
                "bat",
                &bat_spec as &dyn Fn(&str, f32) -> Option<WarpSpec<'static>>,
                &leg_r_bat,
                &leg_l_bat,
                &tfs_r_bat,
                &tfs_l_bat,
                &tfs_r_bat_bilat,
            ),
            (
                "hug",
                &hug_spec as &dyn Fn(&str, f32) -> Option<WarpSpec<'static>>,
                &leg_r_hug,
                &leg_l_hug,
                &tfs_r_hug,
                &tfs_l_hug,
                &tfs_r_hug_bilat,
            ),
        ] {
            let both_hug = param_name == "hug"
                && matches!(
                    id.as_str(),
                    "puppet:neck-r" | "puppet:neck-l" | "puppet:collar-r" | "puppet:collar-l"
                );
            if both_hug {
                let side_data = if is_left { left_art } else { art };
                let tfs_r_left_data = build_key_tfs("hug", 1.0, left_art);
                let (tfs_neg, tfs_pos) = if is_left {
                    (tfs_l, &tfs_r_left_data)
                } else {
                    (tfs_l_bilat, tfs_r)
                };
                if let (Some(sp_l), Some(sp_r)) = (spec_fn(&id, -1.0), spec_fn(&id, 1.0)) {
                    let neg =
                        solve_pose_offsets(mesh, side_data, -45.0, tfs_neg, leg_l, leg_r, sp_l);
                    let pos =
                        solve_pose_offsets(mesh, side_data, 45.0, tfs_pos, leg_r, leg_r, sp_r);
                    new_tracks.push(shape_track(
                        param_name,
                        vec![(-1.0, neg), (0.0, zero_offsets(n)), (1.0, pos)],
                    ));
                }
            } else if is_right {
                if let Some(sp) = spec_fn(&id, 1.0) {
                    let pos = solve_pose_offsets(mesh, art, 45.0, tfs_r, leg_r, leg_r, sp);
                    new_tracks.push(shape_track(
                        param_name,
                        vec![(0.0, zero_offsets(n)), (1.0, pos)],
                    ));
                }
            } else if is_left {
                if let Some(sp) = spec_fn(&id, -1.0) {
                    let neg = solve_pose_offsets(mesh, left_art, -45.0, tfs_l, leg_l, leg_r, sp);
                    new_tracks.push(shape_track(
                        param_name,
                        vec![(-1.0, neg), (0.0, zero_offsets(n))],
                    ));
                }
            } else if let (Some(sp_l), Some(sp_r)) = (spec_fn(&id, -1.0), spec_fn(&id, 1.0)) {
                let neg = solve_pose_offsets(mesh, art, -45.0, tfs_l_bilat, leg_l, leg_r, sp_l);
                let pos = solve_pose_offsets(mesh, art, 45.0, tfs_r, leg_r, leg_r, sp_r);
                new_tracks.push(shape_track(
                    param_name,
                    vec![(-1.0, neg), (0.0, zero_offsets(n)), (1.0, pos)],
                ));
            }
        }

        if !new_tracks.is_empty() {
            let obj = mesh.as_object_mut().unwrap();
            let entry = obj
                .entry("shapeKeys")
                .or_insert_with(|| Value::Array(Vec::new()));
            entry.as_array_mut().unwrap().extend(new_tracks);
        }
    }
}

fn eval_shape_track(mesh: &Value, param: &str, value: f32, n_verts: usize) -> Vec<[f32; 2]> {
    let Some(tracks) = mesh.get("shapeKeys").and_then(Value::as_array) else {
        return zero_offsets(n_verts);
    };
    let Some(track) = tracks.iter().find(|t| t["param"].as_str() == Some(param)) else {
        return zero_offsets(n_verts);
    };
    let keys: Vec<(f32, Vec<[f32; 2]>)> = track["keys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| {
            let at = num(&k["at"]);
            let offs = k["offsets"]
                .as_array()
                .unwrap()
                .iter()
                .map(|o| [num(&o[0]), num(&o[1])])
                .collect();
            (at, offs)
        })
        .collect();
    if keys.is_empty() {
        return zero_offsets(n_verts);
    }
    if keys.len() == 1 || value <= keys[0].0 {
        return keys[0].1.clone();
    }
    let last = keys.len() - 1;
    if value >= keys[last].0 {
        return keys[last].1.clone();
    }
    let mut seg = 0;
    while seg + 1 < last && value > keys[seg + 1].0 {
        seg += 1;
    }
    let h = keys[seg + 1].0 - keys[seg].0;
    if h <= 1e-6 {
        return keys[seg].1.clone();
    }
    let t = ((value - keys[seg].0) / h).clamp(0.0, 1.0);
    let t2 = t * t;
    let t3 = t2 * t;
    let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
    let h10 = t3 - 2.0 * t2 + t;
    let h01 = -2.0 * t3 + 3.0 * t2;
    let h11 = t3 - t2;
    let slope = |d_prev: f32, d_next: f32, central: f32| -> f32 {
        if d_prev * d_next <= 0.0 {
            return 0.0;
        }
        let limit = 3.0 * d_prev.abs().min(d_next.abs());
        central.clamp(-limit, limit)
    };
    (0..n_verts)
        .map(|vi| {
            let y0 = keys[seg].1[vi];
            let y1 = keys[seg + 1].1[vi];
            let mut out = [0.0f32; 2];
            for axis in 0..2 {
                let d = (y1[axis] - y0[axis]) / h;
                let m0 = if seg == 0 {
                    0.5 * d
                } else {
                    let prev = keys[seg - 1].1[vi][axis];
                    let d_prev = (y0[axis] - prev) / (keys[seg].0 - keys[seg - 1].0);
                    slope(
                        d_prev,
                        d,
                        (y1[axis] - prev) / (keys[seg + 1].0 - keys[seg - 1].0),
                    )
                };
                let m1 = if seg + 1 == last {
                    0.5 * d
                } else {
                    let next = keys[seg + 2].1[vi][axis];
                    let d_next = (next - y1[axis]) / (keys[seg + 2].0 - keys[seg + 1].0);
                    slope(
                        d,
                        d_next,
                        (next - y0[axis]) / (keys[seg + 2].0 - keys[seg].0),
                    )
                };
                out[axis] = h00 * y0[axis] + h10 * h * m0 + h01 * y1[axis] + h11 * h * m1;
            }
            out
        })
        .collect()
}

fn push_track(mesh: &mut Value, param: &str, keys: Vec<(f32, Vec<[f32; 2]>)>) {
    let obj = mesh.as_object_mut().unwrap();
    let arr = obj
        .entry("shapeKeys")
        .or_insert_with(|| Value::Array(Vec::new()))
        .as_array_mut()
        .unwrap();
    arr.push(shape_track(param, keys));
}

/// Appends `"front"` (SitFront / seated Turn midpoint) and `"carry"` (Carried / Dangle)
/// shape keys onto the unified body puppet meshes without modifying `emit_unified_body_puppet`.
fn append_seated_held_shape_keys(
    art: &Value,
    left_art: &Value,
    tile_geom: &BTreeMap<String, TileGeom>,
    meshes: &mut [Value],
) {
    const GUTTER: f32 = 0.55;
    let box_wh = |tile: &str| -> [f32; 2] {
        let b = art["atlas"]["boxes"][tile].as_array().unwrap();
        [num(&b[2]), num(&b[3])]
    };
    let find_idx = |meshes: &[Value], id: &str| -> usize {
        meshes
            .iter()
            .position(|m| m.get("id").and_then(Value::as_str) == Some(id))
            .unwrap_or_else(|| panic!("missing mesh {id}"))
    };
    let add_radial_track = |meshes: &mut [Value],
                            id: &str,
                            param: &str,
                            ref_yaw: f32,
                            center_tile: [f32; 2],
                            tgt_c_rel: [f32; 2],
                            tgt_rel: &[[f32; 2]],
                            pre_rot_deg: f32| {
        let idx = find_idx(meshes, id);
        let tile = meshes[idx]["tile"].as_str().unwrap().to_owned();
        let (verts, tris, boundary) = &tile_geom[&tile];
        let base_off = eval_shape_track(&meshes[idx], "yaw", ref_yaw, verts.len());
        let tgt_c = [center_tile[0] + tgt_c_rel[0], center_tile[1] + tgt_c_rel[1]];
        let tgt_poly = inflate_poly(
            &shift_poly(tgt_rel, center_tile[0], center_tile[1]),
            tgt_c,
            GUTTER,
        );
        let src_c = poly_centroid(boundary);
        let key_1 = sit_offsets_from(verts, &base_off, |v| {
            radial_warp_pt(
                v,
                src_c,
                boundary,
                tgt_c,
                &tgt_poly,
                pre_rot_deg.to_radians(),
            )
        });
        assert_positive_winding(&format!("{id}:{param}"), verts, tris, &base_off, &key_1);
        push_track(
            &mut meshes[idx],
            param,
            vec![(0.0, zero_offsets(verts.len())), (1.0, key_1)],
        );
    };
    let add_box_tuck = |meshes: &mut [Value],
                        id: &str,
                        param: &str,
                        ref_yaw: f32,
                        x0: f32,
                        x1: f32,
                        y0: f32,
                        y1: f32| {
        let idx = find_idx(meshes, id);
        let tile = meshes[idx]["tile"].as_str().unwrap().to_owned();
        let (verts, tris, _) = &tile_geom[&tile];
        let [w, h] = box_wh(&tile);
        let base_off = eval_shape_track(&meshes[idx], "yaw", ref_yaw, verts.len());
        let key_1 = sit_offsets_from(verts, &base_off, |[vx, vy]| {
            let u = (vx / w).clamp(0.0, 1.0);
            let v = (vy / h).clamp(0.0, 1.0);
            [x0 + u * (x1 - x0), y0 + v * (y1 - y0)]
        });
        assert_positive_winding(&format!("{id}:{param}"), verts, tris, &base_off, &key_1);
        push_track(
            &mut meshes[idx],
            param,
            vec![(0.0, zero_offsets(verts.len())), (1.0, key_1)],
        );
    };

    // === 1. FRONT SEATED SHAPE KEYS (`Param::Front`, evaluated at yaw = 0 deg) ===
    // Approved cat-front-hips split into overlapping left (hips-r) and right (hips-l) halves
    // relative to wp[HIPS] = [0.0, -14.5] (SVG [48, 37.5]).
    let front_hips_l_half: &[[f32; 2]] = &[
        [-15.5, 6.5],
        [-14.0, 1.5],
        [-10.0, -3.5],
        [-8.0, -10.5],
        [0.0, -13.5],
        [1.0, -13.1],
        [1.0, 12.5],
        [-9.0, 12.5],
        [-12.5, 9.5],
        [-14.5, 7.5],
    ];
    let front_hips_r_half = mirror_poly_x(front_hips_l_half, 0.0);
    let [hrw, hrh] = box_wh("cat-hips");
    let [hlw, hlh] = box_wh("cat-left-hips");
    add_radial_track(
        meshes,
        "puppet:hips-r",
        "front",
        0.0,
        [hrw * 0.5, hrh * 0.5],
        [-6.5, 0.0],
        front_hips_l_half,
        0.0,
    );
    add_radial_track(
        meshes,
        "puppet:hips-l",
        "front",
        0.0,
        [hlw * 0.5, hlh * 0.5],
        [6.5, 0.0],
        &front_hips_r_half,
        0.0,
    );

    // Approved cat-front-bib relative to wp[CHEST] = [0.0, -15.0] (SVG [48, 37]).
    let front_bib: &[[f32; 2]] = &[
        [-9.0, -4.0],
        [0.0, -9.0],
        [9.0, -4.0],
        [7.0, 1.0],
        [5.0, 3.0],
        [6.0, 4.0],
        [3.0, 7.0],
        [0.0, 9.0],
        [-4.0, 6.0],
        [-6.0, 3.0],
        [-5.0, 2.0],
    ];
    let [bw, bh] = box_wh("cat-sit-chest");
    add_radial_track(
        meshes,
        "puppet:bib",
        "front",
        0.0,
        [bw * 0.5, bh * 0.5],
        [0.0, 0.0],
        front_bib,
        0.0,
    );

    // Tuck chest flanks neatly inside bib; tuck haunch and hind-near-thigh inside outer cheeks.
    let [crw, crh] = box_wh("cat-chest");
    let [clw, clh] = box_wh("cat-left-chest");
    add_box_tuck(
        meshes,
        "puppet:chest-r",
        "front",
        0.0,
        crw * 0.5 - 5.5,
        crw * 0.5 + 0.5,
        crh * 0.5 - 5.0,
        crh * 0.5 + 4.0,
    );
    add_box_tuck(
        meshes,
        "puppet:chest-l",
        "front",
        0.0,
        clw * 0.5 - 0.5,
        clw * 0.5 + 5.5,
        clh * 0.5 - 5.0,
        clh * 0.5 + 4.0,
    );
    let [haw, hah] = box_wh("cat-haunch");
    add_box_tuck(
        meshes,
        "puppet:haunch-r",
        "front",
        0.0,
        haw * 0.5 - 0.02,
        haw * 0.5 + 0.02,
        hah * 0.5 - 0.02,
        hah * 0.5 + 0.02,
    );
    add_box_tuck(
        meshes,
        "puppet:haunch-l",
        "front",
        0.0,
        haw * 0.5 - 0.02,
        haw * 0.5 + 0.02,
        hah * 0.5 - 0.02,
        hah * 0.5 + 0.02,
    );
    for (id, data) in [
        ("puppet:hind-near-thigh-r", art),
        ("puppet:hind-near-thigh-l", left_art),
    ] {
        let (orig, piv) = part_origin_pivot(data, "hind-near-thigh");
        let (px, py) = (piv[0] - orig[0], piv[1] - orig[1]);
        add_box_tuck(
            meshes,
            id,
            "front",
            0.0,
            px - 0.02,
            px + 0.02,
            py - 0.02,
            py + 0.02,
        );
    }
    for (id, data) in [
        ("puppet:hind-far-thigh-r", art),
        ("puppet:hind-far-thigh-l", left_art),
    ] {
        let (orig, piv) = part_origin_pivot(data, "hind-far-thigh");
        let (px, py) = (piv[0] - orig[0], piv[1] - orig[1]);
        add_box_tuck(
            meshes,
            id,
            "front",
            0.0,
            px - 0.5,
            px + 0.5,
            py - 0.5,
            py + 0.5,
        );
    }

    // Approved cat-front-neck & cat-front-collar split cleanly into left (-r) and right (-l) halves.
    // Tuck outer and lower neck edges inside collar so neck-l never peeks beside collar-l in Carried.
    let front_neck_l: &[[f32; 2]] = &[
        [-9.0, -1.0],
        [0.0, -2.6],
        [1.0, -2.4],
        [1.0, 3.6],
        [0.0, 3.7],
        [-7.6, 2.1],
    ];
    let front_neck_r = mirror_poly_x(front_neck_l, 0.0);
    let carry_neck_l: &[[f32; 2]] = &[
        [-8.4, -0.6],
        [0.0, -1.8],
        [0.8, -1.6],
        [0.8, 2.0],
        [0.0, 2.2],
        [-7.2, 1.2],
    ];
    let carry_neck_r = mirror_poly_x(carry_neck_l, 0.0);
    let front_collar_l: &[[f32; 2]] = &[
        [-10.5, -0.8],
        [-9.0, -2.6],
        [0.0, -1.2],
        [1.0, -1.4],
        [1.0, 4.5],
        [0.0, 4.7],
        [-9.0, 2.9],
    ];
    let front_collar_r = mirror_poly_x(front_collar_l, 0.0);
    let [nrw, nrh] = box_wh("cat-neck");
    let [nlw, nlh] = box_wh("cat-left-neck");
    let [colrw, colrh] = box_wh("cat-collar");
    let [collw, collh] = box_wh("cat-left-collar");
    for (param, nl_poly, nr_poly) in [
        ("front", front_neck_l, front_neck_r.as_slice()),
        ("carry", carry_neck_l, carry_neck_r.as_slice()),
    ] {
        add_radial_track(
            meshes,
            "puppet:neck-r",
            param,
            0.0,
            [nrw * 0.5, nrh * 0.5],
            [-4.5, 0.0],
            nl_poly,
            -42.0,
        );
        add_radial_track(
            meshes,
            "puppet:neck-l",
            param,
            0.0,
            [nlw * 0.5, nlh * 0.5],
            [4.5, 0.0],
            nr_poly,
            42.0,
        );
        add_radial_track(
            meshes,
            "puppet:collar-r",
            param,
            0.0,
            [colrw * 0.5, colrh * 0.5],
            [-4.5, 0.2],
            front_collar_l,
            -42.0,
        );
        add_radial_track(
            meshes,
            "puppet:collar-l",
            param,
            0.0,
            [collw * 0.5, collh * 0.5],
            [4.5, 0.2],
            &front_collar_r,
            42.0,
        );
    }

    // Re-open tucked far hind paw at `front = 1` (overcoming `sit = 1`'s collapse to 0)
    // scaled 0.95 x 0.80 matching the approved hind paw tucked under cat-front-hips.
    {
        let idx = find_idx(meshes, "puppet:hind-far-paw");
        let tile = meshes[idx]["tile"].as_str().unwrap().to_owned();
        let (verts, tris, _) = &tile_geom[&tile];
        let [w, _] = box_wh(&tile);
        let (orig_r, piv_r) = part_origin_pivot(art, "hind-far-paw");
        let (px, py) = (w * 0.5, piv_r[1] - orig_r[1]);
        let yaw_0 = eval_shape_track(&meshes[idx], "yaw", 0.0, verts.len());
        let sit_1 = eval_shape_track(&meshes[idx], "sit", 1.0, verts.len());
        let base_off: Vec<[f32; 2]> = yaw_0
            .iter()
            .zip(&sit_1)
            .map(|(a, b)| [a[0] + b[0], a[1] + b[1]])
            .collect();
        let front_1 = sit_offsets_from(verts, &base_off, |[vx, vy]| {
            [px + (vx - px) * 0.88, py + (vy - py) * 0.78]
        });
        assert_positive_winding(
            "puppet:hind-far-paw:front",
            verts,
            tris,
            &base_off,
            &front_1,
        );
        push_track(
            &mut meshes[idx],
            "front",
            vec![(0.0, zero_offsets(verts.len())), (1.0, front_1)],
        );
    }

    // === 2. CARRIED / DANGLE SHAPE KEYS (`Param::Carry`) ===
    // Evaluated at chest_yaw = 0, hips_yaw = +30, tail_yaw = +45, sit = 0, front = 0.
    // Approved cat-lift-body relative to wp[HIPS] = [-2.0, -23.0] (SVG [46, 29]).
    let lift_body: &[[f32; 2]] = &[
        [-13.0, 3.0],
        [-6.0, -8.0],
        [8.0, -11.0],
        [13.0, -5.0],
        [8.0, 1.0],
        [7.0, 6.0],
        [3.0, 10.0],
        [-3.0, 11.0],
        [-9.0, 9.0],
        [-13.0, 7.0],
    ];
    add_radial_track(
        meshes,
        "puppet:hips-r",
        "carry",
        30.0,
        [hrw * 0.5, hrh * 0.5],
        [-1.0, 0.0],
        lift_body,
        0.0,
    );

    // Approved cat-lift-chest relative to wp[CHEST] = [-1.5, -22.0] (SVG [46.5, 30]).
    let lift_chest: &[[f32; 2]] = &[
        [-6.5, -5.0],
        [3.5, -9.0],
        [9.5, -6.0],
        [5.5, 0.0],
        [5.0, 4.0],
        [2.5, 7.0],
        [-1.5, 9.0],
        [-5.5, 8.0],
        [-9.5, 5.0],
    ];
    add_radial_track(
        meshes,
        "puppet:bib",
        "carry",
        0.0,
        [bw * 0.5, bh * 0.5],
        [0.0, 0.5],
        lift_chest,
        0.0,
    );

    // Tuck chest flanks behind bib and haunch-r inside left orange edge of lift_body.
    add_box_tuck(
        meshes,
        "puppet:chest-r",
        "carry",
        0.0,
        crw * 0.5 - 5.5,
        crw * 0.5 + 0.5,
        crh * 0.5 - 4.5,
        crh * 0.5 + 4.5,
    );
    add_box_tuck(
        meshes,
        "puppet:chest-l",
        "carry",
        0.0,
        clw * 0.5 - 0.5,
        clw * 0.5 + 4.5,
        clh * 0.5 - 4.5,
        clh * 0.5 + 4.5,
    );
    add_box_tuck(
        meshes,
        "puppet:haunch-r",
        "carry",
        30.0,
        haw * 0.5 - 2.0,
        haw * 0.5 + 1.5,
        hah * 0.5 - 2.0,
        hah * 0.5 + 2.0,
    );

    // Dangling forelegs: orange upper + white sock cuff + oval loose paw.
    let lift_fnu: &[[f32; 2]] = &[
        [-3.0, -1.0],
        [2.0, -3.0],
        [6.0, 0.0],
        [3.0, 5.0],
        [3.0, 6.0],
        [-1.0, 9.0],
        [-5.5, 7.0],
        [-5.0, 2.0],
    ];
    let lift_fnf: &[[f32; 2]] = &[
        [-5.5, 0.0],
        [-2.5, -2.0],
        [3.0, -1.0],
        [3.0, 4.0],
        [-3.0, 5.0],
    ];
    let lift_ffu: &[[f32; 2]] = &[
        [-4.0, -2.0],
        [1.0, -3.0],
        [5.0, 1.0],
        [5.5, 5.0],
        [1.0, 6.0],
        [-2.5, 4.0],
        [-3.0, 3.0],
    ];
    let lift_fff: &[[f32; 2]] = &[
        [-3.0, -1.0],
        [1.5, -2.0],
        [5.0, 0.0],
        [2.0, 2.0],
        [-1.5, 3.0],
    ];
    let loose_fore_paw: &[[f32; 2]] = &[
        [-3.0, -3.0],
        [0.0, -4.0],
        [3.1, -2.5],
        [3.6, 1.0],
        [2.7, 3.4],
        [1.0, 4.8],
        [-1.0, 4.6],
        [-3.0, 2.8],
        [-3.5, 0.0],
    ];
    let loose_hind_paw: &[[f32; 2]] = &[
        [-2.9, -3.0],
        [0.0, -4.0],
        [2.9, -2.5],
        [3.4, 1.2],
        [2.6, 3.6],
        [1.0, 5.0],
        [-1.0, 4.9],
        [-2.9, 3.0],
        [-3.4, 0.0],
    ];

    // Dangling hind legs: visible orange thigh + white sock + oval loose paw.
    let lift_hnt: &[[f32; 2]] = &[
        [-5.0, -1.0],
        [0.0, 1.0],
        [4.0, 4.0],
        [6.5, 4.5],
        [2.0, 7.0],
        [-2.0, 9.0],
        [-5.0, 7.0],
    ];
    let lift_hns: &[[f32; 2]] = &[
        [-4.5, -1.0],
        [-1.5, -3.0],
        [2.5, -1.0],
        [2.0, 4.0],
        [-3.0, 4.0],
    ];
    let lift_hft: &[[f32; 2]] = &[
        [-5.0, -2.0],
        [4.0, -6.0],
        [6.0, 0.0],
        [3.5, 6.0],
        [0.0, 9.0],
        [-3.5, 6.5],
    ];
    let lift_hfs: &[[f32; 2]] = &[
        [-3.5, -1.0],
        [-0.5, -1.5],
        [3.5, -1.5],
        [3.5, 1.5],
        [-2.0, 1.5],
    ];

    for (id, part, ref_yaw, tgt_c_rel, poly) in [
        (
            "puppet:fore-near-upper",
            "fore-near-upper",
            0.0f32,
            [0.0f32, 3.0],
            lift_fnu,
        ),
        (
            "puppet:fore-near-fore",
            "fore-near-fore",
            0.0,
            [-0.5, 1.5],
            lift_fnf,
        ),
        (
            "puppet:fore-near-paw",
            "fore-near-paw",
            0.0,
            [0.0, 0.0],
            loose_fore_paw,
        ),
        (
            "puppet:fore-far-upper",
            "fore-far-upper",
            0.0,
            [1.0, 2.0],
            lift_ffu,
        ),
        (
            "puppet:fore-far-fore",
            "fore-far-fore",
            0.0,
            [0.5, 0.5],
            lift_fff,
        ),
        (
            "puppet:fore-far-paw",
            "fore-far-paw",
            0.0,
            [0.0, 0.0],
            loose_fore_paw,
        ),
        (
            "puppet:hind-near-thigh-r",
            "hind-near-thigh",
            30.0,
            [-0.5, 4.5],
            lift_hnt,
        ),
        (
            "puppet:hind-near-shin",
            "hind-near-shin",
            30.0,
            [-1.0, 1.0],
            lift_hns,
        ),
        (
            "puppet:hind-near-paw",
            "hind-near-paw",
            30.0,
            [0.0, 0.0],
            loose_hind_paw,
        ),
        (
            "puppet:hind-far-thigh-r",
            "hind-far-thigh",
            30.0,
            [1.0, 2.0],
            lift_hft,
        ),
        (
            "puppet:hind-far-shin",
            "hind-far-shin",
            30.0,
            [0.5, 0.0],
            lift_hfs,
        ),
        (
            "puppet:hind-far-paw",
            "hind-far-paw",
            30.0,
            [0.0, 0.0],
            loose_hind_paw,
        ),
    ] {
        let (orig, piv) = part_origin_pivot(art, part);
        add_radial_track(
            meshes,
            id,
            "carry",
            ref_yaw,
            [piv[0] - orig[0], piv[1] - orig[1]],
            tgt_c_rel,
            poly,
            0.0,
        );
    }

    // Drooping tail segments (cat-drop-base, cat-drop-ring, cat-drop-tip) at tail_yaw = +45 deg.
    // The major downward swing (-69/-114/-74 deg) is driven rigidly by `world_angle` in `held.rs`,
    // so target polygons are unrotated back into the bone's local rest frame with zero pre-rotation
    // (avoiding linear-morph pinching through mid-`Carried`).
    let unrot_poly = |poly: &[[f32; 2]], deg: f32| -> Vec<[f32; 2]> {
        let r = deg.to_radians();
        poly.iter().map(|&p| rotate_pt(p, [0.0, 0.0], r)).collect()
    };
    let drop_t1 = unrot_poly(
        &[
            [-5.0, -1.5],
            [2.0, -5.0],
            [6.0, -1.0],
            [2.0, 4.0],
            [-1.0, 7.0],
            [-5.8, 4.2],
        ],
        69.0,
    );
    let drop_t2 = unrot_poly(
        &[
            [-3.5, 0.5],
            [4.0, 0.5],
            [1.0, 7.0],
            [-3.0, 11.0],
            [-7.5, 13.0],
            [-8.0, 6.5],
            [-6.2, 3.5],
        ],
        114.0,
    );
    let drop_t3 = unrot_poly(
        &[
            [-7.0, -2.0],
            [-4.0, -1.5],
            [-1.0, -3.0],
            [1.0, 0.0],
            [-2.5, 5.0],
            [-7.0, 4.0],
            [-9.0, 2.0],
            [-9.0, -0.5],
        ],
        74.0,
    );
    let c1 = rotate_pt([0.0, 1.0], [0.0, 0.0], 69.0f32.to_radians());
    let c2 = rotate_pt([-2.5, 5.5], [0.0, 0.0], 114.0f32.to_radians());
    let c3 = rotate_pt([-4.5, 1.0], [0.0, 0.0], 74.0f32.to_radians());
    for (id, part, tgt_c_rel, poly) in [
        ("puppet:tail-1-r", "tail-1", c1, drop_t1.as_slice()),
        ("puppet:tail-2-r", "tail-2", c2, drop_t2.as_slice()),
        ("puppet:tail-3-r", "tail-3", c3, drop_t3.as_slice()),
    ] {
        let (orig, piv) = part_origin_pivot(art, part);
        add_radial_track(
            meshes,
            id,
            "carry",
            45.0,
            [piv[0] - orig[0], piv[1] - orig[1]],
            tgt_c_rel,
            poly,
            0.0,
        );
    }
}

/// Appends the fixed supine cradle layers (`puppet:hug-*`) using existing atlas tiles.
///
/// Each layer collapses to exact zero area at `hug = 0.0` (every clip outside `Hug`) and
/// unfolds smoothly from its rolling/turning edge into the exact unwarped approved `cradle`
/// tile geometry at `hug = ±1.0` (`+1` Right, `-1` Left).
fn append_hug_layers(
    art: &Value,
    left_art: &Value,
    tile_geom: &BTreeMap<String, TileGeom>,
    meshes: &mut Vec<Value>,
) {
    #[derive(Clone, Copy)]
    enum Side {
        Bilateral,
        Right,
        Left,
    }

    #[derive(Clone, Copy)]
    enum Anchor {
        /// Anchor at the tile's cradle joint pivot (limb/tail/neck sockets).
        Pivot,
        /// Fractional `(u, v)` inside the tile box on Right; mirrored `(1 - u, v)` on Left.
        Uv(f32, f32),
    }

    struct HugLayerSpec {
        id: &'static str,
        tile: &'static str,
        part: &'static str,
        side: Side,
        anchor: Anchor,
        /// Unfold `(sx, sy)` at `|hug| = 0.25` and `|hug| = 0.60`.
        mid: [(f32, f32); 2],
    }

    let box_wh = |tile: &str| -> [f32; 2] {
        let b = art["atlas"]["boxes"][tile].as_array().unwrap();
        [num(&b[2]), num(&b[3])]
    };

    let is_center_part = |p: &str| matches!(p, "hips" | "chest" | "haunch" | "neck" | "collar");

    let rig_orig_and_rp = |data: &Value, part: &str| -> ([f32; 2], [f32; 2]) {
        let (orig, piv) = part_origin_pivot(data, part);
        let rp = if is_center_part(part) {
            let sym = data["parts"][part]["symbol"].as_str().unwrap();
            let [bw, bh] = box_wh(sym);
            [orig[0] + bw * 0.5, orig[1] + bh * 0.5]
        } else {
            piv
        };
        (orig, rp)
    };

    let cradle_orig_and_piv = |data: &Value, part: &str| -> ([f32; 2], [f32; 2], String) {
        let mut val = data["parts"][part].clone();
        if let Some(ov) = data["bodyTiles"]["cradle"]["parts"].get(part) {
            overlay(&mut val, ov);
        }
        let sym = val["symbol"].as_str().unwrap().to_owned();
        let vb = data["atlas"]["cropPt"].get(&sym).unwrap_or(&val["viewBox"]);
        let reg = if val["registration"].is_array() {
            [num(&val["registration"][0]), num(&val["registration"][1])]
        } else {
            [0.0, 0.0]
        };
        let orig = [num(&vb[0]) + reg[0], num(&vb[1]) + reg[1]];
        let piv = [num(&val["pivot"][0]), num(&val["pivot"][1])];
        (orig, piv, sym)
    };

    let specs: &[HugLayerSpec] = &[
        // Before-head supine layers (cradle paintOrder 0..5)
        HugLayerSpec {
            id: "puppet:hug-back",
            tile: "cat-roll-back",
            part: "hips",
            side: Side::Bilateral,
            anchor: Anchor::Uv(0.50, 0.96),
            mid: [(0.38, 0.34), (0.74, 0.72)],
        },
        HugLayerSpec {
            id: "puppet:hug-hind-far-r",
            tile: "cat-roll-kick",
            part: "hind-far-thigh",
            side: Side::Right,
            anchor: Anchor::Pivot,
            mid: [(0.30, 0.30), (0.68, 0.68)],
        },
        HugLayerSpec {
            id: "puppet:hug-hind-far-l",
            tile: "cat-roll-catch",
            part: "hind-far-thigh",
            side: Side::Left,
            anchor: Anchor::Pivot,
            mid: [(0.30, 0.30), (0.68, 0.68)],
        },
        HugLayerSpec {
            id: "puppet:hug-pad-far",
            tile: "cat-pad-far",
            part: "hind-far-paw",
            side: Side::Bilateral,
            anchor: Anchor::Uv(0.25, 0.50),
            mid: [(0.20, 0.45), (0.60, 0.80)],
        },
        HugLayerSpec {
            id: "puppet:hug-fore-far-r",
            tile: "cat-roll-catch",
            part: "fore-far-upper",
            side: Side::Right,
            anchor: Anchor::Pivot,
            mid: [(0.30, 0.30), (0.68, 0.68)],
        },
        HugLayerSpec {
            id: "puppet:hug-fore-far-l",
            tile: "cat-roll-kick",
            part: "fore-far-upper",
            side: Side::Left,
            anchor: Anchor::Pivot,
            mid: [(0.30, 0.30), (0.68, 0.68)],
        },
        HugLayerSpec {
            id: "puppet:hug-neck",
            tile: "cat-sit-neck",
            part: "neck",
            side: Side::Bilateral,
            anchor: Anchor::Pivot,
            mid: [(0.32, 0.32), (0.68, 0.68)],
        },
        HugLayerSpec {
            id: "puppet:hug-collar",
            tile: "cat-sit-collar",
            part: "collar",
            side: Side::Bilateral,
            anchor: Anchor::Pivot,
            mid: [(0.32, 0.32), (0.68, 0.68)],
        },
        // After-head supine layers (cradle paintOrder 11..17; ball inserts before hug-fore-far-paw)
        HugLayerSpec {
            id: "puppet:hug-fold",
            tile: "cat-roll-fold",
            part: "chest",
            side: Side::Bilateral,
            anchor: Anchor::Uv(0.45, 0.88),
            mid: [(0.32, 0.25), (0.70, 0.65)],
        },
        HugLayerSpec {
            id: "puppet:hug-fore-far-paw",
            tile: "cat-roll-raised",
            part: "fore-far-paw",
            side: Side::Bilateral,
            anchor: Anchor::Pivot,
            mid: [(0.32, 0.38), (0.68, 0.74)],
        },
        HugLayerSpec {
            id: "puppet:hug-hind-near-leg",
            tile: "cat-roll-leg",
            part: "hind-near-thigh",
            side: Side::Bilateral,
            anchor: Anchor::Pivot,
            mid: [(0.30, 0.30), (0.68, 0.68)],
        },
        HugLayerSpec {
            id: "puppet:hug-pad-near",
            tile: "cat-pad-near",
            part: "hind-near-paw",
            side: Side::Bilateral,
            anchor: Anchor::Uv(0.25, 0.50),
            mid: [(0.20, 0.45), (0.60, 0.80)],
        },
        HugLayerSpec {
            id: "puppet:hug-fore-near-arm",
            tile: "cat-roll-arm",
            part: "fore-near-upper",
            side: Side::Bilateral,
            anchor: Anchor::Pivot,
            mid: [(0.30, 0.30), (0.68, 0.68)],
        },
        HugLayerSpec {
            id: "puppet:hug-fore-near-paw",
            tile: "cat-fore-near-paw",
            part: "fore-near-paw",
            side: Side::Bilateral,
            anchor: Anchor::Pivot,
            mid: [(0.32, 0.38), (0.68, 0.74)],
        },
        HugLayerSpec {
            id: "puppet:hug-tail-r",
            tile: "cat-roll-tip",
            part: "tail-1",
            side: Side::Right,
            anchor: Anchor::Pivot,
            mid: [(0.28, 0.35), (0.66, 0.72)],
        },
        HugLayerSpec {
            id: "puppet:hug-tail-l",
            tile: "cat-left-tuck-tail",
            part: "tail-1",
            side: Side::Left,
            anchor: Anchor::Pivot,
            mid: [(0.28, 0.35), (0.66, 0.72)],
        },
    ];

    for spec in specs {
        let (verts, tris, _) = &tile_geom[spec.tile];
        let [bw, bh] = box_wh(spec.tile);
        let side_data = match spec.side {
            Side::Right | Side::Bilateral => art,
            Side::Left => left_art,
        };
        let (rig_orig, rig_rp) = rig_orig_and_rp(side_data, spec.part);
        let rig_rel = [rig_orig[0] - rig_rp[0], rig_orig[1] - rig_rp[1]];

        let compute_side = |data: &Value, is_left: bool| -> ([f32; 2], [f32; 2]) {
            let (c_orig, c_piv, c_sym) = cradle_orig_and_piv(data, spec.part);
            assert_eq!(
                c_sym, spec.tile,
                "{}: cradle tile mismatch (got {c_sym}, expected {})",
                spec.id, spec.tile
            );
            let shift = [
                (c_orig[0] - c_piv[0]) - rig_rel[0],
                (c_orig[1] - c_piv[1]) - rig_rel[1],
            ];
            let local_anchor = match spec.anchor {
                Anchor::Pivot => [c_piv[0] - c_orig[0], c_piv[1] - c_orig[1]],
                Anchor::Uv(u, v) => [bw * if is_left { 1.0 - u } else { u }, bh * v],
            };
            let anchor = round2_pt([local_anchor[0] + shift[0], local_anchor[1] + shift[1]]);
            (shift, anchor)
        };

        let make_key = |shift: [f32; 2],
                        anchor_side: [f32; 2],
                        anchor_cur: [f32; 2],
                        sx: f32,
                        sy: f32|
         -> Vec<[f32; 2]> {
            verts
                .iter()
                .map(|&v| {
                    let full = [v[0] + shift[0], v[1] + shift[1]];
                    let target = [
                        anchor_cur[0] + sx * (full[0] - anchor_side[0]),
                        anchor_cur[1] + sy * (full[1] - anchor_side[1]),
                    ];
                    round2_pt([target[0] - v[0], target[1] - v[1]])
                })
                .collect()
        };

        let make_collapse = |pt: [f32; 2]| -> Vec<[f32; 2]> {
            let pt = round2_pt(pt);
            verts
                .iter()
                .map(|&v| round2_pt([pt[0] - v[0], pt[1] - v[1]]))
                .collect()
        };

        let [(sx1, sy1), (sx2, sy2)] = spec.mid;
        let keys: Vec<(f32, Vec<[f32; 2]>)> = match spec.side {
            Side::Right => {
                let (sh, an) = compute_side(art, false);
                vec![
                    (0.0, make_collapse(an)),
                    (0.25, make_key(sh, an, an, sx1, sy1)),
                    (0.60, make_key(sh, an, an, sx2, sy2)),
                    (1.0, make_key(sh, an, an, 1.0, 1.0)),
                ]
            }
            Side::Left => {
                let (sh, an) = compute_side(left_art, true);
                vec![
                    (-1.0, make_key(sh, an, an, 1.0, 1.0)),
                    (-0.60, make_key(sh, an, an, sx2, sy2)),
                    (-0.25, make_key(sh, an, an, sx1, sy1)),
                    (0.0, make_collapse(an)),
                ]
            }
            Side::Bilateral => {
                let (sh_r, an_r) = compute_side(art, false);
                let (sh_l, an_l) = compute_side(left_art, true);
                let an_0 = round2_pt([0.5 * (an_r[0] + an_l[0]), 0.5 * (an_r[1] + an_l[1])]);
                let mix = |a: [f32; 2], b: [f32; 2], t: f32| {
                    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
                };
                vec![
                    (-1.0, make_key(sh_l, an_l, an_l, 1.0, 1.0)),
                    (-0.60, make_key(sh_l, an_l, mix(an_0, an_l, 0.7), sx2, sy2)),
                    (-0.25, make_key(sh_l, an_l, mix(an_0, an_l, 0.35), sx1, sy1)),
                    (0.0, make_collapse(an_0)),
                    (0.25, make_key(sh_r, an_r, mix(an_0, an_r, 0.35), sx1, sy1)),
                    (0.60, make_key(sh_r, an_r, mix(an_0, an_r, 0.7), sx2, sy2)),
                    (1.0, make_key(sh_r, an_r, an_r, 1.0, 1.0)),
                ]
            }
        };

        let weights: Vec<Vec<(String, f32)>> = vec![vec![(spec.part.to_owned(), 1.0)]; verts.len()];
        let mut entry = Map::new();
        entry.insert("id".into(), json!(spec.id));
        entry.insert("tile".into(), json!(spec.tile));
        entry.insert("part".into(), json!(spec.part));
        entry.insert("vertices".into(), json!(verts));
        entry.insert("triangles".into(), json!(tris));
        entry.insert("weights".into(), json!(weights));
        entry.insert(
            "shapeKeys".into(),
            Value::Array(vec![shape_track("hug", keys)]),
        );
        meshes.push(Value::Object(entry));
    }
}

const HAUNCH_CHORD_INSET: f32 = 1.5;
const HAUNCH_TUCK_FORWARD: f32 = 5.0;
const HAUNCH_SINK_STEPS: usize = 8;
const HAUNCH_HIDE_CURL: f32 = 0.90;

const TUCK_ROLL_START: f32 = 0.14;
const TUCK_ROLL_END: f32 = 0.42;
const TUCK_UNFOLD_END: f32 = 0.48;
const TUCK_ROLL_STEPS: usize = 10;
const TUCK_PHI_START_DEG: f32 = 4.0;
const TUCK_PHI_SPLIT_DEG: f32 = 78.0;

const TAIL_ROLL_START: f32 = 1.08;
const TAIL_ROLL_END: f32 = 1.48;
const TAIL_ROLL_STEPS: usize = 16;

const SLEEP_ROLL_START: f32 = 1.48;
const SLEEP_ROLL_END: f32 = 1.94;
const SLEEP_ROLL_STEPS: usize = 20;
const SLEEP_ORIGIN_DX: f32 = 5.5;
const SLEEP_ORIGIN_DY: f32 = 9.0;
const SLEEP_PHI_HIDE_DEG: f32 = -60.0;

/// Appends `"curl"` shape-key tracks to the unified body puppet meshes and adds the four
/// approved lying back layers (`puppet:tuck-back-r/l`, `puppet:sleep-back`, `puppet:sleep-fold`)
/// plus the two foreground wrapped-tail layers (`puppet:tail-wrap-r/l`) for `Loaf`, `LieDown`,
/// `Sleep`, and `WakeUp`. Keeps all `curl = 0.0` offsets strictly zero so other clips are unchanged.
fn append_lying_curl_shape_keys(
    art: &Value,
    left_art: &Value,
    sheets: &CoatSheets,
    tile_geom: &BTreeMap<String, TileGeom>,
    meshes: &mut Vec<Value>,
) {
    let box_u = |tile: &str| -> [usize; 4] {
        let b = art["atlas"]["boxes"][tile].as_array().unwrap();
        [
            b[0].as_u64().unwrap() as usize,
            b[1].as_u64().unwrap() as usize,
            b[2].as_u64().unwrap() as usize,
            b[3].as_u64().unwrap() as usize,
        ]
    };

    let catmull_slope = |d_prev: f32, d_next: f32, central: f32| -> f32 {
        if d_prev * d_next <= 0.0 {
            return 0.0;
        }
        let limit = 3.0 * d_prev.abs().min(d_next.abs());
        central.clamp(-limit, limit)
    };

    let eval_track = |mesh: &Value, param: &str, value: f32, n: usize| -> Vec<[f32; 2]> {
        let Some(tracks) = mesh.get("shapeKeys").and_then(Value::as_array) else {
            return zero_offsets(n);
        };
        let Some(track) = tracks.iter().find(|t| t["param"].as_str() == Some(param)) else {
            return zero_offsets(n);
        };
        let keys: Vec<(f32, Vec<[f32; 2]>)> = track["keys"]
            .as_array()
            .unwrap()
            .iter()
            .map(|k| {
                let at = num(&k["at"]);
                let offs = k["offsets"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|p| [num(&p[0]), num(&p[1])])
                    .collect();
                (at, offs)
            })
            .collect();
        if keys.is_empty() {
            return zero_offsets(n);
        }
        if keys.len() == 1 || value <= keys[0].0 {
            return keys[0].1.clone();
        }
        let last = keys.len() - 1;
        if value >= keys[last].0 {
            return keys[last].1.clone();
        }
        let mut seg = 0;
        while seg + 1 < last && value > keys[seg + 1].0 {
            seg += 1;
        }
        let h = keys[seg + 1].0 - keys[seg].0;
        if h <= 1e-6 {
            return keys[seg].1.clone();
        }
        let t = ((value - keys[seg].0) / h).clamp(0.0, 1.0);
        let t2 = t * t;
        let t3 = t2 * t;
        let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
        let h10 = t3 - 2.0 * t2 + t;
        let h01 = -2.0 * t3 + 3.0 * t2;
        let h11 = t3 - t2;
        (0..n)
            .map(|vi| {
                let y0 = keys[seg].1[vi];
                let y1 = keys[seg + 1].1[vi];
                let mut out = [0.0f32; 2];
                for ax in 0..2 {
                    let d = (y1[ax] - y0[ax]) / h;
                    let m0 = if seg == 0 {
                        0.5 * d
                    } else {
                        let prev = keys[seg - 1].1[vi][ax];
                        let d_prev = (y0[ax] - prev) / (keys[seg].0 - keys[seg - 1].0);
                        catmull_slope(
                            d_prev,
                            d,
                            (y1[ax] - prev) / (keys[seg + 1].0 - keys[seg - 1].0),
                        )
                    };
                    let m1 = if seg + 1 == last {
                        0.5 * d
                    } else {
                        let next = keys[seg + 2].1[vi][ax];
                        let d_next = (next - y1[ax]) / (keys[seg + 2].0 - keys[seg + 1].0);
                        catmull_slope(d, d_next, (next - y0[ax]) / (keys[seg + 2].0 - keys[seg].0))
                    };
                    out[ax] = h00 * y0[ax] + h10 * h * m0 + h01 * y1[ax] + h11 * h * m1;
                }
                out
            })
            .collect()
    };

    // Samples the max alpha >= 128 radius in `bins` angular sectors around `center` (in tile-local pt).
    let radial_profile_x = |tile: &str,
                            center: [f32; 2],
                            mirror_x: bool,
                            keep: &dyn Fn(f32, f32) -> bool|
     -> Vec<f32> {
        const BINS: usize = 180;
        let [bx, by, bw, bh] = box_u(tile);
        let w = bw as f32;
        let alpha = sheets.tile_alpha(bx, by, bw, bh);
        let (tw, th) = (bw * SCALE, bh * SCALE);
        let mut prof = vec![0.0f32; BINS];
        for py in 0..th {
            let y = (py as f32 + 0.5) / SCALE as f32;
            for px in 0..tw {
                if alpha[py * tw + px] < 128 {
                    continue;
                }
                let raw_x = (px as f32 + 0.5) / SCALE as f32;
                let x = if mirror_x { w - raw_x } else { raw_x };
                if !keep(x, y) {
                    continue;
                }
                let dx = x - center[0];
                let dy = y - center[1];
                let r = dx.hypot(dy);
                let ang = dy.atan2(dx) + std::f32::consts::PI;
                let bin = ((ang / std::f32::consts::TAU) * BINS as f32).floor() as usize % BINS;
                if r > prof[bin] {
                    prof[bin] = r;
                }
            }
        }
        let raw = prof.clone();
        for i in 0..BINS {
            if raw[i] > 0.0 {
                continue;
            }
            let mut prev = (i + BINS - 1) % BINS;
            while raw[prev] == 0.0 && prev != i {
                prev = (prev + BINS - 1) % BINS;
            }
            let mut next = (i + 1) % BINS;
            while raw[next] == 0.0 && next != i {
                next = (next + 1) % BINS;
            }
            prof[i] = 0.5 * (raw[prev] + raw[next]);
        }
        let filled = prof.clone();
        for i in 0..BINS {
            let a = filled[(i + BINS - 1) % BINS];
            let b = filled[i];
            let c = filled[(i + 1) % BINS];
            prof[i] = 0.2 * a + 0.6 * b + 0.2 * c;
        }
        prof
    };

    let radial_profile = |tile: &str,
                          center: [f32; 2],
                          keep: &dyn Fn(f32, f32) -> bool|
     -> Vec<f32> { radial_profile_x(tile, center, false, keep) };

    // Samples the union radial profile of several closed polygons around `origin` (in HIPS-rel pt).
    let union_poly_profile = |polys: &[Vec<[f32; 2]>], origin: [f32; 2]| -> Vec<f32> {
        const BINS: usize = 180;
        let mut prof = vec![0.0f32; BINS];
        for (bi, slot) in prof.iter_mut().enumerate() {
            let theta =
                -std::f32::consts::PI + (bi as f32 + 0.5) * std::f32::consts::TAU / BINS as f32;
            let dir = [theta.cos(), theta.sin()];
            let mut max_t = 0.0f32;
            for poly in polys {
                let n = poly.len();
                for i in 0..n {
                    let a = poly[i];
                    let b = poly[(i + 1) % n];
                    let ab = [b[0] - a[0], b[1] - a[1]];
                    let ao = [a[0] - origin[0], a[1] - origin[1]];
                    let denom = dir[0] * ab[1] - dir[1] * ab[0];
                    if denom.abs() < 1e-7 {
                        continue;
                    }
                    let t = (ao[0] * ab[1] - ao[1] * ab[0]) / denom;
                    let u = (ao[0] * dir[1] - ao[1] * dir[0]) / denom;
                    if t > 1e-5 && (-1e-4..=1.0 + 1e-4).contains(&u) {
                        max_t = max_t.max(t);
                    }
                }
            }
            *slot = max_t;
        }
        let filled = prof.clone();
        for i in 0..BINS {
            let a = filled[(i + BINS - 1) % BINS];
            let b = filled[i];
            let c = filled[(i + 1) % BINS];
            prof[i] = 0.2 * a + 0.6 * b + 0.2 * c;
        }
        prof
    };

    let blend_profile = |a: &[f32], b: &[f32], t: f32| -> Vec<f32> {
        a.iter()
            .zip(b)
            .map(|(&va, &vb)| va + (vb - va) * t)
            .collect()
    };

    // Monotonic piecewise-linear angular nudge (degrees) for aligning tabby back stripes at handoff.
    let remap_angle_rad = |theta: f32, knots: &[(f32, f32)]| -> f32 {
        let deg = theta.to_degrees();
        if deg <= knots[0].0 || deg >= knots[knots.len() - 1].0 {
            return theta;
        }
        for w in knots.windows(2) {
            if deg <= w[1].0 {
                let u = (deg - w[0].0) / (w[1].0 - w[0].0);
                return (w[0].1 + (w[1].1 - w[0].1) * u).to_radians();
            }
        }
        theta
    };

    let flip_tris =
        |tris: &[[u16; 3]]| -> Vec<[u16; 3]> { tris.iter().map(|&[a, b, c]| [a, c, b]).collect() };

    let sample_radial = |prof: &[f32], theta: f32| -> f32 {
        let bins = prof.len();
        let u =
            ((theta + std::f32::consts::PI) / std::f32::consts::TAU).rem_euclid(1.0) * bins as f32;
        let i0 = (u.floor() as usize) % bins;
        let i1 = (i0 + 1) % bins;
        let f = u - u.floor();
        prof[i0] * (1.0 - f) + prof[i1] * f
    };

    // Samples column [y_top, y_bot] along painted alpha >= 128 X span for curved ribbon tiles.
    let column_profile = |tile: &str| -> (f32, f32, Vec<[f32; 2]>) {
        const COLS: usize = 128;
        let [bx, by, bw, bh] = box_u(tile);
        let alpha = sheets.tile_alpha(bx, by, bw, bh);
        let (tw, th) = (bw * SCALE, bh * SCALE);
        let mut x_min = f32::INFINITY;
        let mut x_max = f32::NEG_INFINITY;
        for py in 0..th {
            for px in 0..tw {
                if alpha[py * tw + px] >= 128 {
                    let x = (px as f32 + 0.5) / SCALE as f32;
                    x_min = x_min.min(x);
                    x_max = x_max.max(x);
                }
            }
        }
        let mut cols = vec![[f32::INFINITY, f32::NEG_INFINITY]; COLS];
        let span = (x_max - x_min).max(1e-3);
        for py in 0..th {
            let y = (py as f32 + 0.5) / SCALE as f32;
            for px in 0..tw {
                if alpha[py * tw + px] < 128 {
                    continue;
                }
                let x = (px as f32 + 0.5) / SCALE as f32;
                let idx = (((x - x_min) / span) * (COLS - 1) as f32)
                    .round()
                    .clamp(0.0, (COLS - 1) as f32) as usize;
                cols[idx][0] = cols[idx][0].min(y);
                cols[idx][1] = cols[idx][1].max(y);
            }
        }
        for i in 0..COLS {
            if cols[i][0].is_finite() {
                continue;
            }
            let left = (0..i).rev().find(|&j| cols[j][0].is_finite());
            let right = (i + 1..COLS).find(|&j| cols[j][0].is_finite());
            cols[i] = match (left, right) {
                (Some(l), Some(r)) => [
                    0.5 * (cols[l][0] + cols[r][0]),
                    0.5 * (cols[l][1] + cols[r][1]),
                ],
                (Some(l), None) => cols[l],
                (None, Some(r)) => cols[r],
                (None, None) => [0.0, 0.0],
            };
        }
        (x_min, x_max, cols)
    };

    let sample_col = |cols: &[[f32; 2]], u: f32| -> [f32; 2] {
        let n = cols.len();
        let f = u.clamp(0.0, 1.0) * (n - 1) as f32;
        let i0 = (f.floor() as usize).min(n - 1);
        let i1 = (i0 + 1).min(n - 1);
        let t = f - i0 as f32;
        [
            cols[i0][0] * (1.0 - t) + cols[i1][0] * t,
            cols[i0][1] * (1.0 - t) + cols[i1][1] * t,
        ]
    };

    let mesh_verts = |mesh: &Value| -> Vec<[f32; 2]> {
        mesh["vertices"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| [num(&p[0]), num(&p[1])])
            .collect()
    };

    let attach_curl = |mesh: &mut Value, keys: Vec<(f32, Vec<[f32; 2]>)>| {
        let track = shape_track("curl", keys);
        let obj = mesh.as_object_mut().unwrap();
        let entry = obj
            .entry("shapeKeys")
            .or_insert_with(|| Value::Array(Vec::new()));
        entry.as_array_mut().unwrap().push(track);
    };

    // Subtract existing yaw(yaw_at) + sit(sit_at) offsets so rest + yaw + sit + curl == desired.
    let delta_from_base = |verts: &[[f32; 2]],
                           yaw_off: &[[f32; 2]],
                           sit_off: &[[f32; 2]],
                           desired: &[[f32; 2]]|
     -> Vec<[f32; 2]> {
        (0..verts.len())
            .map(|i| {
                round2_pt([
                    desired[i][0] - (verts[i][0] + yaw_off[i][0] + sit_off[i][0]),
                    desired[i][1] - (verts[i][1] + yaw_off[i][1] + sit_off[i][1]),
                ])
            })
            .collect()
    };

    let all_pixels = |_: f32, _: f32| true;

    // Axis-aligned horizontal unfold from a vertical seam `x = anchor[0]`. When `s_x == 0`,
    // every vertex lies on `x == anchor[0]` so every triangle has exact IEEE-754 zero area.
    let front_unfold = |verts: &[[f32; 2]],
                        anchor: [f32; 2],
                        s_x: f32,
                        s_y: f32,
                        shift: [f32; 2]|
     -> Vec<[f32; 2]> {
        if s_x <= 0.0 {
            let cx = anchor[0] + shift[0];
            return key_offsets(verts, |[_, vy]| {
                [cx, anchor[1] + shift[1] + (vy - anchor[1]) * s_y]
            });
        }
        key_offsets(verts, |[vx, vy]| {
            [
                anchor[0] + shift[0] + (vx - anchor[0]) * s_x,
                anchor[1] + shift[1] + (vy - anchor[1]) * s_y,
            ]
        })
    };

    // Exact seated rump polygons in HIPS-relative coordinates (matching `emit_unified_body_puppet`).
    let sit_hips_rel_r: &[[f32; 2]] = &[
        [-13.0, 0.5],
        [-11.0, -4.5],
        [-2.0, -10.5],
        [2.0, -12.5],
        [13.0, -8.5],
        [16.0, -1.5],
        [13.0, 6.5],
        [9.0, 11.5],
        [3.5, 13.0],
        [-6.0, 11.5],
    ];
    let sit_haunch_rel_r: &[[f32; 2]] = &[
        [-9.0, 1.5],
        [-8.0, -3.5],
        [-4.5, -7.5],
        [0.5, -9.5],
        [5.5, -8.5],
        [8.5, -4.5],
        [9.0, 0.5],
        [6.5, 4.5],
        [1.5, 8.0],
        [-3.5, 9.0],
        [-7.5, 6.5],
    ];
    let sit_hind_shin_rel_r: &[[f32; 2]] = &[
        [-8.0, 9.0],
        [0.0, 8.0],
        [6.0, 5.0],
        [9.0, 9.0],
        [6.0, 12.0],
        [-3.0, 12.0],
        [-6.0, 11.0],
    ];
    let sit_polys_r = vec![
        sit_hips_rel_r.to_vec(),
        shift_poly(sit_haunch_rel_r, -6.5, 5.0),
        shift_poly(sit_hind_shin_rel_r, -6.0, 2.5),
    ];
    let sit_polys_l: Vec<Vec<[f32; 2]>> =
        sit_polys_r.iter().map(|p| mirror_poly_x(p, 0.0)).collect();

    // Shared HIPS-relative radial profiles around origin [0, 0] for contour-coincident handoffs:
    // - Sit <-> Loaf upper-back roll-out across curl = 0.14..0.48 (`prof_back0_r/l` -> `prof_tuck_r/l`)
    // - Loaf <-> Sleep progressive back wipe across curl = 1.48..1.94 around `O_hips = [0, +9.5]`
    let prof_sit_r = union_poly_profile(&sit_polys_r, [0.0, 0.0]);
    let prof_sit_l = union_poly_profile(&sit_polys_l, [0.0, 0.0]);
    let prof_tuck_r = radial_profile("cat-tuck-back", [20.0, 14.5], &all_pixels);
    let prof_tuck_l = radial_profile("cat-left-tuck-back", [10.0, 14.5], &all_pixels);

    // Measure exact opaque pixel radial profiles of seated `puppet:hips-r/l` (yaw=±45, sit=1)
    // so `hips` and the rolling `tuck-back` share the exact same outer back silhouette.
    let deformed_hips_profile = |mesh_id: &str, yaw_at: f32| -> Vec<f32> {
        const BINS: usize = 180;
        let mesh = meshes
            .iter()
            .find(|m| m.get("id").and_then(Value::as_str) == Some(mesh_id))
            .unwrap();
        let tile = mesh["tile"].as_str().unwrap();
        let [bx, by, bw, bh] = box_u(tile);
        let center = [bw as f32 * 0.5, bh as f32 * 0.5];
        let alpha = sheets.tile_alpha(bx, by, bw, bh);
        let (tw, th) = (bw * SCALE, bh * SCALE);
        let verts = mesh_verts(mesh);
        let n = verts.len();
        let yaw_off = eval_track(mesh, "yaw", yaw_at, n);
        let sit_off = eval_track(mesh, "sit", 1.0, n);
        let pos: Vec<[f32; 2]> = (0..n)
            .map(|i| {
                [
                    verts[i][0] + yaw_off[i][0] + sit_off[i][0] - center[0],
                    verts[i][1] + yaw_off[i][1] + sit_off[i][1] - center[1],
                ]
            })
            .collect();
        let tris = &tile_geom[tile].1;
        let mut prof = vec![0.0f32; BINS];
        for &[i0, i1, i2] in tris {
            let (v0, v1, v2) = (verts[i0 as usize], verts[i1 as usize], verts[i2 as usize]);
            let area = (v1[0] - v0[0]) * (v2[1] - v0[1]) - (v1[1] - v0[1]) * (v2[0] - v0[0]);
            if area.abs() < 1e-6 {
                continue;
            }
            let inv = 1.0 / area;
            let (p0, p1, p2) = (pos[i0 as usize], pos[i1 as usize], pos[i2 as usize]);
            let px0 = ((v0[0].min(v1[0]).min(v2[0]) * SCALE as f32).floor() as isize)
                .clamp(0, tw as isize) as usize;
            let px1 = ((v0[0].max(v1[0]).max(v2[0]) * SCALE as f32).ceil() as isize)
                .clamp(0, tw as isize) as usize;
            let py0 = ((v0[1].min(v1[1]).min(v2[1]) * SCALE as f32).floor() as isize)
                .clamp(0, th as isize) as usize;
            let py1 = ((v0[1].max(v1[1]).max(v2[1]) * SCALE as f32).ceil() as isize)
                .clamp(0, th as isize) as usize;
            for py in py0..py1 {
                let y = (py as f32 + 0.5) / SCALE as f32;
                for px in px0..px1 {
                    if alpha[py * tw + px] < 128 {
                        continue;
                    }
                    let x = (px as f32 + 0.5) / SCALE as f32;
                    let b0 = ((v1[0] - x) * (v2[1] - y) - (v1[1] - y) * (v2[0] - x)) * inv;
                    let b1 = ((v2[0] - x) * (v0[1] - y) - (v2[1] - y) * (v0[0] - x)) * inv;
                    let b2 = 1.0 - b0 - b1;
                    if b0 < -1e-4 || b1 < -1e-4 || b2 < -1e-4 {
                        continue;
                    }
                    let wx = b0 * p0[0] + b1 * p1[0] + b2 * p2[0];
                    let wy = b0 * p0[1] + b1 * p1[1] + b2 * p2[1];
                    let r = wx.hypot(wy);
                    let ang = wy.atan2(wx) + std::f32::consts::PI;
                    let bin = ((ang / std::f32::consts::TAU) * BINS as f32).floor() as usize % BINS;
                    if r > prof[bin] {
                        prof[bin] = r;
                    }
                }
            }
        }
        let raw = prof.clone();
        for i in 0..BINS {
            if raw[i] > 0.0 {
                continue;
            }
            let mut prev = (i + BINS - 1) % BINS;
            while raw[prev] == 0.0 && prev != i {
                prev = (prev + BINS - 1) % BINS;
            }
            let mut next = (i + 1) % BINS;
            while raw[next] == 0.0 && next != i {
                next = (next + 1) % BINS;
            }
            prof[i] = 0.5 * (raw[prev] + raw[next]);
        }
        let filled = prof.clone();
        for i in 0..BINS {
            prof[i] = 0.2 * filled[(i + BINS - 1) % BINS]
                + 0.6 * filled[i]
                + 0.2 * filled[(i + 1) % BINS];
        }
        prof
    };
    let prof_hips_sit_r = deformed_hips_profile("puppet:hips-r", 45.0);
    let prof_hips_sit_l = deformed_hips_profile("puppet:hips-l", -45.0);
    let merge_upper_sit = |hips_p: &[f32], sit_p: &[f32]| -> Vec<f32> {
        let bins = hips_p.len();
        (0..bins)
            .map(|i| {
                let theta =
                    -std::f32::consts::PI + (i as f32 + 0.5) * std::f32::consts::TAU / bins as f32;
                // Upper hemisphere (-pi..0) uses exact seated hips silhouette; lower blends to union.
                let lower = (theta.sin() / 0.25).clamp(0.0, 1.0);
                hips_p[i] * (1.0 - lower) + sit_p[i] * lower
            })
            .collect()
    };
    let prof_back0_r = merge_upper_sit(&prof_hips_sit_r, &prof_sit_r);
    let prof_back0_l = merge_upper_sit(&prof_hips_sit_l, &prof_sit_l);
    let back_blend = |c: f32| -> f32 {
        let x = c.clamp(0.0, 1.0);
        0.90 * x + 0.10 * x * x * (3.0 - 2.0 * x)
    };

    let prof_tuck_handoff_r = blend_profile(&prof_sit_r, &prof_tuck_r, 0.32);
    let prof_tuck_handoff_l = blend_profile(&prof_sit_l, &prof_tuck_l, 0.32);

    // Exact opaque pixel radial profiles around the cheek/tail-occluded HIPS-rel origin
    // `[+5.5 * s, +9.0]` so `tuck-back` and concentrically unfurling `sleep-back` share the
    // exact outer back silhouette across `SLEEP_ROLL_START..SLEEP_ROLL_END` (`1.48..1.94`).
    let prof_tuck_o_r = radial_profile(
        "cat-tuck-back",
        [20.0 + SLEEP_ORIGIN_DX, 14.5 + SLEEP_ORIGIN_DY],
        &all_pixels,
    );
    let prof_tuck_o_l = radial_profile(
        "cat-left-tuck-back",
        [10.0 - SLEEP_ORIGIN_DX, 14.5 + SLEEP_ORIGIN_DY],
        &all_pixels,
    );
    let prof_sleep_o_r = radial_profile(
        "cat-sleep-back",
        [24.5 + SLEEP_ORIGIN_DX, 15.33 + SLEEP_ORIGIN_DY],
        &all_pixels,
    );
    let prof_sleep_o_l = radial_profile_x(
        "cat-sleep-back",
        [24.5 - SLEEP_ORIGIN_DX, 15.33 + SLEEP_ORIGIN_DY],
        true,
        &all_pixels,
    );
    let sleep_profile_blend = |c: f32| -> f32 { ((c - 1.08) / (2.00 - 1.08)).clamp(0.0, 1.0) };

    // Bib (`cat-sit-chest` 18x18 -> symmetric rounded `cat-tuck-bib` 22x16):
    let bib_src = radial_profile("cat-sit-chest", [9.0, 9.0], &all_pixels);
    let bib_dst = radial_profile("cat-tuck-bib", [11.0, 8.0], &all_pixels);

    // 1. Append `"curl"` tracks to existing unified body puppet meshes.
    // Seated rump parts (`hips`, `haunch`, `hind-near-thigh`) gently round toward `prof_tuck_handoff`
    // over `curl = 0.0..0.34`, then hand over cleanly to `puppet:tuck-back-r/l` at the exact
    // shared contour so only one back outline ever exists.
    for mesh in meshes.iter_mut() {
        let Some(id) = mesh.get("id").and_then(Value::as_str).map(str::to_owned) else {
            continue;
        };
        if !id.starts_with("puppet:") {
            continue;
        }
        let verts = mesh_verts(mesh);
        let n = verts.len();
        let tile = mesh["tile"].as_str().unwrap().to_owned();
        let [_, _, bw, bh] = box_u(&tile);
        let (w, h) = (bw as f32, bh as f32);
        let (cx, cy) = (w * 0.5, h * 0.5);

        match id.as_str() {
            "puppet:hips-r"
            | "puppet:hips-l"
            | "puppet:haunch-r"
            | "puppet:haunch-l"
            | "puppet:hind-near-thigh-r"
            | "puppet:hind-near-thigh-l" => {
                let is_right = id.ends_with("-r");
                let yaw_at = if is_right { 45.0 } else { -45.0 };
                let s = if is_right { 1.0f32 } else { -1.0f32 };
                let part = mesh["part"].as_str().unwrap();
                let data = if is_right { art } else { left_art };
                let (orig, piv) = part_origin_pivot(data, part);
                // Vector from local [0, 0] to HIPS center in Sit rest pose.
                let (pivot_local, rel_to_hips) = match part {
                    "hips" => ([cx, cy], [0.0, 0.0]),
                    "haunch" => ([cx, cy], [-6.5 * s, 5.0]),
                    "hind-near-thigh" => ([piv[0] - orig[0], piv[1] - orig[1]], [-6.0 * s, 2.5]),
                    _ => unreachable!(),
                };
                let yaw_off = eval_track(mesh, "yaw", yaw_at, n);
                let sit_off = eval_track(mesh, "sit", 1.0, n);
                let (src_prof, dst_prof) = if is_right {
                    (&prof_sit_r, &prof_tuck_handoff_r)
                } else {
                    (&prof_sit_l, &prof_tuck_handoff_l)
                };
                let handoff_pos: Vec<[f32; 2]> = (0..n)
                    .map(|i| {
                        let lx = verts[i][0] + yaw_off[i][0] + sit_off[i][0];
                        let ly = verts[i][1] + yaw_off[i][1] + sit_off[i][1];
                        let rx = lx - pivot_local[0] + rel_to_hips[0];
                        let ry = ly - pivot_local[1] + rel_to_hips[1];
                        let r = rx.hypot(ry);
                        if r < 1e-4 {
                            return [lx, ly];
                        }
                        let theta = ry.atan2(rx);
                        let r_s = sample_radial(src_prof, theta).max(1.0);
                        let r_d = sample_radial(dst_prof, theta).max(1.0);
                        let scale = (r_d / r_s).clamp(0.75, 1.35);
                        [lx + rx * (scale - 1.0), ly + ry * (scale - 1.0)]
                    })
                    .collect();
                let handoff_delta = delta_from_base(&verts, &yaw_off, &sit_off, &handoff_pos);
                match part {
                    "hips" => {
                        // Track the exact shared upper-back contour through the tuck-back roll-out
                        // (`0.0..TUCK_ROLL_END`) so no silhouette step ever occurs, while smoothly
                        // tucking the lower belly wedge upward/inward behind `tuck-back` + `haunch`
                        // across `0.18..TUCK_UNFOLD_END` and insetting behind the unfolded `tuck-back`
                        // so `hips-r/l` owns 0 unoccluded pixels before early-return at `0.48`.
                        let (hips_src, tuck_p) = if is_right {
                            (&prof_hips_sit_r, &prof_tuck_r)
                        } else {
                            (&prof_hips_sit_l, &prof_tuck_l)
                        };
                        let tris = &tile_geom[&tile].1;
                        let hips_at = |c: f32| -> Vec<[f32; 2]> {
                            // Upper hemisphere (`theta <= 0`) matches `tuck-back`'s `prof_at(c)`
                            // bit-for-bit (`prof_back0 == hips_src` for `theta <= 0`); lower
                            // hemisphere stays smoothly anchored to `hips_src` (never inflating
                            // to `prof_sit_r`) before compressing upward behind `tuck-back`.
                            let dst = blend_profile(hips_src, tuck_p, back_blend(c));
                            let bins = hips_src.len();
                            let mut scale_prof: Vec<f32> = (0..bins)
                                .map(|i| {
                                    let theta = -std::f32::consts::PI
                                        + (i as f32 + 0.5) * std::f32::consts::TAU / bins as f32;
                                    // Match `tuck-back` across the entire exposed upper/rear back;
                                    // never bulge outward on the lower belly or front chest (already
                                    // occluded by `bib`/`head`), avoiding collinear ear inversion.
                                    let hi = if theta > 0.0 || theta.cos() * s > 0.55 {
                                        1.0
                                    } else {
                                        1.35
                                    };
                                    (dst[i] / hips_src[i].max(1.0)).clamp(0.75, hi)
                                })
                                .collect();
                            for _ in 0..16 {
                                let prev = scale_prof.clone();
                                for i in 0..bins {
                                    scale_prof[i] = 0.25 * prev[(i + bins - 1) % bins]
                                        + 0.50 * prev[i]
                                        + 0.25 * prev[(i + 1) % bins];
                                }
                            }
                            let tuck_belly = ((c - 0.10) / 0.37).clamp(0.0, 1.0);
                            let all_inset = ((c - 0.30) / 0.17).clamp(0.0, 1.0);
                            let pos: Vec<[f32; 2]> = (0..n)
                                .map(|i| {
                                    let lx = verts[i][0] + yaw_off[i][0] + sit_off[i][0];
                                    let ly = verts[i][1] + yaw_off[i][1] + sit_off[i][1];
                                    let rx = lx - pivot_local[0];
                                    let ry = ly - pivot_local[1];
                                    if rx.hypot(ry) < 1e-4 {
                                        return [lx, ly];
                                    }
                                    let theta = ry.atan2(rx);
                                    let base_scale = sample_radial(&scale_prof, theta);
                                    let mut dx = rx * base_scale;
                                    let mut dy = ry * base_scale;
                                    // Compress only the lower belly (`dy > 0`) upward behind
                                    // `tuck-back` + `haunch` with a C1-smooth strictly monotonic
                                    // curve (`d(dy_out)/d(dy) = 1` at `dy = 0`, `> 0.22` everywhere)
                                    // so the upper back (`dy <= 0`) matches `tuck-back` identically
                                    // with zero crease at `dy = 0` and positive winding everywhere.
                                    if dy > 0.0 {
                                        let sp = (dy * dy) / (dy + 2.0);
                                        dy -= 0.74 * tuck_belly * sp;
                                    }
                                    // Once `tuck-back` covers the entire back (`0.38..0.45`),
                                    // gently inset `hips` isotropically inside `tuck-back`.
                                    let inset_s = 1.0 - 0.24 * all_inset;
                                    dx *= inset_s;
                                    dy *= inset_s;
                                    [pivot_local[0] + dx, pivot_local[1] + dy]
                                })
                                .collect();
                            delta_from_base(&verts, &yaw_off, &sit_off, &pos)
                        };
                        let d_18 = hips_at(0.18);
                        let d_30 = hips_at(0.30);
                        let d_38 = hips_at(0.38);
                        let d_42 = hips_at(0.42);
                        let d_end = hips_at(0.47);
                        for (tag, k) in [
                            ("0.18", &d_18),
                            ("0.30", &d_30),
                            ("0.38", &d_38),
                            ("0.42", &d_42),
                            ("0.47", &d_end),
                        ] {
                            let combined: Vec<[f32; 2]> = (0..n)
                                .map(|i| [sit_off[i][0] + k[i][0], sit_off[i][1] + k[i][1]])
                                .collect();
                            assert_positive_winding(
                                &format!("{id}@curl={tag}"),
                                &verts,
                                tris,
                                &yaw_off,
                                &combined,
                            );
                        }
                        attach_curl(
                            mesh,
                            vec![
                                (0.0, zero_offsets(n)),
                                (0.18, d_18),
                                (0.30, d_30),
                                (0.38, d_38),
                                (0.42, d_42),
                                (0.47, d_end.clone()),
                                (1.0, d_end.clone()),
                                (2.15, d_end),
                            ],
                        );
                    }
                    "haunch" => {
                        // Sink `haunch` down and forward under the belly instead of shrinking it to
                        // a point: vertices past a chord near its seated bottom are clamped onto it,
                        // so the hidden part has zero area and the dome never leaves the rump.
                        // Use smoothstep easing so the upper dome decelerates smoothly as it slips
                        // behind `tuck-tail` instead of popping at peak quadratic speed near 0.85.
                        let bottom = handoff_pos.iter().fold(f32::MIN, |m, p| m.max(p[1]));
                        let top = handoff_pos.iter().fold(f32::MAX, |m, p| m.min(p[1]));
                        let sunk = |u: f32| -> Vec<[f32; 2]> {
                            let chord = bottom - HAUNCH_CHORD_INSET * u;
                            let d = (chord - top) * u;
                            handoff_pos
                                .iter()
                                .map(|&[x, y]| {
                                    [x + s * HAUNCH_TUCK_FORWARD * u, (y + d).min(chord)]
                                })
                                .collect()
                        };
                        let mut keys = vec![(0.0, zero_offsets(n)), (0.34, handoff_delta)];
                        for i in 1..=HAUNCH_SINK_STEPS {
                            let t = i as f32 / HAUNCH_SINK_STEPS as f32;
                            let u = 0.5 * t + 0.5 * (t * t * (3.0 - 2.0 * t));
                            let at = 0.34 + (HAUNCH_HIDE_CURL - 0.34) * t;
                            keys.push((at, delta_from_base(&verts, &yaw_off, &sit_off, &sunk(u))));
                        }
                        let hide = keys.last().unwrap().1.clone();
                        keys.push((1.0, hide.clone()));
                        keys.push((2.15, hide));
                        attach_curl(mesh, keys);
                    }
                    "hind-near-thigh" => {
                        // Shrink isotropically upward into the solid interior of `haunch` before
                        // `haunch` starts sinking at 0.34, reaching zero area at 0.42 before
                        // early-return at 0.44 with zero bottom-edge pop.
                        let anchor = [pivot_local[0] - 2.5 * s, pivot_local[1] + 2.5];
                        let scale_iso = |k: f32| -> Vec<[f32; 2]> {
                            handoff_pos
                                .iter()
                                .map(|&[x, y]| {
                                    [
                                        anchor[0] + (x - anchor[0]) * k,
                                        anchor[1] + (y - anchor[1]) * k,
                                    ]
                                })
                                .collect()
                        };
                        let k_30 = delta_from_base(&verts, &yaw_off, &sit_off, &scale_iso(0.56));
                        let k_37 = delta_from_base(&verts, &yaw_off, &sit_off, &scale_iso(0.22));
                        let hide_delta =
                            delta_from_base(&verts, &yaw_off, &sit_off, &scale_iso(0.0));
                        attach_curl(
                            mesh,
                            vec![
                                (0.0, zero_offsets(n)),
                                (0.20, handoff_delta),
                                (0.30, k_30),
                                (0.37, k_37),
                                (0.42, hide_delta.clone()),
                                (1.0, hide_delta.clone()),
                                (2.15, hide_delta),
                            ],
                        );
                    }
                    _ => unreachable!(),
                }
            }
            "puppet:chest-r" | "puppet:chest-l" => {
                // Smoothly collapse standing/seated chest behind opaque white `bib` before 0.42.
                let is_right = id.ends_with("-r");
                let yaw_at = if is_right { 45.0 } else { -45.0 };
                let yaw_off = eval_track(mesh, "yaw", yaw_at, n);
                let sit_off = eval_track(mesh, "sit", 1.0, n);
                let hide = vec![[cx, cy]; n];
                let off_hide = delta_from_base(&verts, &yaw_off, &sit_off, &hide);
                attach_curl(
                    mesh,
                    vec![
                        (0.0, zero_offsets(n)),
                        (0.16, zero_offsets(n)),
                        (0.40, off_hide.clone()),
                        (1.0, off_hide.clone()),
                        (2.15, off_hide),
                    ],
                );
            }
            "puppet:bib" => {
                // Warp cat-sit-chest onto rounded cat-tuck-bib at Loaf (curl = 1.0), stay full
                // width through curl = 1.45 so cheek-pillow forepaws stay connected while stepping,
                // then tuck cleanly behind the lowered sleeping head by curl = 1.92..2.15.
                let zero = zero_offsets(n);
                let loaf_des: Vec<[f32; 2]> = verts
                    .iter()
                    .map(|&[vx, vy]| {
                        let dx = vx - 9.0;
                        let dy = vy - 9.0;
                        let theta = dy.atan2(dx);
                        let r_norm = dx.hypot(dy) / sample_radial(&bib_src, theta).max(0.5);
                        let r_dst = r_norm * sample_radial(&bib_dst, theta);
                        [cx + r_dst * theta.cos(), cy + r_dst * theta.sin()]
                    })
                    .collect();
                let off_loaf = delta_from_base(&verts, &zero, &zero, &loaf_des);
                let mid_des: Vec<[f32; 2]> = loaf_des
                    .iter()
                    .map(|&[x, y]| [cx + (x - cx) * 0.76, cy - 1.4 + (y - cy) * 0.65])
                    .collect();
                let off_mid = delta_from_base(&verts, &zero, &zero, &mid_des);
                let sleep_des = vec![[cx, cy - 3.5]; n];
                let off_sleep = delta_from_base(&verts, &zero, &zero, &sleep_des);
                attach_curl(
                    mesh,
                    vec![
                        (0.0, zero_offsets(n)),
                        (1.0, off_loaf.clone()),
                        (1.48, off_loaf),
                        (1.66, off_mid),
                        (1.82, off_sleep.clone()),
                        (2.0, off_sleep.clone()),
                        (2.15, off_sleep),
                    ],
                );
            }
            "puppet:fore-near-upper" | "puppet:fore-far-upper" => {
                // Stay visible while walking paws forward, then fold upward into the shoulder
                // behind the collar/head as the chest settles onto the floor.
                let part = mesh["part"].as_str().unwrap();
                let (orig_r, piv_r) = part_origin_pivot(art, part);
                let p_local = [cx, piv_r[1] - orig_r[1]];
                let sit1 = eval_track(mesh, "sit", 1.0, n);
                let zero = zero_offsets(n);
                let hide = vec![p_local; n];
                let off_hide = delta_from_base(&verts, &zero, &sit1, &hide);
                attach_curl(
                    mesh,
                    vec![
                        (0.0, zero_offsets(n)),
                        (0.35, zero_offsets(n)),
                        (0.88, off_hide.clone()),
                        (1.0, off_hide.clone()),
                        (2.0, off_hide.clone()),
                        (2.15, off_hide),
                    ],
                );
            }
            "puppet:fore-near-fore" | "puppet:fore-far-fore" => {
                // Slide downward into the wrist/paw (hidden behind white `fore-*-paw`) rather than
                // collapsing to the exposed elbow on the white bib, eliminating chest flecks.
                let part = mesh["part"].as_str().unwrap();
                let (orig_r, piv_r) = part_origin_pivot(art, part);
                let p_wrist = [cx, (piv_r[1] - orig_r[1]) + 2.5];
                let sit1 = eval_track(mesh, "sit", 1.0, n);
                let zero = zero_offsets(n);
                let hide = vec![p_wrist; n];
                let off_hide = delta_from_base(&verts, &zero, &sit1, &hide);
                attach_curl(
                    mesh,
                    vec![
                        (0.0, zero_offsets(n)),
                        (0.35, zero_offsets(n)),
                        (0.88, off_hide.clone()),
                        (1.0, off_hide.clone()),
                        (2.0, off_hide.clone()),
                        (2.15, off_hide),
                    ],
                );
            }
            "puppet:hind-near-shin" => {
                // Collapse completely behind the still-full `hind-near-paw` before the paw tucks,
                // so zero white shin flecks ever peek underneath the hip.
                let part = mesh["part"].as_str().unwrap();
                let (orig_r, piv_r) = part_origin_pivot(art, part);
                let p_local = [cx, piv_r[1] - orig_r[1]];
                let sit1 = eval_track(mesh, "sit", 1.0, n);
                let zero = zero_offsets(n);
                let hide = vec![p_local; n];
                let off_hide = delta_from_base(&verts, &zero, &sit1, &hide);
                attach_curl(
                    mesh,
                    vec![
                        (0.0, zero_offsets(n)),
                        (0.14, off_hide.clone()),
                        (1.0, off_hide.clone()),
                        (2.15, off_hide),
                    ],
                );
            }
            "puppet:hind-near-paw" => {
                // Shrink uniformly into the underside of the belly/haunch along the ground line
                // over curl = 0.04..0.26 with a gentle ease-out near 0.26 so Exit never pops out
                // from behind the forepaw/haunch in 1 frame.
                let sit1 = eval_track(mesh, "sit", 1.0, n);
                let zero = zero_offsets(n);
                let anchor = [cx, h - 1.5];
                let scale_paw = |k: f32| -> Vec<[f32; 2]> {
                    let des: Vec<[f32; 2]> = verts
                        .iter()
                        .zip(&sit1)
                        .map(|(&v, &s1)| {
                            let x = v[0] + s1[0];
                            let y = v[1] + s1[1];
                            [
                                anchor[0] + (x - anchor[0]) * k,
                                anchor[1] + (y - anchor[1]) * k,
                            ]
                        })
                        .collect();
                    delta_from_base(&verts, &zero, &sit1, &des)
                };
                let off_16 = scale_paw(0.48);
                let off_22 = scale_paw(0.18);
                let off_hide = scale_paw(0.0);
                attach_curl(
                    mesh,
                    vec![
                        (0.0, zero_offsets(n)),
                        (0.04, zero_offsets(n)),
                        (0.16, off_16),
                        (0.22, off_22),
                        (0.26, off_hide.clone()),
                        (1.0, off_hide.clone()),
                        (2.15, off_hide),
                    ],
                );
            }
            _ => {}
        }
    }

    // 2. Append approved tabby back & sleep-fold layers for BOTH Right and Left facings
    // (Left Sleep mirrors `cat-sleep-back` and `cat-sleep-fold` via X-mirrored shape keys +
    // reversed triangle winding, avoiding any yaw=0 front-view pass and adding zero atlas tiles).
    let push_hips_layer_tris =
        |meshes: &mut Vec<Value>,
         id: &str,
         tile: &str,
         verts: &[[f32; 2]],
         tris: &[[u16; 3]],
         curl_keys: Vec<(f32, Vec<[f32; 2]>)>| {
            let n = verts.len();
            let mut entry = Map::new();
            entry.insert("id".into(), json!(id));
            entry.insert("tile".into(), json!(tile));
            entry.insert("part".into(), json!("hips"));
            entry.insert("vertices".into(), json!(verts));
            entry.insert("triangles".into(), json!(tris));
            entry.insert("weights".into(), json!(vec![vec![("hips", 1.0)]; n]));
            entry.insert(
                "shapeKeys".into(),
                Value::Array(vec![shape_track("curl", curl_keys)]),
            );
            meshes.push(Value::Object(entry));
        };

    // Warps a back tile from `src_prof` onto `dst_prof` around `center` in tile-local space
    // (with optional X-mirror and dorsal stripe angular alignment), returning shape-key offsets.
    let radial_warp_back = |verts: &[[f32; 2]],
                            w: f32,
                            center: [f32; 2],
                            mirror_x: bool,
                            src_prof: &[f32],
                            dst_prof: &[f32],
                            stripe_knots: Option<&[(f32, f32)]>|
     -> Vec<[f32; 2]> {
        key_offsets(verts, |[vx, vy]| {
            let sx = if mirror_x { w - vx } else { vx };
            let dx = sx - center[0];
            let dy = vy - center[1];
            let r = dx.hypot(dy);
            if r < 1e-4 {
                return center;
            }
            let theta = dy.atan2(dx);
            let theta_dst = match stripe_knots {
                Some(knots) => remap_angle_rad(theta, knots),
                None => theta,
            };
            let r_s = sample_radial(src_prof, theta).max(0.5);
            let r_d = sample_radial(dst_prof, theta_dst).max(0.5);
            let r_new = r * (r_d / r_s);
            [
                center[0] + r_new * theta_dst.cos(),
                center[1] + r_new * theta_dst.sin(),
            ]
        })
    };

    // Measured stripe alignment knots at inner (`r = 0.76`) and outer (`r = 0.94`) stripe radii
    // (degrees of `phi_O = atan2(-dx * s, -dy)` around `O_hips = [+5.5 * s, +9.0]`) so both backs
    // share exact 1:1 stripe positions along the entire radial length across `1.48..1.94`.
    const TUCK_R_O_STR_IN: [(f32, f32); 4] =
        [(0.0, 0.0), (27.5, 25.65), (43.0, 43.4), (80.0, 80.0)];
    const TUCK_R_O_STR_OUT: [(f32, f32); 4] =
        [(0.0, 0.0), (26.8, 27.15), (44.5, 46.0), (80.0, 80.0)];
    const SLEEP_R_O_STR_IN: [(f32, f32); 4] =
        [(0.0, 0.0), (23.8, 25.65), (43.8, 43.4), (80.0, 80.0)];
    const SLEEP_R_O_STR_OUT: [(f32, f32); 4] =
        [(0.0, 0.0), (27.5, 27.15), (47.5, 46.0), (80.0, 80.0)];
    const TUCK_L_O_STR_IN: [(f32, f32); 4] = [(0.0, 0.0), (30.8, 27.3), (45.2, 44.5), (80.0, 80.0)];
    const TUCK_L_O_STR_OUT: [(f32, f32); 4] =
        [(0.0, 0.0), (29.8, 28.65), (48.5, 48.0), (80.0, 80.0)];
    const SLEEP_L_O_STR_IN: [(f32, f32); 4] =
        [(0.0, 0.0), (23.8, 27.3), (43.8, 44.5), (80.0, 80.0)];
    const SLEEP_L_O_STR_OUT: [(f32, f32); 4] =
        [(0.0, 0.0), (27.5, 28.65), (47.5, 48.0), (80.0, 80.0)];

    let remap_angle_radial = |phi_rad: f32,
                              r_norm: f32,
                              knots_in: &[(f32, f32); 4],
                              knots_out: &[(f32, f32); 4],
                              weight: f32|
     -> f32 {
        if weight <= 1e-4 {
            return phi_rad;
        }
        let tr = ((r_norm - 0.76) / (0.94 - 0.76)).clamp(0.0, 1.0);
        let mut blended = [(0.0f32, 0.0f32); 4];
        for i in 0..4 {
            blended[i] = (
                knots_in[i].0 + (knots_out[i].0 - knots_in[i].0) * tr,
                knots_in[i].1 + (knots_out[i].1 - knots_in[i].1) * tr,
            );
        }
        let dst = remap_angle_rad(phi_rad, &blended);
        phi_rad + (dst - phi_rad) * weight
    };

    let wrap_deg = |mut a: f32| -> f32 {
        while a > 180.0 {
            a -= 360.0;
        }
        while a < -180.0 {
            a += 360.0;
        }
        a
    };

    type RadialStripeKnots<'a> = (&'a [(f32, f32); 4], &'a [(f32, f32); 4], f32);
    type SleepPolarMesh = (Vec<[f32; 2]>, Vec<[u16; 3]>, Vec<f32>, Vec<f32>, Vec<bool>);

    // Warps a back tile around the cheek/tail-occluded origin `O_hips = [+5.5 * s, +9.0]` from
    // `src_prof` onto `dst_prof` with radius-matched `phi_O` stripe alignment.
    let radial_warp_o = |verts: &[[f32; 2]],
                         origin: [f32; 2],
                         s: f32,
                         src_prof: &[f32],
                         dst_prof: &[f32],
                         stripe_knots: Option<RadialStripeKnots<'_>>|
     -> Vec<[f32; 2]> {
        key_offsets(verts, |[vx, vy]| {
            let dx = vx - origin[0];
            let dy = vy - origin[1];
            let r = dx.hypot(dy);
            if r < 1e-4 {
                return origin;
            }
            let theta = dy.atan2(dx);
            let r_s = sample_radial(src_prof, theta).max(0.5);
            let r_norm = r / r_s;
            let phi_rad = (-dx * s).atan2(-dy);
            let phi_dst = match stripe_knots {
                Some((k_in, k_out, w)) => remap_angle_radial(phi_rad, r_norm, k_in, k_out, w),
                None => phi_rad,
            };
            let theta_dst = (-phi_dst.cos()).atan2(-s * phi_dst.sin());
            let r_d = sample_radial(dst_prof, theta_dst).max(0.5);
            let r_new = r * (r_d / r_s);
            [
                origin[0] - s * r_new * phi_dst.sin(),
                origin[1] - r_new * phi_dst.cos(),
            ]
        })
    };

    // Builds a deterministic structured polar-ring mesh around `origin` for `cat-sleep-back`
    // with 13 opaque rings spanning `r_norm in [0, 1]` plus 1 outer AA gutter ring so every
    // opaque pixel stays strictly inside the shared silhouette (zero outer halo at roll start).
    let build_sleep_polar_mesh = |tile: &str, origin: [f32; 2]| -> SleepPolarMesh {
        let [bx, by, bw, bh] = box_u(tile);
        let alpha_px = sheets.tile_alpha(bx, by, bw, bh);
        let (tw, th) = (bw * SCALE, bh * SCALE);
        let mut alphas_deg: Vec<f32> = Vec::new();
        let mut a = -180.0f32;
        while a <= 48.0 + 1e-3 {
            alphas_deg.push(a);
            a += 12.0;
        }
        a = 52.0;
        while a <= 152.0 + 1e-3 {
            alphas_deg.push(a);
            a += 4.0;
        }
        for deg in [160.0f32, 170.0, 180.0] {
            alphas_deg.push(deg);
        }
        let n_rays = alphas_deg.len();
        const RING_FRACS: &[f32] = &[
            0.0, 0.14, 0.28, 0.40, 0.48, 0.56, 0.64, 0.72, 0.79, 0.85, 0.91, 0.96, 1.00,
        ];
        let n_rings = RING_FRACS.len() + 1;

        let mut r_ray = vec![1.0f32; n_rays];
        let mut painted_pts: Vec<[f32; 2]> = Vec::new();
        for py in 0..th {
            let y = (py as f32 + 0.5) / SCALE as f32;
            for px in 0..tw {
                if alpha_px[py * tw + px] == 0 {
                    continue;
                }
                let x = (px as f32 + 0.5) / SCALE as f32;
                painted_pts.push([x, y]);
            }
        }
        let ray_dir = |alpha_deg: f32| -> [f32; 2] {
            let phi = wrap_deg(alpha_deg + SLEEP_PHI_HIDE_DEG).to_radians();
            [-phi.sin(), -phi.cos()]
        };
        let mut ray_max_step = vec![12.0f32; n_rays];
        for i in 0..n_rays {
            let dl = if i > 0 {
                alphas_deg[i] - alphas_deg[i - 1]
            } else {
                12.0
            };
            let dr = if i + 1 < n_rays {
                alphas_deg[i + 1] - alphas_deg[i]
            } else {
                12.0
            };
            ray_max_step[i] = dl.max(dr);
        }
        for &[px, py] in &painted_pts {
            let dx = px - origin[0];
            let dy = py - origin[1];
            let r = dx.hypot(dy);
            let phi_deg = (-dx).atan2(-dy).to_degrees();
            let a_deg = wrap_deg(phi_deg - SLEEP_PHI_HIDE_DEG);
            for i in 0..n_rays {
                let mut diff = (a_deg - alphas_deg[i]).abs();
                if diff > 180.0 {
                    diff = 360.0 - diff;
                }
                if diff <= ray_max_step[i] * 1.15 && r > r_ray[i] {
                    r_ray[i] = r;
                }
            }
        }
        let margin_pt = (MIN_ALPHA_MARGIN_PX + 0.45) / SCALE as f32;
        for i in 0..n_rays {
            let half_rad = (ray_max_step[i] * 0.5).to_radians();
            let chord_boost = 1.0 / half_rad.cos().max(0.8);
            let mut r = r_ray[i] * chord_boost + margin_pt;
            let d = ray_dir(alphas_deg[i]);
            let min_x = -MAX_GUTTER_PT;
            let max_x = bw as f32 + MAX_GUTTER_PT;
            let min_y = -MAX_GUTTER_PT;
            let max_y = bh as f32 + MAX_GUTTER_PT;
            if d[0] < -1e-5 {
                r = r.min((min_x - origin[0]) / d[0]);
            } else if d[0] > 1e-5 {
                r = r.min((max_x - origin[0]) / d[0]);
            }
            if d[1] < -1e-5 {
                r = r.min((min_y - origin[1]) / d[1]);
            } else if d[1] > 1e-5 {
                r = r.min((max_y - origin[1]) / d[1]);
            }
            r_ray[i] = r.max(1.0);
        }
        let r_seam = r_ray[0].max(r_ray[n_rays - 1]);
        r_ray[0] = r_seam;
        r_ray[n_rays - 1] = r_seam;

        let mut verts: Vec<[f32; 2]> = Vec::with_capacity(n_rays * n_rings);
        let mut v_alpha: Vec<f32> = Vec::with_capacity(n_rays * n_rings);
        let mut v_rnorm: Vec<f32> = Vec::with_capacity(n_rays * n_rings);
        let mut v_is_gutter: Vec<bool> = Vec::with_capacity(n_rays * n_rings);
        for i in 0..n_rays {
            let d = ray_dir(alphas_deg[i]);
            let theta_r = d[1].atan2(d[0]);
            let r_prof = sample_radial(&prof_sleep_o_r, theta_r).max(0.5);
            let r_op = r_prof.min(r_ray[i] - 0.04).max(0.5);
            for &frac in RING_FRACS {
                let r = r_op * frac;
                let p = [round2(origin[0] + d[0] * r), round2(origin[1] + d[1] * r)];
                verts.push(p);
                v_alpha.push(alphas_deg[i]);
                v_rnorm.push(r / r_prof);
                v_is_gutter.push(false);
            }
            let p_gut = [
                round2(origin[0] + d[0] * r_ray[i]),
                round2(origin[1] + d[1] * r_ray[i]),
            ];
            verts.push(p_gut);
            v_alpha.push(alphas_deg[i]);
            v_rnorm.push(r_ray[i] / r_prof);
            v_is_gutter.push(true);
        }
        let vid = |ri: usize, rj: usize| -> u16 { (ri * n_rings + rj) as u16 };
        let mut tris: Vec<[u16; 3]> = Vec::with_capacity((n_rays - 1) * (n_rings - 1) * 2);
        for i in 0..(n_rays - 1) {
            for j in 0..(n_rings - 1) {
                let a0 = vid(i, j);
                let a1 = vid(i, j + 1);
                let b0 = vid(i + 1, j);
                let b1 = vid(i + 1, j + 1);
                tris.push([b0, b1, a1]);
                tris.push([b0, a1, a0]);
            }
        }
        let zero = zero_offsets(verts.len());
        assert_positive_winding("polar:cat-sleep-back@rest", &verts, &tris, &zero, &zero);
        let offsets = [
            [0.0, 0.0],
            [-MIN_ALPHA_MARGIN_PX / SCALE as f32, 0.0],
            [MIN_ALPHA_MARGIN_PX / SCALE as f32, 0.0],
            [0.0, -MIN_ALPHA_MARGIN_PX / SCALE as f32],
            [0.0, MIN_ALPHA_MARGIN_PX / SCALE as f32],
        ];
        for &[cx, cy] in &painted_pts {
            for [ox, oy] in offsets {
                let p = [cx + ox, cy + oy];
                let hit = tris.iter().any(|&[a, b, c]| {
                    point_in_triangle(p, verts[a as usize], verts[b as usize], verts[c as usize])
                });
                assert!(
                    hit,
                    "polar sleep-back missed pixel ({cx:.2},{cy:.2}) + ({ox:.2},{oy:.2})"
                );
            }
        }
        (verts, tris, v_alpha, v_rnorm, v_is_gutter)
    };

    // Smooth monotone clamp of `x in [0, 1]` onto `[lead, 1]` (exact zero area at `lead = 1`,
    // exact identity at `lead = 0`, exact 1:1 on `x > lead + 0.03`, ~0 width on `x < lead - 0.03`).
    let smooth_max_unit = |x: f32, lead: f32, k_base: f32| -> f32 {
        if lead >= 1.0 - 1e-5 {
            return 1.0;
        }
        if lead <= 1e-5 {
            return x;
        }
        let k = k_base * (std::f32::consts::PI * lead).sin().max(0.0).powf(0.35);
        let sm = |v: f32| 0.5 * (v + lead + ((v - lead).powi(2) + k * k).sqrt());
        let m0 = sm(0.0);
        let m1 = sm(1.0);
        let denom = (m1 - m0).max(1e-6);
        lead + (1.0 - lead) * ((sm(x) - m0) / denom)
    };

    // Progressively reveals `puppet:sleep-back` / `puppet:sleep-back-l` concentrically inward
    // from the exact `r_norm = 1.0` outer back rim (`roll_u: 0 -> 1`) along locked stripe-matched
    // rays around `O_hips = [+5.5 * s, +9.0]`, keeping the outer AA gutter ring collapsed until
    // reveal begins so zero outer halo ever appears.
    let wipe_sleep_back = |verts: &[[f32; 2]],
                           v_alpha: &[f32],
                           v_rnorm: &[f32],
                           v_is_gutter: &[bool],
                           origin: [f32; 2],
                           s: f32,
                           dst_prof: &[f32],
                           stripe_knots: Option<RadialStripeKnots<'_>>,
                           roll_u: f32|
     -> Vec<[f32; 2]> {
        let r_lead = 1.0 - roll_u;
        let gut_open = smoothstep(0.0, 0.08, roll_u);
        (0..verts.len())
            .map(|vi| {
                let [vx, vy] = verts[vi];
                let a_deg = v_alpha[vi];
                let rn = v_rnorm[vi];
                let phi_rad = wrap_deg(a_deg + SLEEP_PHI_HIDE_DEG).to_radians();
                let phi_dst = match stripe_knots {
                    Some((k_in, k_out, w)) => {
                        remap_angle_radial(phi_rad, rn.min(1.0), k_in, k_out, w)
                    }
                    None => phi_rad,
                };
                let theta_dst = (-phi_dst.cos()).atan2(-s * phi_dst.sin());
                let r_d = sample_radial(dst_prof, theta_dst).max(0.5);
                let r_out = if v_is_gutter[vi] {
                    let base_edge = rn.min(1.0);
                    base_edge + (rn - base_edge) * gut_open
                } else {
                    smooth_max_unit(rn.min(1.0), r_lead, 0.035)
                };
                let r_new = r_out * r_d;
                let target = [
                    origin[0] - s * r_new * phi_dst.sin(),
                    origin[1] - r_new * phi_dst.cos(),
                ];
                round2_pt([target[0] - vx, target[1] - vy])
            })
            .collect()
    };

    // Once `curl >= 1.76`, `r_lead < 0.40` so `sleep-back` already covers 100% of the stripe band
    // (`r in [0.76, 0.94]`); gently relax the stripe alignment nudge back to `0` by `curl = 2.00`
    // so `1.94..2.00` has zero sudden stripe shift into exact Sleep rest.
    let sleep_stripe_weight = |c: f32| -> f32 { 1.0 - smoothstep(1.76, 2.00, c) };

    // Rolls `tuck-back` out smoothly from behind the head/collar along the shared upper-back
    // contour over `roll_u = 0..1` (`curl = TUCK_ROLL_START..TUCK_ROLL_END`), then unfolds the
    // occluded lower rump & belly behind the opaque `haunch` and `bib` over `unfold_u = 0..1`.
    let roll_tuck_back = |verts: &[[f32; 2]],
                          seam: [f32; 2],
                          s: f32,
                          prof_tuck: &[f32],
                          prof_dst: &[f32],
                          roll_u: f32,
                          unfold_u: f32|
     -> Vec<[f32; 2]> {
        let shift = (TUCK_PHI_SPLIT_DEG - TUCK_PHI_START_DEG) * (1.0 - roll_u);
        let phi_lead = TUCK_PHI_SPLIT_DEG - shift;
        let theta_of = |phi_deg: f32| -> f32 {
            let pr = phi_deg.to_radians();
            (-pr.cos()).atan2(-s * pr.sin())
        };
        let compress_front = |phi_raw: f32| -> (f32, f32) {
            if phi_raw >= 0.0 {
                (phi_raw, 1.0)
            } else {
                let phi_c = -22.0 * (1.0 - (phi_raw / 22.0).exp());
                let hide = (-phi_raw / 35.0).clamp(0.0, 1.0);
                (phi_c, 1.0 - 0.35 * hide)
            }
        };
        let pt_at = |phi_deg: f32, r_val: f32| -> [f32; 2] {
            let pr = phi_deg.to_radians();
            [seam[0] - s * r_val * pr.sin(), seam[1] - r_val * pr.cos()]
        };
        key_offsets(verts, |[vx, vy]| {
            let dx = vx - seam[0];
            let dy = vy - seam[1];
            let r = dx.hypot(dy);
            if r < 1e-4 {
                return seam;
            }
            let theta = dy.atan2(dx);
            let r_norm = r / sample_radial(prof_tuck, theta).max(0.5);
            let r_full = r_norm * sample_radial(prof_dst, theta).max(0.5);
            let full = [
                seam[0] + r_full * theta.cos(),
                seam[1] + r_full * theta.sin(),
            ];
            if roll_u >= 1.0 && unfold_u >= 1.0 {
                return full;
            }
            let fx = dx * s;
            let phi = (-fx).atan2(-dy).to_degrees();
            let rolled = if (-30.0..=TUCK_PHI_SPLIT_DEG).contains(&phi) {
                let (phi_new, r_scale) = compress_front(phi - shift);
                let r_cap = sample_radial(prof_dst, theta_of(phi_new)).max(0.5);
                pt_at(phi_new, r_norm * r_cap * r_scale)
            } else if phi > TUCK_PHI_SPLIT_DEG {
                let w = (1.0 - (phi - TUCK_PHI_SPLIT_DEG) / 64.0).clamp(0.0, 1.0);
                let r_cap = sample_radial(prof_dst, theta_of(phi_lead)).max(0.5);
                pt_at(phi_lead, r_norm * r_cap * w)
            } else {
                let (phi_edge, r_scale) = compress_front(-30.0 - shift);
                let w = (1.0 - (-30.0 - phi) / 80.0).clamp(0.0, 1.0);
                let r_cap = sample_radial(prof_dst, theta_of(phi_edge)).max(0.5);
                pt_at(phi_edge, r_norm * r_cap * r_scale * w)
            };
            if unfold_u <= 0.0 {
                rolled
            } else {
                [
                    rolled[0] + (full[0] - rolled[0]) * unfold_u,
                    rolled[1] + (full[1] - rolled[1]) * unfold_u,
                ]
            }
        })
    };

    // `puppet:tuck-back-r` (`cat-tuck-back`, 42x30):
    // - curl = 0.00..0.14: hidden behind head/collar (skipped by `emit_layer` for curl <= 0.14)
    // - curl = 0.14..0.42: rolls smoothly out from behind head along exact shared hips contour
    // - curl = 0.42..0.48: unfolds occluded rump/belly behind opaque haunch/bib; hips exits at 0.48
    // - curl = 1.00: exact rest `cat-tuck-back` (zero offsets -> back_rgb = 0.0)
    // - curl = 1.48..1.94: exact shared `O_hips` contour + aligned stripes under `puppet:sleep-back`
    // - curl = 2.00: exact `prof_sleep_o_r` (not drawn; provides matching C1 slope across 1.94)
    {
        let tile = "cat-tuck-back";
        let (verts, tris, _) = &tile_geom[tile];
        let n = verts.len();
        let zero = zero_offsets(n);
        let seam = [20.0f32, 14.5f32];
        let prof_at = |c: f32| blend_profile(&prof_back0_r, &prof_tuck_r, back_blend(c));
        let at_start = roll_tuck_back(
            verts,
            seam,
            1.0,
            &prof_tuck_r,
            &prof_at(TUCK_ROLL_START),
            0.0,
            0.0,
        );
        let mut curl_keys = vec![(0.0, at_start.clone()), (TUCK_ROLL_START, at_start)];
        for i in 1..=TUCK_ROLL_STEPS {
            let t = i as f32 / TUCK_ROLL_STEPS as f32;
            let u = 0.4 * t + 0.6 * t * t * (3.0 - 2.0 * t);
            let c = TUCK_ROLL_START + (TUCK_ROLL_END - TUCK_ROLL_START) * t;
            curl_keys.push((
                c,
                roll_tuck_back(verts, seam, 1.0, &prof_tuck_r, &prof_at(c), u, 0.0),
            ));
        }
        let c_mid = 0.5 * (TUCK_ROLL_END + TUCK_UNFOLD_END);
        curl_keys.push((
            c_mid,
            roll_tuck_back(verts, seam, 1.0, &prof_tuck_r, &prof_at(c_mid), 1.0, 0.5),
        ));
        let at_unfold = radial_warp_back(
            verts,
            42.0,
            seam,
            false,
            &prof_tuck_r,
            &prof_at(TUCK_UNFOLD_END),
            None,
        );
        let at_76 = radial_warp_back(verts, 42.0, seam, false, &prof_tuck_r, &prof_at(0.76), None);
        let at_108 = key_offsets(verts, |[vx, vy]| {
            let top_w = (1.0 - vy / 28.0).clamp(0.0, 1.0).powf(1.5);
            [vx, vy - 0.35 * top_w]
        });
        let origin_o = [20.0f32 + SLEEP_ORIGIN_DX, 14.5 + SLEEP_ORIGIN_DY];
        let tuck_o_at = |c: f32| {
            let dst = blend_profile(&prof_tuck_o_r, &prof_sleep_o_r, sleep_profile_blend(c));
            radial_warp_o(
                verts,
                origin_o,
                1.0,
                &prof_tuck_o_r,
                &dst,
                Some((&TUCK_R_O_STR_IN, &TUCK_R_O_STR_OUT, sleep_stripe_weight(c))),
            )
        };
        let at_148 = tuck_o_at(SLEEP_ROLL_START);
        let at_162 = tuck_o_at(1.62);
        let at_176 = tuck_o_at(1.76);
        let at_194 = tuck_o_at(SLEEP_ROLL_END);
        let at_200 = tuck_o_at(2.00);
        for (tag, k) in [
            ("0.48", &at_unfold),
            ("0.76", &at_76),
            ("1.48", &at_148),
            ("1.76", &at_176),
            ("1.94", &at_194),
        ] {
            assert_positive_winding(&format!("puppet:tuck-back-r@{tag}"), verts, tris, &zero, k);
        }
        curl_keys.extend([
            (TUCK_UNFOLD_END, at_unfold),
            (0.76, at_76),
            (1.0, zero_offsets(n)),
            (1.08, at_108),
            (SLEEP_ROLL_START, at_148),
            (1.62, at_162),
            (1.76, at_176),
            (SLEEP_ROLL_END, at_194),
            (2.0, at_200.clone()),
            (2.15, at_200),
        ]);
        push_hips_layer_tris(meshes, "puppet:tuck-back-r", tile, verts, tris, curl_keys);
    }

    // `puppet:tuck-back-l` (`cat-left-tuck-back`, 31x30): exact Left mirror of `tuck-back-r`.
    {
        let tile = "cat-left-tuck-back";
        let (verts, tris, _) = &tile_geom[tile];
        let n = verts.len();
        let zero = zero_offsets(n);
        let seam = [10.0f32, 14.5f32];
        let prof_at = |c: f32| blend_profile(&prof_back0_l, &prof_tuck_l, back_blend(c));
        let at_start = roll_tuck_back(
            verts,
            seam,
            -1.0,
            &prof_tuck_l,
            &prof_at(TUCK_ROLL_START),
            0.0,
            0.0,
        );
        let mut curl_keys = vec![(0.0, at_start.clone()), (TUCK_ROLL_START, at_start)];
        for i in 1..=TUCK_ROLL_STEPS {
            let t = i as f32 / TUCK_ROLL_STEPS as f32;
            let u = 0.4 * t + 0.6 * t * t * (3.0 - 2.0 * t);
            let c = TUCK_ROLL_START + (TUCK_ROLL_END - TUCK_ROLL_START) * t;
            curl_keys.push((
                c,
                roll_tuck_back(verts, seam, -1.0, &prof_tuck_l, &prof_at(c), u, 0.0),
            ));
        }
        let c_mid = 0.5 * (TUCK_ROLL_END + TUCK_UNFOLD_END);
        curl_keys.push((
            c_mid,
            roll_tuck_back(verts, seam, -1.0, &prof_tuck_l, &prof_at(c_mid), 1.0, 0.5),
        ));
        let at_unfold = radial_warp_back(
            verts,
            31.0,
            seam,
            false,
            &prof_tuck_l,
            &prof_at(TUCK_UNFOLD_END),
            None,
        );
        let at_76 = radial_warp_back(verts, 31.0, seam, false, &prof_tuck_l, &prof_at(0.76), None);
        let at_108 = key_offsets(verts, |[vx, vy]| {
            let top_w = (1.0 - vy / 28.0).clamp(0.0, 1.0).powf(1.5);
            [vx, vy - 0.35 * top_w]
        });
        let origin_o = [10.0f32 - SLEEP_ORIGIN_DX, 14.5 + SLEEP_ORIGIN_DY];
        let tuck_o_at = |c: f32| {
            let dst = blend_profile(&prof_tuck_o_l, &prof_sleep_o_l, sleep_profile_blend(c));
            radial_warp_o(
                verts,
                origin_o,
                -1.0,
                &prof_tuck_o_l,
                &dst,
                Some((&TUCK_L_O_STR_IN, &TUCK_L_O_STR_OUT, sleep_stripe_weight(c))),
            )
        };
        let at_148 = tuck_o_at(SLEEP_ROLL_START);
        let at_162 = tuck_o_at(1.62);
        let at_176 = tuck_o_at(1.76);
        let at_194 = tuck_o_at(SLEEP_ROLL_END);
        let at_200 = tuck_o_at(2.00);
        for (tag, k) in [
            ("0.48", &at_unfold),
            ("0.76", &at_76),
            ("1.48", &at_148),
            ("1.76", &at_176),
            ("1.94", &at_194),
        ] {
            assert_positive_winding(&format!("puppet:tuck-back-l@{tag}"), verts, tris, &zero, k);
        }
        curl_keys.extend([
            (TUCK_UNFOLD_END, at_unfold),
            (0.76, at_76),
            (1.0, zero_offsets(n)),
            (1.08, at_108),
            (SLEEP_ROLL_START, at_148),
            (1.62, at_162),
            (1.76, at_176),
            (SLEEP_ROLL_END, at_194),
            (2.0, at_200.clone()),
            (2.15, at_200),
        ]);
        push_hips_layer_tris(meshes, "puppet:tuck-back-l", tile, verts, tris, curl_keys);
    }

    // `puppet:sleep-back` (`cat-sleep-back`, 49x30, Right facing):
    // - curl <= 1.48: collapsed to exact zero area on outer back rim (skipped by `emit_layer`)
    // - curl = 1.48..1.94: unfurls concentrically inward from the outer back rim along locked
    //   stripe-matched rays around cheek/tail-occluded `O_hips = [+5.5, +9.0]`, keeping inner
    //   dark shadow collapsed until reveal reaches it and outer AA gutter flush with `tuck-back`
    // - curl = 2.00: exact rest `cat-sleep-back` (zero offsets -> back_rgb = 0.0)
    // - curl = 2.15: `SleepSigh` inhale arch
    let sleep_origin_o = [24.5f32 + SLEEP_ORIGIN_DX, 15.33 + SLEEP_ORIGIN_DY];
    let sleep_origin_o_l = [24.5f32 - SLEEP_ORIGIN_DX, 15.33 + SLEEP_ORIGIN_DY];
    let (sleep_verts, sleep_tris, sleep_alphas, sleep_rnorm, sleep_is_gutter) =
        build_sleep_polar_mesh("cat-sleep-back", sleep_origin_o);
    {
        let tile = "cat-sleep-back";
        let verts = &sleep_verts;
        let tris = &sleep_tris;
        let n = verts.len();
        let zero = zero_offsets(n);
        let prof_at =
            |c: f32| blend_profile(&prof_tuck_o_r, &prof_sleep_o_r, sleep_profile_blend(c));
        let at_start = wipe_sleep_back(
            verts,
            &sleep_alphas,
            &sleep_rnorm,
            &sleep_is_gutter,
            sleep_origin_o,
            1.0,
            &prof_at(SLEEP_ROLL_START),
            Some((
                &SLEEP_R_O_STR_IN,
                &SLEEP_R_O_STR_OUT,
                sleep_stripe_weight(SLEEP_ROLL_START),
            )),
            0.0,
        );
        assert_positive_winding("puppet:sleep-back@1.48", verts, tris, &zero, &at_start);
        let mut curl_keys = vec![(0.0, at_start.clone()), (SLEEP_ROLL_START, at_start)];
        for i in 1..=SLEEP_ROLL_STEPS {
            let t = i as f32 / SLEEP_ROLL_STEPS as f32;
            let u = 0.15 * t + 0.85 * t * t * (3.0 - 2.0 * t);
            let c = SLEEP_ROLL_START + (SLEEP_ROLL_END - SLEEP_ROLL_START) * t;
            let k = wipe_sleep_back(
                verts,
                &sleep_alphas,
                &sleep_rnorm,
                &sleep_is_gutter,
                sleep_origin_o,
                1.0,
                &prof_at(c),
                Some((
                    &SLEEP_R_O_STR_IN,
                    &SLEEP_R_O_STR_OUT,
                    sleep_stripe_weight(c),
                )),
                u,
            );
            assert_positive_winding(&format!("puppet:sleep-back@{c:.3}"), verts, tris, &zero, &k);
            curl_keys.push((c, k));
        }
        let inhale = key_offsets(verts, |[vx, vy]| {
            let wy = -31.33 + vy;
            let top_w = (1.0 - (wy - (-30.5)) / 28.5).clamp(0.0, 1.0).powf(1.5);
            [vx, vy - 0.90 * top_w]
        });
        curl_keys.extend([(2.0, zero_offsets(n)), (2.15, inhale)]);
        push_hips_layer_tris(meshes, "puppet:sleep-back", tile, verts, tris, curl_keys);
    }

    // `puppet:sleep-back-l` (X-mirrored `cat-sleep-back`, 49x30, Left facing):
    // Keeps original atlas UV vertices, reverses triangle winding `[a, c, b]`, and puts
    // `local_x = 49.0 - vx` into the shape keys so Left Sleep is an exact horizontal mirror.
    {
        let tile = "cat-sleep-back";
        let verts = &sleep_verts;
        let tris_l = flip_tris(&sleep_tris);
        let n = verts.len();
        let zero = zero_offsets(n);
        let prof_at =
            |c: f32| blend_profile(&prof_tuck_o_l, &prof_sleep_o_l, sleep_profile_blend(c));
        let at_start = wipe_sleep_back(
            verts,
            &sleep_alphas,
            &sleep_rnorm,
            &sleep_is_gutter,
            sleep_origin_o_l,
            -1.0,
            &prof_at(SLEEP_ROLL_START),
            Some((
                &SLEEP_L_O_STR_IN,
                &SLEEP_L_O_STR_OUT,
                sleep_stripe_weight(SLEEP_ROLL_START),
            )),
            0.0,
        );
        assert_positive_winding("puppet:sleep-back-l@1.48", verts, &tris_l, &zero, &at_start);
        let mut curl_keys = vec![(0.0, at_start.clone()), (SLEEP_ROLL_START, at_start)];
        for i in 1..=SLEEP_ROLL_STEPS {
            let t = i as f32 / SLEEP_ROLL_STEPS as f32;
            let u = 0.15 * t + 0.85 * t * t * (3.0 - 2.0 * t);
            let c = SLEEP_ROLL_START + (SLEEP_ROLL_END - SLEEP_ROLL_START) * t;
            let k = wipe_sleep_back(
                verts,
                &sleep_alphas,
                &sleep_rnorm,
                &sleep_is_gutter,
                sleep_origin_o_l,
                -1.0,
                &prof_at(c),
                Some((
                    &SLEEP_L_O_STR_IN,
                    &SLEEP_L_O_STR_OUT,
                    sleep_stripe_weight(c),
                )),
                u,
            );
            assert_positive_winding(
                &format!("puppet:sleep-back-l@{c:.3}"),
                verts,
                &tris_l,
                &zero,
                &k,
            );
            curl_keys.push((c, k));
        }
        let at_200 = key_offsets(verts, |[vx, vy]| [49.0 - vx, vy]);
        let inhale = key_offsets(verts, |[vx, vy]| {
            let wy = -31.33 + vy;
            let top_w = (1.0 - (wy - (-30.5)) / 28.5).clamp(0.0, 1.0).powf(1.5);
            [49.0 - vx, vy - 0.90 * top_w]
        });
        assert_positive_winding("puppet:sleep-back-l@2.00", verts, &tris_l, &zero, &at_200);
        curl_keys.extend([(2.0, at_200), (2.15, inhale)]);
        push_hips_layer_tris(
            meshes,
            "puppet:sleep-back-l",
            tile,
            verts,
            &tris_l,
            curl_keys,
        );
    }

    // `puppet:sleep-fold` (`cat-sleep-fold`, 22x12, Right facing): tucked under-belly fold
    // behind the sleeping head/paws, opening smoothly over 1.60..1.82 behind `bib`/head while
    // `puppet:sleep-back` wipes progressively across the back (`1.48..1.94`).
    {
        let tile = "cat-sleep-fold";
        let (verts, tris, _) = &tile_geom[tile];
        let n = verts.len();
        let seam = [11.0f32, 6.0f32];
        let collapsed = front_unfold(verts, seam, 0.0, 0.50, [0.0, 0.0]);
        let curl_keys = vec![
            (0.0, collapsed.clone()),
            (1.60, collapsed),
            (1.72, front_unfold(verts, seam, 0.60, 0.84, [0.0, 0.0])),
            (1.82, zero_offsets(n)),
            (2.0, zero_offsets(n)),
            (2.15, zero_offsets(n)),
        ];
        push_hips_layer_tris(meshes, "puppet:sleep-fold", tile, verts, tris, curl_keys);
    }

    // `puppet:sleep-fold-l` (X-mirrored `cat-sleep-fold`, 22x12, Left facing).
    {
        let tile = "cat-sleep-fold";
        let (verts, tris, _) = &tile_geom[tile];
        let tris_l = flip_tris(tris);
        let n = verts.len();
        let zero = zero_offsets(n);
        let seam = [11.0f32, 6.0f32];
        let collapsed = front_unfold(verts, seam, 0.0, 0.50, [0.0, 0.0]);
        let unfold_l = |sx: f32, sy: f32| {
            key_offsets(verts, |[vx, vy]| {
                let mx = 22.0 - vx;
                [seam[0] + (mx - seam[0]) * sx, seam[1] + (vy - seam[1]) * sy]
            })
        };
        let at_200 = key_offsets(verts, |[vx, vy]| [22.0 - vx, vy]);
        assert_positive_winding("puppet:sleep-fold-l@2.00", verts, &tris_l, &zero, &at_200);
        let curl_keys = vec![
            (0.0, collapsed.clone()),
            (1.60, collapsed),
            (1.72, unfold_l(0.60, 0.84)),
            (1.82, at_200.clone()),
            (2.0, at_200.clone()),
            (2.15, at_200),
        ];
        push_hips_layer_tris(
            meshes,
            "puppet:sleep-fold-l",
            tile,
            verts,
            &tris_l,
            curl_keys,
        );
    }

    // 3. Append foreground wrapped-tail layers (painted after head, before snow-back), all bound
    // to `HIPS` so the wrapped tail always moves in lockstep with the back and never detaches:
    // - `puppet:tuck-tail-r/l` (`cat-tuck-tail` / `cat-left-tuck-tail`, active `0.40..1.48`):
    //   emerges gently from the lower hip bend along the ground (`0.40..1.00`), hits pixel-exact
    //   Loaf rest at `1.00` (0.00/255 tail & back RGB), and tracks the exact shared ribbon across
    //   `1.08..1.48` while `tail-wrap` sweeps progressively over it.
    // - `puppet:tail-wrap-r/l` (`cat-sleep-tail` / mirrored, structured column strip, active
    //   `1.08..2.15`): locks `u` 1:1 to stripe-aligned `tuck-tail` and reveals cross-sectionally
    //   downward across `1.08..1.48` (with zero inverted triangles), skips `tuck-tail` once 100%
    //   covered at `1.48`, and settles into exact Sleep rest at `2.00`.
    let smooth_cols = |mut cols: Vec<[f32; 2]>, passes: usize| -> Vec<[f32; 2]> {
        let n = cols.len();
        for _ in 0..passes {
            let prev = cols.clone();
            for i in 0..n {
                let l = prev[i.saturating_sub(1)];
                let c = prev[i];
                let r = prev[(i + 1).min(n - 1)];
                cols[i] = [
                    0.25 * l[0] + 0.50 * c[0] + 0.25 * r[0],
                    0.25 * l[1] + 0.50 * c[1] + 0.25 * r[1],
                ];
            }
        }
        cols
    };
    let (sleep_x0, sleep_x1, sleep_cols_raw) = column_profile("cat-sleep-tail");
    let (tuck_r_x0, tuck_r_x1, tuck_r_cols_raw) = column_profile("cat-tuck-tail");
    let (tuck_l_x0, tuck_l_x1, tuck_l_cols_raw) = column_profile("cat-left-tuck-tail");
    // Moderate 8-pass smoothing removes single-pixel stairs along the curved upward base (`u < 0.15`)
    // while keeping `tuck-tail` and `tail-wrap` on the exact same outer/inner contour everywhere.
    let sleep_cols = smooth_cols(sleep_cols_raw, 8);
    let tuck_r_cols = smooth_cols(tuck_r_cols_raw, 8);
    let tuck_l_cols = smooth_cols(tuck_l_cols_raw.into_iter().rev().collect(), 8);
    let sleep_span = (sleep_x1 - sleep_x0).max(1e-3);
    let tuck_r_span = (tuck_r_x1 - tuck_r_x0).max(1e-3);
    let tuck_l_span = (tuck_l_x1 - tuck_l_x0).max(1e-3);
    let tail_profile_blend =
        |c: f32| -> f32 { ((c - TAIL_ROLL_START) / (2.00 - TAIL_ROLL_START)).clamp(0.0, 1.0) };

    const TAIL_KNOTS_R: [(f32, f32); 5] = [
        (0.0, 0.0),
        (0.172, 0.156),
        (0.609, 0.583),
        (0.859, 0.833),
        (1.0, 1.0),
    ];
    const TAIL_KNOTS_L: [(f32, f32); 5] = [
        (0.0, 0.0),
        (0.172, 0.139),
        (0.609, 0.583),
        (0.859, 0.822),
        (1.0, 1.0),
    ];

    let pw_forward = |u: f32, knots: &[(f32, f32); 5]| -> f32 {
        if u <= 0.0 {
            return u * (knots[1].1 / knots[1].0);
        }
        if u >= 1.0 {
            return 1.0 + (u - 1.0) * ((1.0 - knots[3].1) / (1.0 - knots[3].0));
        }
        for w in knots.windows(2) {
            if u <= w[1].0 {
                let t = (u - w[0].0) / (w[1].0 - w[0].0);
                return w[0].1 + (w[1].1 - w[0].1) * t;
            }
        }
        u
    };

    let pw_inverse = |ut: f32, knots: &[(f32, f32); 5]| -> f32 {
        if ut <= 0.0 {
            return ut * (knots[1].0 / knots[1].1);
        }
        if ut >= 1.0 {
            return 1.0 + (ut - 1.0) * ((1.0 - knots[3].0) / (1.0 - knots[3].1));
        }
        for w in knots.windows(2) {
            if ut <= w[1].1 {
                let t = (ut - w[0].1) / (w[1].1 - w[0].1);
                return w[0].0 + (w[1].0 - w[0].0) * t;
            }
        }
        ut
    };

    // Evaluates the shared HIPS-relative ribbon point `[rx, ry]` (Right-facing sign convention:
    // base on negative X, tip on positive X) for a given sleep-tail parameter `u_s`, normalized
    // cross-section coordinate `v_norm`, and `blend` (`0.0 = tuck-tail`, `1.0 = sleep-tail`).
    let shared_tail_hips_rel = |u_s: f32, v_norm: f32, blend: f32, is_left: bool| -> [f32; 2] {
        let knots = if is_left {
            &TAIL_KNOTS_L
        } else {
            &TAIL_KNOTS_R
        };
        let u_t = pw_forward(u_s, knots);
        let (t_x0, t_span, t_cols): (f32, f32, &[[f32; 2]]) = if is_left {
            (31.0 - tuck_l_x1, tuck_l_span, &tuck_l_cols)
        } else {
            (tuck_r_x0, tuck_r_span, &tuck_r_cols)
        };
        let rx_t = (t_x0 + u_t * t_span) - 21.0;
        let rx_s = (sleep_x0 + u_s * sleep_span) - 24.5;
        let rx = rx_t + (rx_s - rx_t) * blend;

        let [yt_t, yb_t] = sample_col(t_cols, u_t.clamp(0.0, 1.0));
        let [yt_s, yb_s] = sample_col(&sleep_cols, u_s.clamp(0.0, 1.0));
        let mid_t = 0.5 * (yt_t + yb_t) - 2.5;
        let mid_s = 0.5 * (yt_s + yb_s) - 4.33;
        let half_t = ((yb_t - yt_t) * 0.5).max(1.05);
        let half_s = ((yb_s - yt_s) * 0.5).max(1.05);
        let mid_ry = mid_t + (mid_s - mid_t) * blend;
        let half_ry = half_t + (half_s - half_t) * blend;
        [rx, mid_ry + v_norm * half_ry]
    };

    // Warps `tuck-tail-r/l` onto `shared_tail_hips_rel(blend)` across `TAIL_ROLL_START..TAIL_ROLL_END`.
    let warp_tuck_to_shared = |verts: &[[f32; 2]], blend: f32, is_left: bool| -> Vec<[f32; 2]> {
        let (t_cols, t_span, knots) = if is_left {
            (tuck_l_cols.as_slice(), tuck_l_span, &TAIL_KNOTS_L)
        } else {
            (tuck_r_cols.as_slice(), tuck_r_span, &TAIL_KNOTS_R)
        };
        key_offsets(verts, |[vx, vy]| {
            let u_t = if is_left {
                (tuck_l_x1 - vx) / t_span
            } else {
                (vx - tuck_r_x0) / t_span
            };
            let [yt_s, yb_s] = sample_col(t_cols, u_t.clamp(0.0, 1.0));
            let mid_s = 0.5 * (yt_s + yb_s);
            let half_s = ((yb_s - yt_s) * 0.5).max(1.05);
            let v_norm = (vy - mid_s) / half_s;

            let u_s = pw_inverse(u_t, knots);
            let [rx, ry] = shared_tail_hips_rel(u_s, v_norm, blend, is_left);
            if is_left {
                [-rx + 10.0, ry + 2.5]
            } else {
                [rx + 21.0, ry + 2.5]
            }
        })
    };

    // Builds a deterministic structured column-strip mesh (`ncols x nrows`) covering every
    // alpha > 0 pixel across all four coats with >= 1 px margin.
    let build_tail_strip_mesh = |tile: &str,
                                 x0_ref: f32,
                                 span_ref: f32,
                                 mirror_u: bool,
                                 nrows: usize|
     -> (Vec<[f32; 2]>, Vec<[u16; 3]>, f32, f32) {
        let [bx, by, bw, bh] = box_u(tile);
        let alpha_px = sheets.tile_alpha(bx, by, bw, bh);
        let (tw, th) = (bw * SCALE, bh * SCALE);
        let mut painted_pts: Vec<[f32; 2]> = Vec::new();
        let mut ax0 = f32::INFINITY;
        let mut ax1 = f32::NEG_INFINITY;
        for py in 0..th {
            let y = (py as f32 + 0.5) / SCALE as f32;
            for px in 0..tw {
                if alpha_px[py * tw + px] > 0 {
                    let x = (px as f32 + 0.5) / SCALE as f32;
                    ax0 = ax0.min(x);
                    ax1 = ax1.max(x);
                    painted_pts.push([x, y]);
                }
            }
        }
        let margin_pt = (MIN_ALPHA_MARGIN_PX + 0.45) / SCALE as f32;
        let x_start = (ax0 - margin_pt).max(-MAX_GUTTER_PT);
        let x_end = (ax1 + margin_pt).min(bw as f32 + MAX_GUTTER_PT);
        const NCOLS: usize = 30;
        let step_x = (x_end - x_start) / (NCOLS - 1) as f32;

        let mut verts: Vec<[f32; 2]> = Vec::with_capacity(NCOLS * nrows);
        for ci in 0..NCOLS {
            let xc = round2(x_start + step_x * ci as f32);
            let mut yt = f32::INFINITY;
            let mut yb = f32::NEG_INFINITY;
            for &[px, py] in &painted_pts {
                if (px - xc).abs() <= step_x * 1.15 {
                    yt = yt.min(py);
                    yb = yb.max(py);
                }
            }
            if !yt.is_finite() {
                yt = 0.0;
                yb = bh as f32;
            }
            let y0 = (yt - margin_pt - 0.35).max(-MAX_GUTTER_PT);
            let y1 = (yb + margin_pt + 0.35).min(bh as f32 + MAX_GUTTER_PT);
            for rj in 0..nrows {
                let f = rj as f32 / (nrows - 1) as f32;
                verts.push([xc, round2(y0 + (y1 - y0) * f)]);
            }
        }
        let vid = |ci: usize, rj: usize| -> u16 { (ci * nrows + rj) as u16 };
        let mut tris: Vec<[u16; 3]> = Vec::with_capacity((NCOLS - 1) * (nrows - 1) * 2);
        for ci in 0..(NCOLS - 1) {
            for rj in 0..(nrows - 1) {
                let v00 = vid(ci, rj);
                let v10 = vid(ci + 1, rj);
                let v11 = vid(ci + 1, rj + 1);
                let v01 = vid(ci, rj + 1);
                tris.push([v00, v10, v11]);
                tris.push([v00, v11, v01]);
            }
        }
        let zero = zero_offsets(verts.len());
        assert_positive_winding(&format!("strip:{tile}@rest"), &verts, &tris, &zero, &zero);
        let offsets = [
            [0.0, 0.0],
            [-MIN_ALPHA_MARGIN_PX / SCALE as f32, 0.0],
            [MIN_ALPHA_MARGIN_PX / SCALE as f32, 0.0],
            [0.0, -MIN_ALPHA_MARGIN_PX / SCALE as f32],
            [0.0, MIN_ALPHA_MARGIN_PX / SCALE as f32],
        ];
        for &[cx, cy] in &painted_pts {
            for [ox, oy] in offsets {
                let p = [cx + ox, cy + oy];
                let hit = tris.iter().any(|&[a, b, c]| {
                    point_in_triangle(p, verts[a as usize], verts[b as usize], verts[c as usize])
                });
                assert!(
                    hit,
                    "strip {tile} missed pixel ({cx:.2},{cy:.2}) + ({ox:.2},{oy:.2})"
                );
            }
        }
        let (u_min, u_max) = if mirror_u {
            ((x0_ref - x_end) / span_ref, (x0_ref - x_start) / span_ref)
        } else {
            ((x_start - x0_ref) / span_ref, (x_end - x0_ref) / span_ref)
        };
        (verts, tris, u_min, u_max)
    };

    // Progressively wipes `tuck-tail-r/l` from rump base (`u = 0`, warm orange) to tip (`u = 1`,
    // white tip) over `curl = 0.40..1.00`, keeping the base anchored strictly inside `tuck-back`'s
    // expanding lower rump while tucking unrevealed columns into the centerline so the white tip
    // never appears as a premature speck on the haunch and silhouette stays 1-piece everywhere.
    let wipe_tuck_tail = |verts: &[[f32; 2]],
                          u_lead: f32,
                          k_u: f32,
                          open_y: f32,
                          inward: f32,
                          tuck_excess: bool,
                          is_left: bool|
     -> Vec<[f32; 2]> {
        let (t_cols, t_span) = if is_left {
            (tuck_l_cols.as_slice(), tuck_l_span)
        } else {
            (tuck_r_cols.as_slice(), tuck_r_span)
        };
        let anchor_y = 13.8f32;
        key_offsets(verts, |[vx, vy]| {
            let u_t = if is_left {
                (tuck_l_x1 - vx) / t_span
            } else {
                (vx - tuck_r_x0) / t_span
            };
            let [yt_s, yb_s] = sample_col(t_cols, u_t.clamp(0.0, 1.0));
            let mid_s = 0.5 * (yt_s + yb_s);
            let half_s = ((yb_s - yt_s) * 0.5).max(1.05);
            let v_norm = (vy - mid_s) / half_s;

            let u_m = if k_u > 1e-4 {
                0.5 * (u_t + u_lead - ((u_t - u_lead).powi(2) + k_u * k_u).sqrt())
            } else {
                u_t.min(u_lead)
            };
            let v_eff = if tuck_excess {
                let excess = (u_t - u_lead).max(0.0);
                let clamp_w = smoothstep(0.005, 0.03, excess);
                let v_c = v_norm + (v_norm.clamp(-0.92, 0.92) - v_norm) * clamp_w;
                let v_shrink = (1.0 - smoothstep(0.03, 0.085, excess)).max(0.015);
                v_c * v_shrink * open_y
            } else {
                v_norm * open_y
            };
            let mut nx = if is_left {
                tuck_l_x1 - u_m * t_span
            } else {
                tuck_r_x0 + u_m * t_span
            };
            let [yt_d, yb_d] = sample_col(t_cols, u_m.clamp(0.0, 1.0));
            let mid_d = 0.5 * (yt_d + yb_d);
            let half_d = ((yb_d - yt_d) * 0.5).max(1.05);
            let mut ny = mid_d + v_eff * half_d;
            // Pull the base inward & down inside the opaque lower rump while `tuck-back` is still
            // rounding out (`curl = 0.40..0.82`), relaxing smoothly to 0 before `Loaf` rest (`1.0`).
            let shift_x = if is_left { -8.0 * inward } else { 8.0 * inward };
            nx += shift_x;
            ny += (anchor_y - ny) * (0.72 * inward);
            [nx, ny]
        })
    };

    // Warps `tail-wrap-r/l` (`cat-sleep-tail`) onto `shared_tail_hips_rel(blend)` with `u_s`
    // locked 1:1 to stripe-aligned `tuck-tail` and reveals cross-sectionally downward from the
    // top crease (`v_norm = -1 -> +1`, `roll_u: 0 -> 1`) strictly inside `[-1, +1]` so stripes
    // and white tip stay 1:1 locked with zero horizontal sliver, zero dark top sandwich, and zero halo.
    let warp_sleep_tail_roll =
        |verts: &[[f32; 2]], blend: f32, roll_u: f32, is_left: bool| -> Vec<[f32; 2]> {
            let start_gut = smoothstep(0.0, 0.10, roll_u);
            let end_gut = smoothstep(0.90, 1.0, roll_u);
            (0..verts.len())
                .map(|vi| {
                    let [vx, vy] = verts[vi];
                    let u_s = (vx - sleep_x0) / sleep_span;
                    let [yt_s, yb_s] = sample_col(&sleep_cols, u_s.clamp(0.0, 1.0));
                    let mid_s = 0.5 * (yt_s + yb_s);
                    let half_s = ((yb_s - yt_s) * 0.5).max(1.05);
                    let v_norm = (vy - mid_s) / half_s;
                    let v_eff = if v_norm < -1.0 {
                        -1.0 + (v_norm + 1.0) * start_gut
                    } else if v_norm > 1.0 {
                        let lead_v = -1.0 + 2.0 * roll_u;
                        lead_v + (v_norm - 1.0) * end_gut
                    } else {
                        let x = (v_norm + 1.0) * 0.5;
                        let x_out = 1.0 - smooth_max_unit(1.0 - x, 1.0 - roll_u, 0.030);
                        -1.0 + 2.0 * x_out
                    };
                    let [rx, ry] = shared_tail_hips_rel(u_s, v_eff, blend, is_left);
                    let target = if is_left {
                        [-rx + 19.5, ry + 4.33]
                    } else {
                        [rx + 24.5, ry + 4.33]
                    };
                    round2_pt([target[0] - vx, target[1] - vy])
                })
                .collect()
        };

    // `puppet:tuck-tail-r` (`cat-tuck-tail`, 31x18, Right facing, bound to `hips`):
    {
        let tile = "cat-tuck-tail";
        let (tuck_v, tuck_t, u_min, u_max) =
            build_tail_strip_mesh(tile, tuck_r_x0, tuck_r_span, false, 4);
        let verts = &tuck_v;
        let tris = &tuck_t;
        let n = verts.len();
        let zero = zero_offsets(n);
        let collapsed = wipe_tuck_tail(verts, u_min, 0.0, 0.02, 1.0, true, false);
        let at_118 = warp_tuck_to_shared(verts, tail_profile_blend(1.18), false);
        let at_128 = warp_tuck_to_shared(verts, tail_profile_blend(1.28), false);
        let at_138 = warp_tuck_to_shared(verts, tail_profile_blend(1.38), false);
        let at_148 = warp_tuck_to_shared(verts, tail_profile_blend(TAIL_ROLL_END), false);
        let at_200 = warp_tuck_to_shared(verts, 1.00, false);
        assert_positive_winding("puppet:tuck-tail-r@1.28", verts, tris, &zero, &at_128);
        assert_positive_winding("puppet:tuck-tail-r@1.48", verts, tris, &zero, &at_148);
        let mut curl_keys = vec![
            (0.0, collapsed.clone()),
            (0.20, collapsed.clone()),
            (0.40, collapsed),
        ];
        const TUCK_TAIL_STEPS: usize = 12;
        for i in 1..TUCK_TAIL_STEPS {
            let t = i as f32 / TUCK_TAIL_STEPS as f32;
            let u = 0.20 * t + 0.80 * t * t * (3.0 - 2.0 * t);
            let c = 0.40 + 0.60 * t;
            let u_lead = u_min + (u_max + 0.06 - u_min) * u;
            let k_u = 0.008 * (std::f32::consts::PI * u).sin().max(0.0).powf(0.4);
            let open_y = (0.02 + 0.98 * smoothstep(0.0, 0.18, u)).min(1.0);
            let inward = 1.0 - smoothstep(0.0, 0.80, t);
            let k = wipe_tuck_tail(verts, u_lead, k_u, open_y, inward, true, false);
            assert_positive_winding(
                &format!("puppet:tuck-tail-r@{c:.3}"),
                verts,
                tris,
                &zero,
                &k,
            );
            curl_keys.push((c, k));
        }
        curl_keys.extend([
            (1.0, zero_offsets(n)),
            (TAIL_ROLL_START, zero_offsets(n)),
            (1.18, at_118),
            (1.28, at_128),
            (1.38, at_138),
            (TAIL_ROLL_END, at_148),
            (2.0, at_200.clone()),
            (2.15, at_200),
        ]);
        push_hips_layer_tris(meshes, "puppet:tuck-tail-r", tile, verts, tris, curl_keys);
    }

    // `puppet:tuck-tail-l` (`cat-left-tuck-tail`, 31x18, Left facing, bound to `hips`):
    {
        let tile = "cat-left-tuck-tail";
        let (tuck_v, tuck_t, u_min, u_max) =
            build_tail_strip_mesh(tile, tuck_l_x1, tuck_l_span, true, 4);
        let verts = &tuck_v;
        let tris = &tuck_t;
        let n = verts.len();
        let zero = zero_offsets(n);
        let collapsed = wipe_tuck_tail(verts, u_min, 0.0, 0.02, 1.0, true, true);
        let at_118 = warp_tuck_to_shared(verts, tail_profile_blend(1.18), true);
        let at_128 = warp_tuck_to_shared(verts, tail_profile_blend(1.28), true);
        let at_138 = warp_tuck_to_shared(verts, tail_profile_blend(1.38), true);
        let at_148 = warp_tuck_to_shared(verts, tail_profile_blend(TAIL_ROLL_END), true);
        let at_200 = warp_tuck_to_shared(verts, 1.00, true);
        assert_positive_winding("puppet:tuck-tail-l@1.28", verts, tris, &zero, &at_128);
        assert_positive_winding("puppet:tuck-tail-l@1.48", verts, tris, &zero, &at_148);
        let mut curl_keys = vec![
            (0.0, collapsed.clone()),
            (0.20, collapsed.clone()),
            (0.40, collapsed),
        ];
        const TUCK_TAIL_STEPS: usize = 12;
        for i in 1..TUCK_TAIL_STEPS {
            let t = i as f32 / TUCK_TAIL_STEPS as f32;
            let u = 0.20 * t + 0.80 * t * t * (3.0 - 2.0 * t);
            let c = 0.40 + 0.60 * t;
            let u_lead = u_min + (u_max + 0.06 - u_min) * u;
            let k_u = 0.008 * (std::f32::consts::PI * u).sin().max(0.0).powf(0.4);
            let open_y = (0.02 + 0.98 * smoothstep(0.0, 0.18, u)).min(1.0);
            let inward = 1.0 - smoothstep(0.0, 0.80, t);
            let k = wipe_tuck_tail(verts, u_lead, k_u, open_y, inward, true, true);
            assert_positive_winding(
                &format!("puppet:tuck-tail-l@{c:.3}"),
                verts,
                tris,
                &zero,
                &k,
            );
            curl_keys.push((c, k));
        }
        curl_keys.extend([
            (1.0, zero_offsets(n)),
            (TAIL_ROLL_START, zero_offsets(n)),
            (1.18, at_118),
            (1.28, at_128),
            (1.38, at_138),
            (TAIL_ROLL_END, at_148),
            (2.0, at_200.clone()),
            (2.15, at_200),
        ]);
        push_hips_layer_tris(meshes, "puppet:tuck-tail-l", tile, verts, tris, curl_keys);
    }

    // `puppet:tail-wrap-r` (`cat-sleep-tail`, 44x22, Right facing, bound to `hips`):
    let (tail_verts, tail_tris, _, _) =
        build_tail_strip_mesh("cat-sleep-tail", sleep_x0, sleep_span, false, 10);
    {
        let tile = "cat-sleep-tail";
        let verts = &tail_verts;
        let tris = &tail_tris;
        let n = verts.len();
        let zero = zero_offsets(n);
        let at_start = warp_sleep_tail_roll(verts, 0.0, 0.0, false);
        let mut curl_keys = vec![
            (0.0, at_start.clone()),
            (1.0, at_start.clone()),
            (TAIL_ROLL_START, at_start),
        ];
        for i in 1..=TAIL_ROLL_STEPS {
            let t = i as f32 / TAIL_ROLL_STEPS as f32;
            let u = 0.15 * t + 0.85 * t * t * (3.0 - 2.0 * t);
            let c = TAIL_ROLL_START + (TAIL_ROLL_END - TAIL_ROLL_START) * t;
            let k = warp_sleep_tail_roll(verts, tail_profile_blend(c), u, false);
            assert_positive_winding(
                &format!("puppet:tail-wrap-r@{c:.3}"),
                verts,
                tris,
                &zero,
                &k,
            );
            curl_keys.push((c, k));
        }
        let at_174 = warp_sleep_tail_roll(verts, tail_profile_blend(1.74), 1.0, false);
        assert_positive_winding("puppet:tail-wrap-r@1.74", verts, tris, &zero, &at_174);
        curl_keys.extend([
            (1.74, at_174),
            (2.0, zero_offsets(n)),
            (2.15, zero_offsets(n)),
        ]);
        push_hips_layer_tris(meshes, "puppet:tail-wrap-r", tile, verts, tris, curl_keys);
    }

    // `puppet:tail-wrap-l` (X-mirrored `cat-sleep-tail`, 44x22, Left facing, bound to `hips`):
    {
        let tile = "cat-sleep-tail";
        let verts = &tail_verts;
        let tris_l = flip_tris(&tail_tris);
        let n = verts.len();
        let zero = zero_offsets(n);
        let at_start = warp_sleep_tail_roll(verts, 0.0, 0.0, true);
        let mut curl_keys = vec![
            (0.0, at_start.clone()),
            (1.0, at_start.clone()),
            (TAIL_ROLL_START, at_start),
        ];
        for i in 1..=TAIL_ROLL_STEPS {
            let t = i as f32 / TAIL_ROLL_STEPS as f32;
            let u = 0.15 * t + 0.85 * t * t * (3.0 - 2.0 * t);
            let c = TAIL_ROLL_START + (TAIL_ROLL_END - TAIL_ROLL_START) * t;
            let k = warp_sleep_tail_roll(verts, tail_profile_blend(c), u, true);
            assert_positive_winding(
                &format!("puppet:tail-wrap-l@{c:.3}"),
                verts,
                &tris_l,
                &zero,
                &k,
            );
            curl_keys.push((c, k));
        }
        let at_174 = warp_sleep_tail_roll(verts, tail_profile_blend(1.74), 1.0, true);
        let full_sleep = key_offsets(verts, |[vx, vy]| [44.0 - vx, vy]);
        assert_positive_winding("puppet:tail-wrap-l@1.74", verts, &tris_l, &zero, &at_174);
        assert_positive_winding(
            "puppet:tail-wrap-l@2.00",
            verts,
            &tris_l,
            &zero,
            &full_sleep,
        );
        curl_keys.extend([
            (1.74, at_174),
            (2.0, full_sleep.clone()),
            (2.15, full_sleep),
        ]);
        push_hips_layer_tris(
            meshes,
            "puppet:tail-wrap-l",
            tile,
            verts,
            &tris_l,
            curl_keys,
        );
    }

    // Verify positive triangle winding at continuous mid-segment Hermite `curl` samples across
    // both roll bands (`1.08..2.00`) so no cubic overshoot ever inverts a triangle between keys.
    for id in [
        "puppet:sleep-back",
        "puppet:sleep-back-l",
        "puppet:tail-wrap-r",
        "puppet:tail-wrap-l",
    ] {
        let mesh = meshes
            .iter()
            .find(|m| m.get("id").and_then(Value::as_str) == Some(id))
            .unwrap();
        let verts = mesh_verts(mesh);
        let tris: Vec<[u16; 3]> = mesh["triangles"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| {
                [
                    t[0].as_u64().unwrap() as u16,
                    t[1].as_u64().unwrap() as u16,
                    t[2].as_u64().unwrap() as u16,
                ]
            })
            .collect();
        let zero = zero_offsets(verts.len());
        let (c0, c1) = if id.contains("tail-wrap") {
            (TAIL_ROLL_START, 2.00f32)
        } else {
            (SLEEP_ROLL_START, 2.00f32)
        };
        for step in 0..=80 {
            let c = c0 + (c1 - c0) * (step as f32 / 80.0);
            let off = eval_track(mesh, "curl", c, verts.len());
            assert_positive_winding(&format!("{id}@interp({c:.3})"), &verts, &tris, &zero, &off);
        }
    }
}

/// Appends `stretch` shape-key tracks for deep feline concave back arching and sleek
/// horizontal forearms, plus extended-yaw (`|hips_yaw| > 90`) rear-leg stretch keys so
/// the lit striped haunch tapers continuously into the elongated white shin without
/// disturbing any rest pose (`|yaw| <= 90`) or paw rigidity.
///
/// Every `stretch` track is strictly zero at `stretch = 0.0`, and every rear-leg key is
/// guarded by a zero key at `±90.5`, leaving all rest poses bit-for-bit unchanged.
fn append_stretch_shape_keys(art: &Value, left_art: &Value, meshes: &mut [Value]) {
    let box_wh = |tile: &str| -> [f32; 2] {
        let b = art["atlas"]["boxes"][tile].as_array().unwrap();
        [num(&b[2]), num(&b[3])]
    };
    let attach = |mesh: &mut Value, keys: Vec<(f32, Vec<[f32; 2]>)>| {
        let tracks = mesh
            .as_object_mut()
            .unwrap()
            .entry("shapeKeys")
            .or_insert_with(|| Value::Array(Vec::new()))
            .as_array_mut()
            .unwrap();
        tracks.push(shape_track("stretch", keys));
    };
    // Extends a mesh's `"yaw"` track outside `[-90, +90]` while preserving the exact endpoint
    // Hermite tangent (`0.5 * d`) on the adjacent `[-90, +90]` segment so every clip with
    // `|yaw| <= 90` renders bit-for-bit identically to before.
    let extend_yaw = |mesh: &mut Value,
                      left_ext: Option<Vec<[f32; 2]>>,
                      right_ext: Option<Vec<[f32; 2]>>| {
        const GUARD_DT: f32 = 0.06;
        let read_offs = |k: &Value| -> Vec<[f32; 2]> {
            k["offsets"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| [num(&p[0]), num(&p[1])])
                .collect()
        };
        let tracks = mesh["shapeKeys"].as_array_mut().unwrap();
        let yaw_track = tracks
            .iter_mut()
            .find(|t| t["param"].as_str() == Some("yaw"))
            .unwrap();
        let keys = yaw_track["keys"].as_array_mut().unwrap();

        let mut prepend: Vec<(f32, Vec<[f32; 2]>)> = Vec::new();
        if let Some(ext_l) = left_ext {
            let t0 = num(&keys[0]["at"]);
            let t1 = num(&keys[1]["at"]);
            let y0 = read_offs(&keys[0]);
            let y1 = read_offs(&keys[1]);
            let h = t1 - t0;
            // Choose `d_prev = d / 6` over `GUARD_DT` so monotone `catmull_slope` clamps to
            // `3 * |d / 6| = 0.5 * |d|`, matching the open-end boundary tangent identically.
            let guard_l: Vec<[f32; 2]> = y0
                .iter()
                .zip(&y1)
                .map(|(a, b)| {
                    [
                        a[0] - ((b[0] - a[0]) / h) * (GUARD_DT / 6.0),
                        a[1] - ((b[1] - a[1]) / h) * (GUARD_DT / 6.0),
                    ]
                })
                .collect();
            prepend.push((-120.0, ext_l));
            prepend.push((t0 - GUARD_DT, guard_l));
        }

        let mut append: Vec<(f32, Vec<[f32; 2]>)> = Vec::new();
        if let Some(ext_r) = right_ext {
            let last = keys.len() - 1;
            let tp = num(&keys[last - 1]["at"]);
            let t1 = num(&keys[last]["at"]);
            let yp = read_offs(&keys[last - 1]);
            let y1 = read_offs(&keys[last]);
            let h = t1 - tp;
            let guard_r: Vec<[f32; 2]> = yp
                .iter()
                .zip(&y1)
                .map(|(a, b)| {
                    [
                        b[0] + ((b[0] - a[0]) / h) * (GUARD_DT / 6.0),
                        b[1] + ((b[1] - a[1]) / h) * (GUARD_DT / 6.0),
                    ]
                })
                .collect();
            append.push((t1 + GUARD_DT, guard_r));
            append.push((120.0, ext_r));
        }

        let mut rebuilt: Vec<Value> = Vec::with_capacity(prepend.len() + keys.len() + append.len());
        for (at, offs) in prepend {
            rebuilt.push(json!({ "at": at, "offsets": offs }));
        }
        rebuilt.append(keys);
        for (at, offs) in append {
            rebuilt.push(json!({ "at": at, "offsets": offs }));
        }
        *keys = rebuilt;
    };
    let check_winding = |id: &str, verts: &[[f32; 2]], tris: &[[u16; 3]], offs: &[[f32; 2]]| {
        let zeros = zero_offsets(verts.len());
        assert_positive_winding(id, verts, tris, &zeros, offs);
    };

    for mesh in meshes.iter_mut() {
        let Some(id) = mesh.get("id").and_then(Value::as_str).map(str::to_owned) else {
            continue;
        };
        let tile = mesh["tile"].as_str().unwrap().to_owned();
        let verts: Vec<[f32; 2]> = mesh["vertices"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| [num(&p[0]), num(&p[1])])
            .collect();
        let tris: Vec<[u16; 3]> = mesh["triangles"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| {
                [
                    t[0].as_u64().unwrap() as u16,
                    t[1].as_u64().unwrap() as u16,
                    t[2].as_u64().unwrap() as u16,
                ]
            })
            .collect();
        let n = verts.len();
        let [w, h] = box_wh(&tile);

        match id.as_str() {
            // Concave lumbar sweep: rump stays tall while the waist slopes smoothly down into the low chest.
            "puppet:hips-r" | "puppet:hips-l" => {
                let is_left = id.ends_with("-l");
                let s = if is_left { -1.0f32 } else { 1.0f32 };
                let offs = key_offsets(&verts, |[vx, vy]| {
                    let u = if is_left {
                        (1.0 - vx / w).clamp(0.0, 1.0)
                    } else {
                        (vx / w).clamp(0.0, 1.0)
                    };
                    let v = (vy / h).clamp(0.0, 1.0);
                    let waist = u * u;
                    let rump = (1.0 - u) * (1.0 - u);
                    // Rump lifts slightly; waist drops cleanly down & forward to meet the low chest.
                    let dx = s * (2.6 * u.powf(1.35) - 0.6 * rump * (1.0 - v));
                    let dy = -1.1 * rump * (1.0 - 0.5 * v) + waist * (4.4 * (1.0 - 0.25 * v));
                    [vx + dx, vy + dy]
                });
                check_winding(&id, &verts, &tris, &offs);
                attach(mesh, vec![(0.0, zero_offsets(n)), (1.0, offs)]);
            }
            // Concave upper-back scoop + taut raised white belly so low chest hugs the snow without burying.
            "puppet:chest-r" | "puppet:chest-l" => {
                let is_left = id.ends_with("-l");
                let s = if is_left { -1.0f32 } else { 1.0f32 };
                let offs = key_offsets(&verts, |[vx, vy]| {
                    let u = if is_left {
                        (1.0 - vx / w).clamp(0.0, 1.0)
                    } else {
                        (vx / w).clamp(0.0, 1.0)
                    };
                    let v = (vy / h).clamp(0.0, 1.0);
                    let waist = (1.0 - u).powf(1.7);
                    let scoop = (std::f32::consts::PI * u).sin().max(0.0).powf(1.35)
                        * (1.0 - v).max(0.0).powf(1.1);
                    let belly = smoothstep(0.55, 1.0, v);
                    // Extend waist back slightly to overlap hips cleanly, scoop upper back concave,
                    // and pull lower white belly gently taut clear of the ground plane.
                    let dx = s * (-2.2 * waist + 1.0 * u * u * (1.0 - 0.3 * v));
                    let dy = -2.2 * waist * (1.0 - 0.35 * v) + 3.2 * scoop - 2.4 * belly;
                    [vx + dx, vy + dy]
                });
                check_winding(&id, &verts, &tris, &offs);
                attach(mesh, vec![(0.0, zero_offsets(n)), (1.0, offs)]);
            }
            // Extended rear-leg thigh (`|hips_yaw| in (90.5, 120]`): morphs the lit, two-striped
            // haunch into a sleek, continuous, tapering thigh that stays anchored into the rump
            // and narrows cleanly into the white shin while keeping its bright upper edge full.
            "puppet:haunch-r" | "puppet:haunch-l" => {
                let is_left = id.ends_with("-l");
                let cx = w * 0.5;
                let offs = key_offsets(&verts, |[vx, vy]| {
                    let u = (vx / w).clamp(0.0, 1.0);
                    let v = (vy / h).clamp(0.0, 1.0);
                    if is_left {
                        // On Left facing, `stretch.rs` aligns local `+X` along hip->knee and local
                        // `-Y` straight UP toward the top-left scene light, so `cat-left-haunch`
                        // stretches upright along `+X` with its bright top cream highlight (`v ≈ 0`)
                        // on the upper edge and shaded bevel (`v ≈ 1`) tucked underneath.
                        let along = u.powf(0.84);
                        let v_lit = v.powf(0.76);
                        let cy = h * 0.5;
                        let ly = (v_lit - 0.5) * h;
                        let arch = (std::f32::consts::PI * along).sin().max(0.0).powf(0.85);
                        let sy = (0.90 - 0.30 * arch - 0.14 * along).max(0.44);
                        let nx = -1.6 + along * 21.8;
                        let ny = cy + ly * sy;
                        [nx, ny]
                    } else {
                        // Smooth C∞ stretch of the lit striped upper 70% across the visible thigh
                        // and gentle compression of the dark bottom bevel into the knee overlap.
                        let v_lit = v.powf(0.72);
                        let u_lit = u.powf(0.78);
                        let lx = (u_lit - 0.5) * w;
                        let arch = (std::f32::consts::PI * v_lit).sin().max(0.0).powf(0.85);
                        let sx = (0.90 - 0.32 * arch - 0.14 * v_lit).max(0.42);
                        let nx = cx + lx * sx;
                        let ny = -1.6 + v_lit * 21.8;
                        [nx, ny]
                    }
                });
                check_winding(&id, &verts, &tris, &offs);
                if is_left {
                    extend_yaw(mesh, Some(offs), None);
                } else {
                    extend_yaw(mesh, None, Some(offs));
                }
            }
            // Tuck the flat shaded underside thigh facet cleanly inside the lit haunch thigh
            // during rear-leg extension so it never protrudes as a dark plank.
            "puppet:hind-near-thigh-r" | "puppet:hind-near-thigh-l" => {
                let is_left = id.ends_with("-l");
                let data = if is_left { left_art } else { art };
                let (orig, piv) = part_origin_pivot(data, "hind-near-thigh");
                let px = piv[0] - orig[0];
                let py = piv[1] - orig[1];
                let offs = key_offsets(&verts, |[vx, vy]| {
                    [px + (vx - px) * 0.42, py + 3.5 + (vy - (py + 3.5)) * 0.55]
                });
                check_winding(&id, &verts, &tris, &offs);
                if is_left {
                    extend_yaw(mesh, Some(offs), None);
                } else {
                    extend_yaw(mesh, None, Some(offs));
                }
            }
            // Sleek tapered white lower leg during rear-leg extension (`|hips_yaw| > 90.5`),
            // matching the extended IK shin length and flowing cleanly into the rigid paw.
            "puppet:hind-near-shin" => {
                let (orig_r, piv_r) = part_origin_pivot(art, "hind-near-shin");
                let (orig_l, piv_l) = part_origin_pivot(left_art, "hind-near-shin");
                let rel_r = [orig_r[0] - piv_r[0], orig_r[1] - piv_r[1]];
                let rel_l = [orig_l[0] - piv_l[0], orig_l[1] - piv_l[1]];
                let delta = [rel_l[0] - rel_r[0], rel_l[1] - rel_r[1]];
                let pr = [piv_r[0] - orig_r[0], piv_r[1] - orig_r[1]];
                let pl = [piv_l[0] - orig_l[0], piv_l[1] - orig_l[1]];
                let stretch_shin = |piv: [f32; 2], shift: [f32; 2]| {
                    key_offsets(&verts, |[vx, vy]| {
                        let bx = vx + shift[0];
                        let by = vy + shift[1];
                        let lx = bx - piv[0];
                        let ly = by - piv[1];
                        let along = (ly / 7.2).clamp(0.0, 1.3);
                        let sx = 0.78 - 0.12 * along.min(1.0);
                        [piv[0] + lx * sx, piv[1] + ly + 2.3 * along]
                    })
                };
                let base_l = key_offsets(&verts, |[vx, vy]| [vx + delta[0], vy + delta[1]]);
                let ext_l = stretch_shin(pl, delta);
                let ext_r = stretch_shin(pr, [0.0, 0.0]);
                assert_positive_winding(&id, &verts, &tris, &base_l, &ext_l);
                check_winding(&id, &verts, &tris, &ext_r);
                extend_yaw(mesh, Some(ext_l), Some(ext_r));
            }
            // Sleek horizontal forearm extension along the snow: slightly elongated elbow-to-wrist
            // with trimmed underside cuff so the flat forearm rests flush at y ≈ 0 with zero burial.
            "puppet:fore-near-fore" | "puppet:fore-far-fore" => {
                let part = mesh["part"].as_str().unwrap();
                let (orig_r, piv_r) = part_origin_pivot(art, part);
                let (orig_l, piv_l) = part_origin_pivot(left_art, part);
                let pr = [piv_r[0] - orig_r[0], piv_r[1] - orig_r[1]];
                let pl = [piv_l[0] - orig_l[0], piv_l[1] - orig_l[1]];
                let flatten = |piv: [f32; 2], sign: f32| {
                    key_offsets(&verts, |[vx, vy]| {
                        let lx = vx - piv[0];
                        let ly = vy - piv[1];
                        let along = (ly / 7.5).clamp(0.0, 1.2);
                        // Under-elbow edge is lx < 0 when rotated -84 deg (Right) and lx > 0 when +84 deg (Left).
                        let under = (-sign * lx).max(0.0);
                        let nx = piv[0] + lx + sign * 0.24 * under;
                        let ny = piv[1] + ly + 0.85 * along;
                        [nx, ny]
                    })
                };
                let neg = flatten(pl, -1.0);
                let pos = flatten(pr, 1.0);
                check_winding(&id, &verts, &tris, &neg);
                check_winding(&id, &verts, &tris, &pos);
                attach(mesh, vec![(-1.0, neg), (0.0, zero_offsets(n)), (1.0, pos)]);
            }
            _ => {}
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut out_path = PathBuf::from("assets/art/cat-puppet.json");
    let mut filter_tiles: Option<BTreeSet<String>> = None;
    let mut spacing = 2.5f32;
    let mut blend = 2.8f32;
    let mut check_only = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--out" => {
                out_path = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--tiles" => {
                filter_tiles = Some(
                    args[i + 1]
                        .split(',')
                        .map(|s| s.trim().to_owned())
                        .filter(|s| !s.is_empty())
                        .collect(),
                );
                i += 2;
            }
            "--spacing" => {
                spacing = args[i + 1].parse::<f32>().unwrap().clamp(1.5, 4.0);
                i += 2;
            }
            "--blend" => {
                blend = args[i + 1].parse::<f32>().unwrap().clamp(0.0, 8.0);
                i += 2;
            }
            "--check" => {
                check_only = true;
                i += 1;
            }
            other => panic!("unknown argument {other}"),
        }
    }

    let art_dir = "assets/art";
    let art: Value =
        serde_json::from_str(&fs::read_to_string(format!("{art_dir}/cat-parts.json")).unwrap())
            .unwrap();
    let mut left_art = art.clone();
    overlay(&mut left_art, &art["facings"]["left"]);

    let sheets = CoatSheets::load(art_dir);
    let tile_order: Vec<String> = art["atlas"]["tileOrder"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();

    // Generate deterministic contour triangulation for every requested tile.
    let mut tile_geom: BTreeMap<String, TileGeom> = BTreeMap::new();
    let mut total_verts = 0usize;
    let mut total_tris = 0usize;
    for tile in &tile_order {
        if let Some(filter) = &filter_tiles
            && !filter.contains(tile)
        {
            continue;
        }
        let b = art["atlas"]["boxes"][tile].as_array().unwrap();
        let box_pt = [
            b[0].as_u64().unwrap() as usize,
            b[1].as_u64().unwrap() as usize,
            b[2].as_u64().unwrap() as usize,
            b[3].as_u64().unwrap() as usize,
        ];
        let (verts, tris, boundary) = generate_tile_mesh(&sheets, box_pt, spacing);
        total_verts += verts.len();
        total_tris += tris.len();
        tile_geom.insert(tile.clone(), (verts, tris, boundary));
    }

    // Build default per-tile meshes + facing/part-specific auto-weighted meshes for rig parts.
    let mut meshes = Vec::new();
    for (tile, (verts, tris, _)) in &tile_geom {
        let mut entry = Map::new();
        entry.insert("tile".into(), json!(tile));
        entry.insert("vertices".into(), json!(verts));
        entry.insert("triangles".into(), json!(tris));
        // Default tile mesh binds 100% to whichever part draws it (resolved via "self" or part).
        // When invoked for specific tiles (e.g. head layers), auto-detect the owning part if unique.
        let weights: Vec<Value> = (0..verts.len()).map(|_| json!([["self", 1.0]])).collect();
        entry.insert("weights".into(), Value::Array(weights));
        meshes.push(Value::Object(entry));
    }

    // For full generation, also emit auto-weighted facing+part bindings for articulated rig joints.
    if filter_tiles.is_none() {
        for (facing_name, data) in [("right", &art), ("left", &left_art)] {
            let waist_x = if facing_name == "right" { 42.0 } else { 54.0 };
            for part_name in data["paintOrder"].as_array().unwrap() {
                let part_name = part_name.as_str().unwrap();
                let p = &data["parts"][part_name];
                let tile = p["symbol"].as_str().unwrap();
                let parent = p["parent"].as_str().unwrap();
                let waist = match part_name {
                    "hips" => Some(("chest", waist_x)),
                    "chest" => Some(("hips", waist_x)),
                    _ => None,
                };
                if waist.is_none() && !should_blend_parent(part_name) {
                    continue;
                }
                let Some((verts, tris, _)) = tile_geom.get(tile) else {
                    continue;
                };
                let vb = data["atlas"]["cropPt"].get(tile).unwrap_or(&p["viewBox"]);
                let reg = if p["registration"].is_array() {
                    [num(&p["registration"][0]), num(&p["registration"][1])]
                } else {
                    [0.0, 0.0]
                };
                let origin = [num(&vb[0]) + reg[0], num(&vb[1]) + reg[1]];
                let pivot = [num(&p["pivot"][0]), num(&p["pivot"][1])];
                let weights =
                    compute_auto_weights(part_name, parent, origin, pivot, verts, blend, waist);
                let mut entry = Map::new();
                entry.insert(
                    "id".into(),
                    json!(format!("{facing_name}:{part_name}:{tile}")),
                );
                entry.insert("tile".into(), json!(tile));
                entry.insert("facing".into(), json!(facing_name));
                entry.insert("part".into(), json!(part_name));
                entry.insert("vertices".into(), json!(verts));
                entry.insert("triangles".into(), json!(tris));
                entry.insert("weights".into(), json!(weights));
                meshes.push(Value::Object(entry));
            }
        }
        emit_unified_body_puppet(&art, &left_art, &sheets, &tile_geom, blend, &mut meshes);
        append_play_shape_keys(&art, &left_art, &sheets, &mut meshes);
        append_seated_held_shape_keys(&art, &left_art, &tile_geom, &mut meshes);
        append_hug_layers(&art, &left_art, &tile_geom, &mut meshes);
        append_lying_curl_shape_keys(&art, &left_art, &sheets, &tile_geom, &mut meshes);
        append_stretch_shape_keys(&art, &left_art, &mut meshes);
    }

    println!(
        "Generated {} tile geometries ({total_verts} verts, {total_tris} tris), {} mesh entries total",
        tile_geom.len(),
        meshes.len()
    );
    if check_only {
        return;
    }

    // Compact, deterministic JSON (one mesh per line for readable diffs and small file size).
    let mut text =
        String::from("{\n  \"version\": 1,\n  \"units\": \"tile-pt\",\n  \"meshes\": [\n");
    for (idx, mesh) in meshes.iter().enumerate() {
        let sep = if idx + 1 == meshes.len() { "" } else { "," };
        text.push_str("    ");
        text.push_str(&serde_json::to_string(mesh).unwrap());
        text.push_str(sep);
        text.push('\n');
    }
    text.push_str("  ]\n}\n");
    fs::write(&out_path, text).unwrap();
    println!(
        "Wrote {} ({} bytes)",
        out_path.display(),
        fs::metadata(&out_path).unwrap().len()
    );
}
