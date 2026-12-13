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
    let cover = f32((mark >> 16u) - bed) / f32(COVER);
    var exposed = (1.0 - smoothstep(0.0, 1.0, cover)) * smoothstep(0.15, 1.1, f32(bed) / FIXED);

    // Feather the ends inside the pressed columns, never into untouched snow.
    let offset = fract(u) - 0.5;
    let next = clamp(i32(c) + select(-1, 1, offset > 0.0), 0, i32(COLS) - 1);
    let neighbour = tracks_ro[track_index(slot, u32(next))];
    let sole = f32((mark >> 13u) & 7u);
    if sole > 0.0 {
        // Interpolate pressure across the boot, leaving a shallow blue
        // hollow and a soft illuminated edge just under the snow line.
        let adjacent = f32((neighbour >> 13u) & 7u);
        let pressure = mix(sole, adjacent, abs(offset)) * exposed / 7.0;
        let recess = min(0.95, height * 0.32) * pressure;
        let d = depth - recess;
        let shade = 1.0 - smoothstep(0.0, 1.1 + 0.5 * px, abs(d - 0.25));
        let lip = 1.0 - smoothstep(0.0, 0.5 + 0.5 * px, abs(d - 1.45));
        return vec3f(recess, 0.44 * pressure * shade, 0.28 * pressure * lip);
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
