// Columns from one place of a print to the next. Three bits reach across a large one in whole columns.
fn paw_step() -> f32 {
    return select(0.5, 1.0, params.cat_size > 1.0);
}

fn paw_exposure(mark: u32) -> f32 {
    let age = smoothstep(0.0, 15.0, f32((mark >> 25u) & 15u));
    let fill = f32((mark >> 16u) & 511u);
    let soft = smoothstep(2.5, 6.5, f32(mark & 511u) / 16.0);
    return soft * age * (1.0 - smoothstep(0.0, f32(PAW_COVER), fill));
}

fn rest_depth(mark: u32) -> f32 {
    let level = (((mark >> 29u) & 3u) << 3u) | ((mark >> 10u) & 7u);
    return f32(level) * (1.0 / 32.0) * paw_exposure(mark);
}

fn rest_hollow(mark: u32, neighbour: u32, offset: f32, depth: f32) -> vec4f {
    let here = rest_depth(mark);
    var there = 0.0;
    var blend = 2.0 * abs(offset);
    if (neighbour & (PAW | REST)) == (PAW | REST) {
        there = rest_depth(neighbour);
        blend = abs(offset);
    }
    let dent = params.cat_size * mix(here, there, blend) * (1.0 - smoothstep(1.25, 3.5, depth));
    return vec4f(dent, 0.0, 0.0, 0.0);
}

// Only the top contour is visible from the side. A compact quartic
// joins the untouched surface with zero slope at both ends. Its derivative
// feeds the pile's own lighting, with no separate colour on the snow face.
fn paw_hollow(mark: u32, neighbour: u32, dx: f32, blend: f32, depth: f32) -> vec4f {
    let pressure = f32((mark >> 29u) & 3u);
    let radius = params.cat_size * (2.4 + 0.20 * pressure);
    let t = dx / radius;
    let shoulder = max(0.0, 1.0 - t * t);
    if shoulder == 0.0 { return vec4f(0.0); }
    // Neighbouring columns receive different flakes. Blend the cover
    // across each boundary so a partly buried hollow has no vertical seam.
    // A step at the edge of a body hollow must meet it at the crest.
    let same = (neighbour & (PAW | REST)) == PAW;
    let adjacent = select(0.0, paw_exposure(neighbour), same);
    let exposed = mix(paw_exposure(mark), adjacent, select(2.0 * blend, blend, same));
    let dent = params.cat_size * (0.26 + 0.15 * pressure) * exposed
        * (1.0 - smoothstep(1.25, 3.5, depth));
    return vec4f(dent * shoulder * shoulder, 0.0, 0.0, 4.0 * dent * shoulder * t / radius);
}

// The wheel presses the loose surface. Its outline and both sides of the
// shallow hollow stay in screen points as the wheel rolls away.
fn track_imprint(slot: u32, local_x: f32, height: f32, depth: f32, px: f32) -> vec4f {
    // Keep the Dock's own cast shadow below the pile untouched.
    let reach = min(height, 3.5);
    if height <= 0.15 || depth < -RIM || depth >= reach {
        return vec4f(0.0);
    }
    let surf = params.surface[slot];
    let u = max(0.0, local_x * surf.inv_col_w);
    let c = min(u32(u), COLS - 1u);
    let mark = tracks_ro[track_index(slot, c)];
    if mark == 0u {
        return vec4f(0.0);
    }
    let offset = fract(u) - 0.5;
    let next = clamp(i32(c) + select(-1, 1, offset > 0.0), 0, i32(COLS) - 1);
    let neighbour = tracks_ro[track_index(slot, u32(next))];
    if (mark & PAW) != 0u {
        let x = local_x + surf.x0;
        let sink = clamp(height * 0.3, 0.0, 6.0);
        let grow = max(0.0, sink - 2.0) * 0.75;
        var visible = 1.0;
        for (var i = 0u; i < 4u; i++) {
            let span = params.cat_contact[i];
            if span.w == f32(slot + 1u) {
                let submerged = 1.0 - smoothstep(sink + RIM, sink + RIM + 1.0, span.z);
                let gap = max((span.x - grow) - x, x - (span.y + grow));
                visible = min(visible, mix(1.0, smoothstep(0.0, 1.8, gap), submerged));
            }
        }
        if (mark & REST) != 0u {
            return visible * rest_hollow(mark, neighbour, offset, depth);
        }
        let dx = (offset + paw_step() * (f32((mark >> 10u) & 7u) - 3.0)) * surf.col_w;
        return visible * paw_hollow(mark, neighbour, dx, abs(offset), depth);
    }
    let bed = mark & PRESSED;
    let cover = f32(((mark >> 16u) & PRESSED) - bed) / f32(COVER);
    var exposed = (1.0 - smoothstep(0.0, 1.0, cover)) * smoothstep(0.15, 1.1, f32(bed) / FIXED);

    // Feather the ends inside the pressed columns, never into untouched snow.
    let sole = f32((mark >> 13u) & 7u);
    if sole > 0.0 {
        // The displaced bed already supplies the hollow. Only tint the packed snow.
        let adjacent = f32((neighbour >> 13u) & 7u);
        let blend = smoothstep(0.0, select(1.0, 0.5, adjacent == 0.0), abs(offset));
        let pressure = mix(sole, adjacent, blend) * exposed / 7.0;
        let shade = 1.0 - smoothstep(0.0, 1.1 + 0.5 * px, abs(depth - 0.25));
        let lip = 1.0 - smoothstep(0.0, 0.5 + 0.5 * px, abs(depth - 1.45));
        return vec4f(0.0, 0.30 * pressure * shade, 0.16 * pressure * lip, 0.0);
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
    return fade * vec4f(recess, cut * pressure * shade, 0.26 * pressure * light * (0.7 + grit), 0.0);
}
