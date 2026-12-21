// Loose new snow settles downhill into a packed hollow. Only redistribute
// the incoming flake, keeping all four quarters of its area on the bed.
fn fresh_share(s: u32, idx: u32, side: u32, h: u32, quarter: u32) -> u32 {
    let marks = tracks[track_index(s, idx % COLS)] | tracks[track_index(s, side % COLS)];
    if (marks & (7u << 13u)) == 0u {
        return quarter;
    }
    let slope = i32(h) - i32(atomicLoad(&heights[side]));
    let q = i32(quarter);
    return u32(q + clamp(slope / 4, -q, q));
}

// Keep the ridge within the snow quad's headroom. At an edge or a full
// bank, only snow actually received by the neighbours leaves the sole.
fn raise_bank(slot: u32, n: i32, edge: i32, dir: i32, amount: u32) -> u32 {
    let limit = u32((max_height(slot) + 1.25) * FIXED);
    var left = amount;
    for (var i = 0; i < 2; i++) {
        let col = edge + i * dir;
        if left == 0u || col < 0 || col >= n {
            break;
        }
        let idx = slot * COLS + u32(col);
        let h = atomicLoad(&relaxed[idx]);
        let share = select(left, left - left / 3u, i == 0);
        let add = min(share, limit - min(limit, h));
        atomicStore(&relaxed[idx], h + add);
        left -= add;
    }
    return amount - left;
}

// One planted sole touches at most five columns. Resolve those together,
// after settling, before the visitor and the next flake read the bed.
@compute @workgroup_size(1)
fn press_boot() {
    let slot = u32(params.boots.w) - 1u;
    if (slot != 0u && slot != DOCK) || (params.hold_mask & (1u << slot)) != 0u {
        return;
    }
    let surf = params.surface[slot];
    let n = i32(surface_columns(slot));
    let x = params.foot_x - surf.x0;
    if x < 0.0 || x >= min(surf.width, f32(n) * surf.col_w) {
        return;
    }
    let centre = x * surf.inv_col_w - 0.5;
    let r = max(1.0, SOLE_RADIUS * surf.inv_col_w);
    let lo = max(0, i32(floor(centre - r)) + 1);
    let hi = min(n, i32(ceil(centre + r)));
    var sum = 0u;
    for (var c = lo; c < hi; c++) {
        sum += atomicLoad(&relaxed[slot * COLS + u32(c)]);
    }
    if sum == 0u {
        return;
    }

    // High spots take load first. The sole's penetration is limited by
    // the available loose layer and the load transferred to the front foot.
    let bed = f32(sum) / f32(hi - lo);
    let sink = min(0.13 * bed, 1.85 * VISITOR_SCALE * FIXED) * mix(0.7, 1.0, params.boots.z);
    let roll = (params.boots.z - 0.75) * 0.5;
    for (var c = lo; c < hi; c++) {
        let idx = slot * COLS + u32(c);
        let h = atomicLoad(&relaxed[idx]);
        let t = (f32(c) - centre) / r;
        let pressure = (1.0 + roll * t) * max(0.0, 1.0 - t * t);
        let contact = max(0.0, f32(h) - (bed - sink));
        let cut = min(h, u32(round(contact * pressure * params.foot_load)));
        if cut == 0u {
            continue;
        }
        let forward = u32(round(f32(cut) * (0.5 + 0.5 * t)));
        let back = raise_bank(slot, n, lo - 1, -1, cut - forward);
        let moved = back + raise_bank(slot, n, hi, 1, forward);
        if moved == 0u {
            continue;
        }
        let kept = h - moved;
        atomicStore(&relaxed[idx], kept);
        let strength = f32(moved) / (params.foot_load * FIXED);
        let sole = u32(clamp(round(7.0 * strength), 1.0, 7.0));
        tracks[track_index(slot, u32(c))] = select(0u,
            (kept << 16u) | (sole << 13u) | kept, kept >= 64u && kept <= PRESSED);
    }
}

// Each cat footfall compresses two or three columns on the active support and
// pushes a small compressed rim to the adjacent columns.
@compute @workgroup_size(1)
fn press_paw() {
    let blocked = params.hold_mask | params.clear_mask | params.clean_mask;
    for (var k = 0u; k < 4u; k++) {
        let stamp = params.paw_prints[k];
        if stamp.y <= 0.0 {
            break;
        }
        let slot = u32(stamp.y) - 1u;
        if slot >= SLOTS || (blocked & (1u << slot)) != 0u {
            continue;
        }
        let surf = params.surface[slot];
        let n = i32(surface_columns(slot));
        let x = stamp.x - surf.x0;
        if n <= 0 || x < 0.0 || x >= min(surf.width, f32(n) * surf.col_w) {
            continue;
        }
        if slot != 0u && min(x, surf.width - x) <= surface_corner(slot).y {
            continue;
        }
        let u_center = x * surf.inv_col_w;
        // Snap the print centre to half a column so every marked column
        // reconstructs the exact same oval centre with no seam.
        let u_snap = round(u_center * 2.0) * 0.5;
        let centre = u_snap - 0.5;
        let r = max(1.0, PAW_RADIUS * surf.inv_col_w);
        let lo = max(0, i32(floor(centre - r)) + 1);
        let hi = min(n, i32(ceil(centre + r)));
        if lo >= hi {
            continue;
        }
        var sum = 0u;
        for (var c = lo; c < hi; c++) {
            sum += atomicLoad(&relaxed[slot * COLS + u32(c)]);
        }
        let bed = f32(sum) / f32(hi - lo);
        // No print on bare or very thin snow.
        if bed < 0.75 * FIXED {
            continue;
        }
        let sink = min(0.28 * bed, 1.15 * FIXED);
        var peak_moved = 0u;
        for (var c = lo; c < hi; c++) {
            let idx = slot * COLS + u32(c);
            let h = atomicLoad(&relaxed[idx]);
            if h <= 64u {
                continue;
            }
            let t = (f32(c) - centre) / r;
            let pressure = max(0.0, 1.0 - t * t);
            let contact = max(0.0, f32(h) - (bed - sink));
            let cut = min(h - 64u, u32(round(contact * pressure)));
            if cut == 0u {
                continue;
            }
            let right_share = u32(round(f32(cut) * (0.5 + 0.5 * t)));
            let left = raise_bank(slot, n, lo - 1, -1, cut - right_share);
            let moved = left + raise_bank(slot, n, hi, 1, right_share);
            if moved == 0u {
                continue;
            }
            atomicStore(&relaxed[idx], h - moved);
            peak_moved = max(peak_moved, moved);
        }
        if peak_moved == 0u {
            continue;
        }
        let strength = u32(clamp(round(7.0 * f32(peak_moved) / (0.85 * FIXED)), 1.0, 7.0));
        let lo_mark = max(0, i32(floor(u_snap - 1.5)));
        let hi_mark = min(n, i32(ceil(u_snap + 1.5)));
        for (var c = lo_mark; c < hi_mark; c++) {
            let core = c >= lo && c < hi;
            let j = track_index(slot, u32(c));
            if !core && tracks[j] != 0u {
                continue;
            }
            let kept = atomicLoad(&relaxed[slot * COLS + u32(c)]);
            if kept < 64u || kept > PRESSED {
                continue;
            }
            let rel = (f32(c) + 0.5) - u_snap;
            let code = u32(clamp(round(rel * 2.0 + 4.0), 1.0, 7.0));
            tracks[j] = (code << 29u) | (kept << 16u) | (strength << 13u) | kept;
        }
    }
}
