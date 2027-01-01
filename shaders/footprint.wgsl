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

// Sample the broad contact once, when the body lifts. Keep the same
// column history as a paw so fresh cover can vary along the hollow.
fn press_rest(slot: u32, x: f32, radius: f32, depth: f32) {
    let surf = params.surface[slot];
    let lo = max(0, i32(floor((x - radius) * surf.inv_col_w)));
    let hi = min(i32(surface_columns(slot)), i32(ceil((x + radius) * surf.inv_col_w)));
    for (var c = lo; c < hi; c++) {
        let j = track_index(slot, u32(c));
        let h = atomicLoad(&relaxed[j]);
        let old = tracks[j];
        if h <= PAW_MIN || h > PRESSED || (old != 0u && (old & (PAW | REST)) != (PAW | REST)) {
            continue;
        }
        let t = ((f32(c) + 0.5) * surf.col_w - x) / radius;
        let shoulder = max(0.0, 1.0 - t * t);
        let level = u32(round(min(31.0, depth * shoulder * shoulder * 32.0)));
        if level == 0u { continue; }
        let mark = PAW | REST | ((level >> 3u) << 29u) | ((level & 7u) << 10u) | (h >> 4u);
        // On a second visit continue from the exposed depth instead of
        // resetting a partly filled impression to zero for one frame.
        var age = 0u;
        if old != 0u {
            let visible = rest_depth(old);
            let full = rest_depth(mark | (15u << 25u));
            if visible >= full { continue; }
            let fraction = visible / full;
            while age < 15u && smoothstep(0.0, 15.0, f32(age) + 0.5) < fraction {
                age++;
            }
        }
        tracks[j] = mark | (age << 25u);
    }
}

// Keep the bed used by the cat, shadows and falling snow undisturbed.
@compute @workgroup_size(1)
fn press_paw() {
    let blocked = params.hold_mask | params.clear_mask | params.clean_mask;
    for (var k = 0u; k < 4u; k++) {
        let stamp = params.paw_prints[k];
        if stamp.y <= 0.0 { break; }
        let slot = u32(stamp.y) - 1u;
        if slot >= SLOTS || (blocked & (1u << slot)) != 0u {
            continue;
        }
        let surf = params.surface[slot];
        let x = stamp.x - surf.x0;
        let reach = 3.0 * params.cat_size;
        let end = min(x, surf.width - x);
        if end < reach || (slot != 0u && end < surface_corner(slot).y + reach) {
            continue;
        }
        if stamp.w > 0.0 {
            press_rest(slot, x, stamp.w, stamp.z);
            continue;
        }
        let u = x * surf.inv_col_w;
        let center = select(round(u * 2.0) * 0.5, floor(u) + 0.5, paw_step() == 1.0);
        let n = i32(surface_columns(slot));
        let radius = reach * surf.inv_col_w;
        let lo = max(0, i32(floor(center - radius)));
        let hi = min(n, i32(ceil(center + radius)));
        let mid = track_index(slot, min(u32(center), COLS - 1u));
        if atomicLoad(&relaxed[mid]) <= PAW_MIN {
            continue;
        }
        // Crossing an existing trail should not reopen a finished step.
        if (tracks[mid] & PAW) != 0u {
            continue;
        }
        // The front lip hides more of a far step. Vary the visible depth
        // and width with the local snow, once per step rather than per pixel.
        let grain = pcg(mid ^ params.seed);
        let pressure = ((grain >> 8u) % 3u) + select(0u, 1u, stamp.z > 0.0);
        let flags = PAW | (pressure << 29u);
        for (var c = lo; c < hi; c++) {
            let j = track_index(slot, u32(c));
            let h = atomicLoad(&relaxed[j]);
            if h <= PAW_MIN || h > PRESSED || tracks[j] != 0u {
                continue;
            }
            let offset = u32((f32(c) + 0.5 - center) / paw_step() + 3.0);
            tracks[j] = flags | (offset << 10u) | (h >> 4u);
        }
    }
}
