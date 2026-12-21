// A broad heel with two lobes, and four separate toe wells. Mirror across
// the walking axis so each pair of toes only needs one distance sample.
fn paw_imprint(mark: u32, dx: f32, height: f32, depth: f32, px: f32) -> vec3f {
    let side = select(-1.0, 1.0, (mark & PAW_NEAR) != 0u);
    let span = min(6.0, height);
    let cy = 0.5 * span + side * 0.5 * smoothstep(4.0, 6.0, height);
    let dy = depth - cy;
    let x = select(dx, -dx, (mark & PAW_LEFT) != 0u);
    let y = dy * (6.0 / max(span, 1.5));
    let p = vec2f(x + 0.10 * side * y, abs(y - 0.10 * side * x));
    let heel = length((p - vec2f(-1.37, 0.65)) * vec2f(1.0, 0.94)) - 0.88;
    let palm = length((p - vec2f(-0.79, 0.0)) * vec2f(1.0, 0.86)) - 0.97;
    let pad = min(heel, palm) - 0.10 * saturate(1.0 - 2.5 * abs(heel - palm));
    let inner = length((p - vec2f(1.61, 0.76)) * vec2f(0.82, 1.0)) - 0.55;
    let outer = length((p - vec2f(0.48, 1.91)) * vec2f(0.86, 1.0)) - 0.53;
    let d = min(pad, min(inner, outer));
    let aa = 0.55 * px + 0.05;
    let shade = 1.0 - smoothstep(-aa, aa, d);
    let lip = 1.0 - smoothstep(0.0, aa + 0.18, abs(d - 0.32));
    let contact = smoothstep(0.0, 15.0, f32((mark >> 25u) & 15u));
    let fill = smoothstep(0.0, f32(PAW_COVER), f32((mark >> 16u) & 511u));
    let strength = contact * (1.0 - fill) * smoothstep(1.5, 3.6, height);
    // Light catches the lower wall of the recessed pad.
    let light = saturate(0.50 + 0.17 * dx + 0.31 * dy);
    let wall = smoothstep(-0.95, 0.0, d) * light;
    return vec3f(0.0, strength * shade * (1.0 - 0.32 * wall), strength * lip * (0.21 + 0.55 * light));
}

// The wheel presses the loose surface. Its outline and both sides of the
// shallow hollow stay in screen points as the wheel rolls away.
fn track_imprint(slot: u32, local_x: f32, height: f32, depth: f32, px: f32) -> vec3f {
    // Keep the Dock's own cast shadow below the pile untouched.
    let reach = min(height, 3.5);
    if height <= 0.15 || depth < -RIM || depth >= min(height, 6.2) {
        return vec3f(0.0);
    }
    let surf = params.surface[slot];
    let u = max(0.0, local_x * surf.inv_col_w);
    let c = min(u32(u), COLS - 1u);
    let mark = tracks_ro[track_index(slot, c)];
    if mark == 0u {
        return vec3f(0.0);
    }
    if (mark & PAW) != 0u {
        let dx = (fract(u) - 0.5 + 0.5 * (f32((mark >> 10u) & 7u) - 3.0)) * surf.col_w;
        return paw_imprint(mark, dx, height, depth, px);
    }
    if depth >= reach { return vec3f(0.0); }
    let bed = mark & PRESSED;
    let cover = f32(((mark >> 16u) & PRESSED) - bed) / f32(COVER);
    var exposed = (1.0 - smoothstep(0.0, 1.0, cover)) * smoothstep(0.15, 1.1, f32(bed) / FIXED);

    // Feather the ends inside the pressed columns, never into untouched snow.
    let offset = fract(u) - 0.5;
    let next = clamp(i32(c) + select(-1, 1, offset > 0.0), 0, i32(COLS) - 1);
    let neighbour = tracks_ro[track_index(slot, u32(next))];
    let sole = f32((mark >> 13u) & 7u);
    if sole > 0.0 {
        // The displaced bed already supplies the hollow. Only tint the packed snow.
        let adjacent = f32((neighbour >> 13u) & 7u);
        let blend = smoothstep(0.0, select(1.0, 0.5, adjacent == 0.0), abs(offset));
        let pressure = mix(sole, adjacent, blend) * exposed / 7.0;
        let shade = 1.0 - smoothstep(0.0, 1.1 + 0.5 * px, abs(depth - 0.25));
        let lip = 1.0 - smoothstep(0.0, 0.5 + 0.5 * px, abs(depth - 1.45));
        return vec3f(0.0, 0.30 * pressure * shade, 0.16 * pressure * lip);
    }
    if neighbour == 0u || (neighbour & PAW) != 0u {
        exposed *= 1.0 - smoothstep(0.0, 0.5, abs(offset));
    }

    // Broad changes in packing break up the trail. Smaller clumps roughen
    // the lip without punching individual holes through the silhouette.
    let x = surf.x0 + local_x;
    let pack = noise(vec2f(0.063 * x, 11.0));
    let clump = noise(vec2f(0.19 * x, 23.0));
    let grit = noise(vec2f(0.58 * x, 51.0)) - 0.5;
    let pressure = exposed * smoothstep(0.2, 0.8, mix(pack, clump, 0.42));
    let recess = min(0.32, 0.14 * height) * pressure * (0.72 + 0.24 * clump + 0.22 * grit);

    // A cool, broken seam in the pressed bed. Let it widen in deep snow and
    // break along the grain rather than stamping each lug into the silhouette.
    let width = min(1.22, 0.46 * height);
    let d = depth - recess - width * (0.66 + 0.47 * clump + 0.26 * grit);
    let shade = 1.0 - smoothstep(0.0, 0.96 * width + 0.45 * px, abs(d));
    let seam = noise(vec2f(0.31 * (x - 0.85 * depth), 31.0));
    let cut = mix(0.27, 0.62, smoothstep(0.24, 0.73, seam));
    let lip = abs(d - width * (0.94 + 0.4 * grit));
    let light = 1.0 - smoothstep(0.0, 0.38 * width + 0.5 * px, lip);
    let fade = 1.0 - smoothstep(0.6 * reach, reach, depth);
    return fade * vec3f(recess, cut * pressure * shade, 0.26 * pressure * light * (0.7 + grit));
}
