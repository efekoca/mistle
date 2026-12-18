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
type TileGeom = (Vec<[f32; 2]>, Vec<[u16; 3]>);
type BilateralLimb<'a> = (&'a str, &'a str, &'a str, Option<(f32, f32, f32)>);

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

fn generate_tile_mesh(
    sheets: &CoatSheets,
    box_pt: [usize; 4],
    base_spacing: f32,
) -> (Vec<[f32; 2]>, Vec<[u16; 3]>) {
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
    for (raw_poly, painted) in extract_components(&alpha, bw, bh) {
        let boundary = simplify_and_subdivide(raw_poly, &painted, max_edge);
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

    (all_verts, all_tris)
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

/// Emits the unified body puppet meshes (`puppet:*`) with deterministic `yaw` and `sit`
/// shape keys. All standing, walking, turning, and sit/stand clips share this fixed
/// body layer stack without ever swapping a body tile or fading opacity.
fn emit_unified_body_puppet(
    art: &Value,
    left_art: &Value,
    tile_geom: &BTreeMap<String, TileGeom>,
    blend: f32,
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
        let (verts, tris) = &tile_geom[tile];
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

    // Helper: horizontal remap of tile X relative to tile center `cx` while keeping Y,
    // with optional rounding of the left (`round_left`) or right (`round_right`) outer edge
    // so waist-join edges become smooth rounded shoulders when turned to front view.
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

    // Helper: collapse all vertices to a single point (guaranteed zero-area tris).
    let collapse_pt = |verts: &[[f32; 2]], target: [f32; 2]| key_offsets(verts, |_| target);

    // --- 1. CHEST FLANKS (cat-chest / cat-left-chest, 25x23, center (12.5, 11.5)) ---
    {
        let tile = "cat-chest";
        let (verts, _) = &tile_geom[tile];
        let [w, h] = box_wh(tile);
        let (cx, cy) = (w * 0.5, h * 0.5);
        // u=0 is back/waist (orange), u=1 is front chest (white).
        // Round u=0 (left edge) near yaw=0 so the front-left shoulder silhouette is smoothly curved.
        let yaw_keys = vec![
            (-90.0, collapse_pt(verts, [cx - 8.5, cy])),
            (-45.0, collapse_pt(verts, [cx - 8.5, cy])),
            (
                -20.0,
                map_x_round(verts, w, h, cx, cy, -11.5, -6.5, 0.94, 0.0, 2.8, 0.0),
            ),
            (
                0.0,
                map_x_round(verts, w, h, cx, cy, -12.5, -1.5, 0.98, 0.5, 3.2, 0.0),
            ),
            (
                20.0,
                map_x_round(verts, w, h, cx, cy, -12.0, 2.5, 1.0, 0.0, 2.0, 0.0),
            ),
            (
                45.0,
                map_x_round(verts, w, h, cx, cy, -10.5, 6.0, 1.0, 0.0, 0.8, 0.0),
            ),
            (90.0, zero_offsets(verts.len())),
        ];
        // At sit=1 (Sit Right, yaw=+45): neatly bridge hips & bib without peeking above collar.
        let sit_keys = vec![
            (0.0, zero_offsets(verts.len())),
            (
                1.0,
                key_offsets(verts, |[vx, vy]| {
                    let u = (vx / w).clamp(0.0, 1.0);
                    let v = (vy / h).clamp(0.0, 1.0);
                    let dx = -3.5 - 2.5 * u;
                    let dy = -1.0 - 4.5 * v;
                    [vx + dx, vy + dy]
                }),
            ),
        ];
        push_mesh(
            meshes,
            "puppet:chest-r",
            tile,
            "chest",
            rigid_weights("chest", verts.len()),
            vec![shape_track("yaw", yaw_keys), shape_track("sit", sit_keys)],
        );
    }
    {
        let tile = "cat-left-chest";
        let (verts, _) = &tile_geom[tile];
        let [w, h] = box_wh(tile);
        let (cx, cy) = (w * 0.5, h * 0.5);
        // u=0 is front chest (white), u=1 is back/waist (orange).
        // Round u=1 (right edge) near yaw=0 so the front-right shoulder silhouette is smoothly curved.
        let yaw_keys = vec![
            (-90.0, zero_offsets(verts.len())),
            (
                -45.0,
                map_x_round(verts, w, h, cx, cy, -6.0, 10.5, 1.0, 0.0, 0.0, 0.8),
            ),
            (
                -20.0,
                map_x_round(verts, w, h, cx, cy, -2.5, 12.0, 1.0, 0.0, 0.0, 2.0),
            ),
            (
                0.0,
                map_x_round(verts, w, h, cx, cy, 1.5, 12.5, 0.98, 0.5, 0.0, 3.2),
            ),
            (
                20.0,
                map_x_round(verts, w, h, cx, cy, 6.5, 11.5, 0.94, 0.0, 0.0, 2.8),
            ),
            (45.0, collapse_pt(verts, [cx + 8.5, cy])),
            (90.0, collapse_pt(verts, [cx + 8.5, cy])),
        ];
        let sit_keys = vec![
            (0.0, zero_offsets(verts.len())),
            (
                1.0,
                key_offsets(verts, |[vx, vy]| {
                    let u = (vx / w).clamp(0.0, 1.0);
                    let v = (vy / h).clamp(0.0, 1.0);
                    let dx = 3.5 + 2.5 * (1.0 - u);
                    let dy = -1.0 - 4.5 * v;
                    [vx + dx, vy + dy]
                }),
            ),
        ];
        push_mesh(
            meshes,
            "puppet:chest-l",
            tile,
            "chest",
            rigid_weights("chest", verts.len()),
            vec![shape_track("yaw", yaw_keys), shape_track("sit", sit_keys)],
        );
    }

    // --- 2. FRONT CHEST BIB (cat-sit-chest, 18x18, bilateral white faceted chest shield) ---
    {
        let tile = "cat-sit-chest";
        let (verts, _) = &tile_geom[tile];
        let [w, h] = box_wh(tile);
        let (cx, cy) = (w * 0.5, h * 0.5);
        let yaw_keys = vec![
            (-90.0, collapse_pt(verts, [cx - 10.5, cy + 2.0])),
            (-65.0, map_x(verts, w, cx, -11.5, -3.5, 0.86, 1.2, cy)),
            (-45.0, zero_offsets(verts.len())),
            (0.0, map_x(verts, w, cx, -9.2, 9.2, 1.06, 0.8, cy)),
            (45.0, zero_offsets(verts.len())),
            (65.0, map_x(verts, w, cx, 3.5, 11.5, 0.86, 1.2, cy)),
            (90.0, collapse_pt(verts, [cx + 10.5, cy + 2.0])),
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
    {
        let tile = "cat-hips";
        let (verts, _) = &tile_geom[tile];
        let [w, h] = box_wh(tile);
        let (cx, cy) = (w * 0.5, h * 0.5);
        let yaw_keys = vec![
            (-90.0, collapse_pt(verts, [cx - 3.5, cy])),
            (-45.0, collapse_pt(verts, [cx - 3.5, cy])),
            (-25.0, collapse_pt(verts, [cx - 3.5, cy])),
            (
                0.0,
                map_x_round(verts, w, h, cx, cy, -8.2, -1.5, 0.95, 0.4, 1.5, 0.0),
            ),
            (25.0, map_x(verts, w, cx, -8.8, 4.2, 0.98, 0.0, cy)),
            (55.0, map_x(verts, w, cx, -9.4, 8.0, 1.0, 0.0, cy)),
            (90.0, zero_offsets(verts.len())),
        ];
        // At sit=1 (Sit Right): expand cat-hips cleanly into approved Sit's sloped orange back
        // (`cat-sit-hips` spans [-17..+12, -28..-2] around seated hips center (-4, -15.5)).
        let sit_keys = vec![
            (0.0, zero_offsets(verts.len())),
            (
                1.0,
                key_offsets(verts, |[vx, vy]| {
                    let u = (vx / w).clamp(0.0, 1.0);
                    let v = (vy / h).clamp(0.0, 1.0);
                    // Dome upper-back up-right toward collar, keep lower-left full to ground,
                    // tuck bottom-right white belly sliver behind bib & haunch.
                    let nx = cx + (-13.0 + u * 23.0) + (1.0 - v) * 3.5 - v * 2.5;
                    let ny = cy + (-12.0 + v * 23.0) - u * (1.0 - v) * 2.5;
                    [nx, ny]
                }),
            ),
        ];
        push_mesh(
            meshes,
            "puppet:hips-r",
            tile,
            "hips",
            rigid_weights("hips", verts.len()),
            vec![shape_track("yaw", yaw_keys), shape_track("sit", sit_keys)],
        );
    }
    {
        let tile = "cat-left-hips";
        let (verts, _) = &tile_geom[tile];
        let [w, h] = box_wh(tile);
        let (cx, cy) = (w * 0.5, h * 0.5);
        let yaw_keys = vec![
            (-90.0, zero_offsets(verts.len())),
            (-55.0, map_x(verts, w, cx, -8.0, 9.4, 1.0, 0.0, cy)),
            (-25.0, map_x(verts, w, cx, -4.2, 8.8, 0.98, 0.0, cy)),
            (
                0.0,
                map_x_round(verts, w, h, cx, cy, 1.5, 8.2, 0.95, 0.4, 0.0, 1.5),
            ),
            (25.0, collapse_pt(verts, [cx + 3.5, cy])),
            (45.0, collapse_pt(verts, [cx + 3.5, cy])),
            (90.0, collapse_pt(verts, [cx + 3.5, cy])),
        ];
        let sit_keys = vec![
            (0.0, zero_offsets(verts.len())),
            (
                1.0,
                key_offsets(verts, |[vx, vy]| {
                    let u = (vx / w).clamp(0.0, 1.0);
                    let v = (vy / h).clamp(0.0, 1.0);
                    let nx = cx + (-10.0 + u * 23.0) - (1.0 - v) * 3.5 + v * 2.5;
                    let ny = cy + (-12.0 + v * 23.0) - (1.0 - u) * (1.0 - v) * 2.5;
                    [nx, ny]
                }),
            ),
        ];
        push_mesh(
            meshes,
            "puppet:hips-l",
            tile,
            "hips",
            rigid_weights("hips", verts.len()),
            vec![shape_track("yaw", yaw_keys), shape_track("sit", sit_keys)],
        );
    }

    // --- 4. HAUNCH FLANKS (cat-haunch 18x17 / cat-left-haunch 18x17) ---
    {
        let tile = "cat-haunch";
        let (verts, _) = &tile_geom[tile];
        let [w, h] = box_wh(tile);
        let (cx, cy) = (w * 0.5, h * 0.5);
        let yaw_keys = vec![
            (-90.0, collapse_pt(verts, [cx - 3.5, cy])),
            (-45.0, collapse_pt(verts, [cx - 3.5, cy])),
            (-15.0, collapse_pt(verts, [cx - 3.5, cy])),
            (0.0, map_x(verts, w, cx, -7.2, -3.0, 0.92, 0.5, cy)),
            (20.0, map_x(verts, w, cx, -7.8, 1.8, 0.96, 0.0, cy)),
            (45.0, map_x(verts, w, cx, -8.5, 6.8, 1.0, 0.0, cy)),
            (90.0, zero_offsets(verts.len())),
        ];
        // At sit=1: full rounded 19x19 haunch cushion matching cat-sit-hind-near-thigh.
        let sit_keys = vec![
            (0.0, zero_offsets(verts.len())),
            (
                1.0,
                key_offsets(verts, |[vx, vy]| {
                    [cx + (vx - cx) * 1.16, cy + (vy - cy) * 1.18 + 0.5]
                }),
            ),
        ];
        push_mesh(
            meshes,
            "puppet:haunch-r",
            tile,
            "haunch",
            rigid_weights("haunch", verts.len()),
            vec![shape_track("yaw", yaw_keys), shape_track("sit", sit_keys)],
        );
    }
    {
        let tile = "cat-left-haunch";
        let (verts, _) = &tile_geom[tile];
        let [w, h] = box_wh(tile);
        let (cx, cy) = (w * 0.5, h * 0.5);
        let yaw_keys = vec![
            (-90.0, zero_offsets(verts.len())),
            (-45.0, map_x(verts, w, cx, -6.8, 8.5, 1.0, 0.0, cy)),
            (-20.0, map_x(verts, w, cx, -1.8, 7.8, 0.96, 0.0, cy)),
            (0.0, map_x(verts, w, cx, 3.0, 7.2, 0.92, 0.5, cy)),
            (15.0, collapse_pt(verts, [cx + 3.5, cy])),
            (45.0, collapse_pt(verts, [cx + 3.5, cy])),
            (90.0, collapse_pt(verts, [cx + 3.5, cy])),
        ];
        let sit_keys = vec![
            (0.0, zero_offsets(verts.len())),
            (
                1.0,
                key_offsets(verts, |[vx, vy]| {
                    [cx + (vx - cx) * 1.16, cy + (vy - cy) * 1.18 + 0.5]
                }),
            ),
        ];
        push_mesh(
            meshes,
            "puppet:haunch-l",
            tile,
            "haunch",
            rigid_weights("haunch", verts.len()),
            vec![shape_track("yaw", yaw_keys), shape_track("sit", sit_keys)],
        );
    }

    // --- 5. NECK & COLLAR CYLINDRICAL WRAP ---
    // cat-collar (14x14) is a diagonal teal ribbon from (2,2) [back-left] to (12,12) [throat-right].
    // Unwrap along ribbon parameter `s` into a clean curved horizontal collar band (no hanging sliver!).
    {
        let tile = "cat-collar";
        let (verts, _) = &tile_geom[tile];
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
        let yaw_keys = vec![
            (-90.0, collapse_pt(verts, [cx - 8.5, cy + 0.5])),
            (-65.0, collapse_pt(verts, [cx - 8.5, cy + 0.5])),
            (-45.0, ribbon(-9.0, -2.0, -0.4, 1.6, 5.4)),
            (0.0, ribbon(-8.8, 1.4, -0.5, 1.8, 5.5)),
            (45.0, ribbon(-9.0, 4.0, -0.5, 1.6, 5.5)),
            (90.0, zero_offsets(verts.len())),
        ];
        push_mesh(
            meshes,
            "puppet:collar-r",
            tile,
            "collar",
            rigid_weights("collar", verts.len()),
            vec![shape_track("yaw", yaw_keys)],
        );
    }
    {
        let tile = "cat-left-collar";
        let (verts, _) = &tile_geom[tile];
        let [w, h] = box_wh(tile);
        let (cx, cy) = (w * 0.5, h * 0.5);
        // cat-left-collar runs from (12,2) [back-right] to (2,12) [throat-left].
        let ribbon = |x_start: f32, x_end: f32, y_outer: f32, y_inner: f32, thick: f32| {
            key_offsets(verts, |[vx, vy]| {
                let s = (((12.0 - vx) + (vy - 2.0)) / 20.0).clamp(-0.1, 1.1);
                let t = (((vy - 2.0) - (12.0 - vx)) / 10.0).clamp(-0.55, 0.55);
                let x = cx + x_start + s * (x_end - x_start);
                let y = cy + y_outer + s * (y_inner - y_outer) + t * thick;
                [x, y]
            })
        };
        let yaw_keys = vec![
            (-90.0, zero_offsets(verts.len())),
            (-45.0, ribbon(9.0, -4.0, -0.5, 1.6, 5.5)),
            (0.0, ribbon(8.8, -1.4, -0.5, 1.8, 5.5)),
            (45.0, ribbon(9.0, 2.0, -0.4, 1.6, 5.4)),
            (65.0, collapse_pt(verts, [cx + 8.5, cy + 0.5])),
            (90.0, collapse_pt(verts, [cx + 8.5, cy + 0.5])),
        ];
        push_mesh(
            meshes,
            "puppet:collar-l",
            tile,
            "collar",
            rigid_weights("collar", verts.len()),
            vec![shape_track("yaw", yaw_keys)],
        );
    }
    // Neck shadow stays tucked cleanly behind the collar across mid-turn angles.
    {
        let tile = "cat-neck";
        let (verts, _) = &tile_geom[tile];
        let [w, h] = box_wh(tile);
        let (cx, cy) = (w * 0.5, h * 0.5);
        let yaw_keys = vec![
            (-90.0, collapse_pt(verts, [cx - 8.5, cy])),
            (-65.0, collapse_pt(verts, [cx - 8.5, cy])),
            (-45.0, map_x(verts, w, cx, -9.0, -2.5, 0.66, 0.4, cy)),
            (0.0, map_x(verts, w, cx, -8.5, 0.5, 0.68, 0.4, cy)),
            (45.0, map_x(verts, w, cx, -9.0, 3.0, 0.72, 0.2, cy)),
            (90.0, zero_offsets(verts.len())),
        ];
        push_mesh(
            meshes,
            "puppet:neck-r",
            tile,
            "neck",
            rigid_weights("neck", verts.len()),
            vec![shape_track("yaw", yaw_keys)],
        );
    }
    {
        let tile = "cat-left-neck";
        let (verts, _) = &tile_geom[tile];
        let [w, h] = box_wh(tile);
        let (cx, cy) = (w * 0.5, h * 0.5);
        let yaw_keys = vec![
            (-90.0, zero_offsets(verts.len())),
            (-45.0, map_x(verts, w, cx, -3.0, 9.0, 0.72, 0.2, cy)),
            (0.0, map_x(verts, w, cx, -0.5, 8.5, 0.68, 0.4, cy)),
            (45.0, map_x(verts, w, cx, 2.5, 9.0, 0.66, 0.4, cy)),
            (65.0, collapse_pt(verts, [cx + 8.5, cy])),
            (90.0, collapse_pt(verts, [cx + 8.5, cy])),
        ];
        push_mesh(
            meshes,
            "puppet:neck-l",
            tile,
            "neck",
            rigid_weights("neck", verts.len()),
            vec![shape_track("yaw", yaw_keys)],
        );
    }

    // --- 6. TAIL (tail-1/2/3 right & left, 100% own-joint bound so collapsed opposite-flank
    // meshes never stretch across differing right/left hip offsets; FK chain keeps joints tight!) ---
    for (part, tile_r, tile_l) in [
        ("tail-1", "cat-tail-1", "cat-left-tail-1"),
        ("tail-2", "cat-tail-2", "cat-left-tail-2"),
        ("tail-3", "cat-tail-3", "cat-left-tail-3"),
    ] {
        // Right tail segment
        {
            let (verts, _) = &tile_geom[tile_r];
            let (orig, piv) = part_origin_pivot(art, part);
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
            // Tuck tail-1 inward across 0..14 deg (starting at 0 deg at yaw=0 so the
            // right/left crossover has zero sign-flip discontinuity!) behind the opaque skull.
            let (r0, r14, r50) = if part == "tail-1" {
                (0.0, 36.0, 14.0)
            } else {
                (0.0, 0.0, 0.0)
            };
            let yaw_keys = vec![
                (-90.0, scale_rot_piv(0.0, 0.62, r0)),
                (-16.0, scale_rot_piv(0.0, 0.62, r0)),
                (0.0, scale_rot_piv(0.0, 0.62, r0)),
                (14.0, scale_rot_piv(0.66, 0.74, r14)),
                (50.0, scale_rot_piv(0.88, 0.90, r50)),
                (90.0, zero_offsets(verts.len())),
            ];
            // At sit=1, restore lush tail width and fold part of the seated curl into shape-key
            // space so Sit matches approved tail curve tightly while keeping joint angles gentle.
            let sit_rot: f32 = match part {
                "tail-1" => -32.0f32.to_radians(),
                "tail-2" => -6.0f32.to_radians(),
                "tail-3" => 26.0f32.to_radians(),
                _ => 0.0,
            };
            let (sr, cr) = sit_rot.sin_cos();
            let sit_keys = vec![
                (0.0, zero_offsets(verts.len())),
                (
                    1.0,
                    key_offsets(verts, |[vx, vy]| {
                        let dx = (vx - px) * 1.18;
                        let dy = (vy - py) * 1.06;
                        [px + cr * dx - sr * dy, py + sr * dx + cr * dy]
                    }),
                ),
            ];
            push_mesh(
                meshes,
                &format!("puppet:{part}-r"),
                tile_r,
                part,
                rigid_weights(part, verts.len()),
                vec![shape_track("yaw", yaw_keys), shape_track("sit", sit_keys)],
            );
        }
        // Left tail segment
        {
            let (verts, _) = &tile_geom[tile_l];
            let (orig, piv) = part_origin_pivot(left_art, part);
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
            let (r0, r14, r50) = if part == "tail-1" {
                (0.0, -36.0, -14.0)
            } else {
                (0.0, 0.0, 0.0)
            };
            let yaw_keys = vec![
                (-90.0, zero_offsets(verts.len())),
                (-50.0, scale_rot_piv(0.88, 0.90, r50)),
                (-14.0, scale_rot_piv(0.66, 0.74, r14)),
                (0.0, scale_rot_piv(0.0, 0.62, r0)),
                (16.0, scale_rot_piv(0.0, 0.62, r0)),
                (90.0, scale_rot_piv(0.0, 0.62, r0)),
            ];
            let sit_rot: f32 = match part {
                "tail-1" => 32.0f32.to_radians(),
                "tail-2" => 6.0f32.to_radians(),
                "tail-3" => -26.0f32.to_radians(),
                _ => 0.0,
            };
            let (sr, cr) = sit_rot.sin_cos();
            let sit_keys = vec![
                (0.0, zero_offsets(verts.len())),
                (
                    1.0,
                    key_offsets(verts, |[vx, vy]| {
                        let dx = (vx - px) * 1.18;
                        let dy = (vy - py) * 1.06;
                        [px + cr * dx - sr * dy, py + sr * dx + cr * dy]
                    }),
                ),
            ];
            push_mesh(
                meshes,
                &format!("puppet:{part}-l"),
                tile_l,
                part,
                rigid_weights(part, verts.len()),
                vec![shape_track("yaw", yaw_keys), shape_track("sit", sit_keys)],
            );
        }
    }

    // --- 7. HIND THIGHS (right & left flanks) ---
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
            let (verts, _) = &tile_geom[tile_r];
            let (orig, piv) = part_origin_pivot(art, part);
            let px = piv[0] - orig[0];
            let py = piv[1] - orig[1];
            let sx_at = |sx: f32| key_offsets(verts, |[vx, vy]| [px + (vx - px) * sx, vy]);
            let yaw_keys = vec![
                (-90.0, collapse_pt(verts, [px, py])),
                (-25.0, collapse_pt(verts, [px, py])),
                (0.0, sx_at(0.55)),
                (45.0, sx_at(0.86)),
                (90.0, zero_offsets(verts.len())),
            ];
            let sit_keys = if is_far {
                vec![
                    (0.0, zero_offsets(verts.len())),
                    (1.0, collapse_pt(verts, [px, py])),
                ]
            } else {
                // Near hind thigh tucks cleanly under haunch as a warm orange folded ankle base.
                vec![
                    (0.0, zero_offsets(verts.len())),
                    (
                        1.0,
                        key_offsets(verts, |[vx, vy]| {
                            [px + (vx - px) * 0.72, py + (vy - py) * 0.70]
                        }),
                    ),
                ]
            };
            push_mesh(
                meshes,
                &format!("puppet:{part}-r"),
                tile_r,
                part,
                rigid_weights(part, verts.len()),
                vec![shape_track("yaw", yaw_keys), shape_track("sit", sit_keys)],
            );
        }
        // Left flank hind thigh
        {
            let (verts, _) = &tile_geom[tile_l];
            let (orig, piv) = part_origin_pivot(left_art, part);
            let px = piv[0] - orig[0];
            let py = piv[1] - orig[1];
            let sx_at = |sx: f32| key_offsets(verts, |[vx, vy]| [px + (vx - px) * sx, vy]);
            let yaw_keys = vec![
                (-90.0, zero_offsets(verts.len())),
                (-45.0, sx_at(0.86)),
                (0.0, sx_at(0.55)),
                (25.0, collapse_pt(verts, [px, py])),
                (90.0, collapse_pt(verts, [px, py])),
            ];
            let sit_keys = if is_far {
                vec![
                    (0.0, zero_offsets(verts.len())),
                    (1.0, collapse_pt(verts, [px, py])),
                ]
            } else {
                vec![
                    (0.0, zero_offsets(verts.len())),
                    (
                        1.0,
                        key_offsets(verts, |[vx, vy]| {
                            [px + (vx - px) * 0.72, py + (vy - py) * 0.70]
                        }),
                    ),
                ]
            };
            push_mesh(
                meshes,
                &format!("puppet:{part}-l"),
                tile_l,
                part,
                rigid_weights(part, verts.len()),
                vec![shape_track("yaw", yaw_keys), shape_track("sit", sit_keys)],
            );
        }
    }

    // --- 8. BILATERAL LIMBS & DETAILS ---
    let bilateral_limbs: &[BilateralLimb<'_>] = &[
        // (part, parent_for_blend, tile, optional (sit_sx, sit_sy, sit_center_bias))
        (
            "fore-near-upper",
            "fore-near-shoulder",
            "cat-fore-near-upper",
            Some((0.86, 0.66, 0.0)),
        ),
        (
            "fore-near-fore",
            "fore-near-upper",
            "cat-fore-near-fore",
            Some((1.05, 0.78, 0.0)),
        ),
        ("fore-near-paw", "fore-near-fore", "cat-fore-near-paw", None),
        (
            "fore-far-upper",
            "fore-far-shoulder",
            "cat-fore-far-upper",
            Some((0.90, 0.66, 0.0)),
        ),
        (
            "fore-far-fore",
            "fore-far-upper",
            "cat-fore-far-fore",
            Some((1.10, 0.94, 0.0)),
        ),
        ("fore-far-paw", "fore-far-fore", "cat-fore-far-paw", None),
        (
            "hind-near-shin",
            "hind-near-thigh",
            "cat-hind-near-shin",
            Some((0.40, 0.48, 0.0)),
        ),
        ("hind-near-paw", "hind-near-shin", "cat-fore-near-paw", None),
        (
            "hind-far-shin",
            "hind-far-thigh",
            "cat-hind-far-shin",
            Some((0.0, 0.0, 0.0)),
        ),
        (
            "hind-far-paw",
            "hind-far-shin",
            "cat-fore-far-paw",
            Some((0.0, 0.0, 0.0)),
        ),
        ("bell", "collar", "cat-bell", None),
        ("snow-back", "hips", "cat-snow-back", None),
    ];

    for &(part, parent, tile, sit_scale) in bilateral_limbs {
        let (verts, _) = &tile_geom[tile];
        let (orig_r, piv_r) = part_origin_pivot(art, part);
        let (orig_l, piv_l) = part_origin_pivot(left_art, part);
        let rel_r = [orig_r[0] - piv_r[0], orig_r[1] - piv_r[1]];
        let rel_l = [orig_l[0] - piv_l[0], orig_l[1] - piv_l[1]];
        let delta = [rel_l[0] - rel_r[0], rel_l[1] - rel_r[1]];
        let mut tracks = Vec::new();
        if delta[0].abs() > 0.02 || delta[1].abs() > 0.02 {
            let shift = |frac: f32| {
                key_offsets(verts, |[vx, vy]| {
                    [vx + delta[0] * frac, vy + delta[1] * frac]
                })
            };
            tracks.push(shape_track(
                "yaw",
                vec![
                    (-90.0, shift(1.0)),
                    (0.0, shift(0.5)),
                    (90.0, zero_offsets(verts.len())),
                ],
            ));
        }
        if let Some((sx, sy, _)) = sit_scale {
            let [w, _] = box_wh(tile);
            let px = w * 0.5;
            let py = piv_r[1] - orig_r[1];
            tracks.push(shape_track(
                "sit",
                vec![
                    (0.0, zero_offsets(verts.len())),
                    (
                        1.0,
                        key_offsets(verts, |[vx, vy]| [px + (vx - px) * sx, py + (vy - py) * sy]),
                    ),
                ],
            ));
        }
        // Blend fore-near/far elbow smoothly; keep paws, bell, snow-back, and deep-folding
        // hind shins 100% own-joint bound so seated fold and far-hind tuck never tear.
        let weights = if matches!(part, "fore-near-fore" | "fore-far-fore") {
            compute_auto_weights(part, parent, orig_r, piv_r, verts, blend, None)
        } else {
            rigid_weights(part, verts.len())
        };
        push_mesh(
            meshes,
            &format!("puppet:{part}"),
            tile,
            part,
            weights,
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
        let (verts, _) = &tile_geom[tile];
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
        let (verts, tris) = generate_tile_mesh(&sheets, box_pt, spacing);
        total_verts += verts.len();
        total_tris += tris.len();
        tile_geom.insert(tile.clone(), (verts, tris));
    }

    // Build default per-tile meshes + facing/part-specific auto-weighted meshes for rig parts.
    let mut meshes = Vec::new();
    for (tile, (verts, tris)) in &tile_geom {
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
                let Some((verts, tris)) = tile_geom.get(tile) else {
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
        emit_unified_body_puppet(&art, &left_art, &tile_geom, blend, &mut meshes);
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
