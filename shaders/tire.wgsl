// The wheel presses the loose surface. Its outline and both sides of the
// shallow hollow stay in screen points as the wheel rolls away.
fn track_imprint(slot: u32, local_x: f32, height: f32, depth: f32, px: f32) -> vec3f {
    // Keep the Dock's own cast shadow below the pile untouched.
    let reach = min(height, 3.5);
    if height <= 0.15 || depth < -RIM || depth >= reach {
        return vec3f(0.0);
    }
    let surf = params.surface[slot];
    let u = max(0.0, local_x * surf.inv_col_w);
    let c = min(u32(u), COLS - 1u);
    let mark = tracks_ro[track_index(slot, c)];
    if mark == 0u {
        return vec3f(0.0);
    }
    let bed = mark & PRESSED;
    let paw_code = mark >> 29u;
    let cover_limit = select(COVER, PAW_COVER, paw_code != 0u);
    let cover = f32(((mark >> 16u) & PRESSED) - bed) / f32(cover_limit);
    var exposed = (1.0 - smoothstep(0.0, 1.0, cover)) * smoothstep(0.15, 1.1, f32(bed) / FIXED);

    // Feather the ends inside the pressed columns, never into untouched snow.
    let offset = fract(u) - 0.5;
    let next = clamp(i32(c) + select(-1, 1, offset > 0.0), 0, i32(COLS) - 1);
    let neighbour = tracks_ro[track_index(slot, u32(next))];
    let sole = f32((mark >> 13u) & 7u);
    if paw_code > 0u {
        let u_snap = f32(c) + 0.5 - (f32(paw_code) - 4.0) * 0.5;
        let dx = (u - u_snap) * surf.col_w;
        let pressure = sole * exposed / 7.0;
        let scale_y = smoothstep(0.75, 2.5, height);
        let rx = 2.15;
        let ry = mix(0.50, 0.92, scale_y);
        let cy = mix(0.35, 0.65, scale_y);
        let p = vec2f(dx / rx, (depth - cy) / ry);
        let dist = length(p);
        let bowl = 1.0 - smoothstep(0.20, 1.0 + 0.35 * px, dist);
        // Upper-left light shadows the upper-left wall and catches the lower-right rim.
        let cup = clamp(0.88 - 0.30 * (p.x * 0.65 + p.y * 0.75), 0.52, 1.15);
        // Only add a gentle pad-and-toes hint at Retina where sub-point detail reads cleanly.
        let retina = 1.0 - smoothstep(0.55, 0.85, px);
        let pad = 1.0 - smoothstep(0.12, 0.50, length(p - vec2f(0.0, 0.24)));
        let t0 = 1.0 - smoothstep(0.08, 0.28, length(p - vec2f(-0.46, -0.32)));
        let t1 = 1.0 - smoothstep(0.08, 0.28, length(p - vec2f(0.0, -0.44)));
        let t2 = 1.0 - smoothstep(0.08, 0.28, length(p - vec2f(0.46, -0.32)));
        let imprint = 1.0 + 0.22 * retina * max(pad * 0.85, max(t0, max(t1, t2)));
        let rim = 1.0 - smoothstep(0.0, 0.36 + 0.35 * px, abs(dist - 1.08));
        let rim_light = rim * smoothstep(-0.35, 0.75, p.x * 0.45 + p.y * 0.85);
        let fade = 1.0 - smoothstep(0.65 * reach, reach, depth);
        return fade * vec3f(
            0.0,
            0.42 * pressure * bowl * cup * imprint,
            0.24 * pressure * rim_light,
        );
    }
    if sole > 0.0 {
        // The displaced bed already supplies the hollow. Only tint the packed snow.
        let adjacent = select(0.0, f32((neighbour >> 13u) & 7u), (neighbour >> 29u) == 0u);
        let blend = smoothstep(0.0, select(1.0, 0.5, adjacent == 0.0), abs(offset));
        let pressure = mix(sole, adjacent, blend) * exposed / 7.0;
        let shade = 1.0 - smoothstep(0.0, 1.1 + 0.5 * px, abs(depth - 0.25));
        let lip = 1.0 - smoothstep(0.0, 0.5 + 0.5 * px, abs(depth - 1.45));
        return vec3f(0.0, 0.30 * pressure * shade, 0.16 * pressure * lip);
    }
    if neighbour == 0u {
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
