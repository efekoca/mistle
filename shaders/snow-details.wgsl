// The windward rim in Alpine Village's "powder" group. The quadratic
// highlight below the houses runs into the straight lee slope at x ≈ 1300.
// Only this group stretches horizontally in the wide painting.
fn powder_rim(x: f32) -> f32 {
    let d = x - 888.0;
    let lee = max(0.0, d - 400.0);
    return 1631.0 + 0.0002 * (d * d - lee * lee);
}

struct SnowDetailOut {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) @interpolate(flat) opacity: f32,
    @location(2) @interpolate(flat) radius: f32, // Zero for a sheet of powder.
    @location(3) @interpolate(flat) fold: f32,
}

@vertex
fn snow_detail_vs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> SnowDetailOut {
    var out: SnowDetailOut;
    out.position = vec4f(0, 0, 0, 1);
    let wide = aurora.size.x == 5120.0;
    let village = aurora.motion.z == 1.0;
    let lamp = i / 8u;
    let crossing = aurora.motion.z == 3.0 && (wide || lamp < 4u);
    if aurora.strength == 0.0 || !(village || crossing) {
        return out;
    }

    let corner = 2.0 * vec2f(f32(v % 2u), f32(v / 2u)) - 1.0;
    let phase = curtain_phase();
    let motion = curtain_motion();
    let wind = aurora.motion.w;
    var seed = i + 37u;
    var point: vec2f;
    if crossing {
        // Slots 4..15 in the light pass belong to the river. Slots 16 and
        // 17 are the two extra path lights among the ultrawide pines.
        let light = bridge(select(lamp, lamp + 12u, lamp >= 4u), wide);
        let row = f32(i % 8u);
        let start = (row + 0.65 * rand(&seed)) / 8.0 + 0.37 * f32(lamp);
        let fall = 2.0 * fract(2.0 * phase / TAU + start) - 1.0;
        let lane = fract(0.618 * row + 0.28 * f32(lamp) + 0.13 * rand(&seed));
        let offset = vec2f(1.36 * (lane - 0.5) + (0.03 + 0.18 * wind) * fall, fall);
        // Constant velocity through the whole halo. Only the incident
        // light changes, reaching zero before a flake passes the rim.
        let lightness = 1.0 - smoothstep(0.42, 0.95, length(offset));
        out.opacity = (0.46 + 0.54 * motion) * lightness;
        out.radius = 1.85 + 0.62 * rand(&seed);
        point = light.centre + offset * light.radius;
    } else {
        // Three staggered gusts. Each lifts a low fan, a smaller torn fold
        // and a handful of grains that take off and settle independently.
        let gust = i / 16u;
        let part = i % 16u;
        let age = fract(phase / TAU + vec3f(0.04, 0.36, 0.73)[gust]);
        let fade = smoothstep(0.0, 0.22, age) * (1.0 - smoothstep(0.64, 1.0, age));
        let roll = 2.0 * phase + 2.4 * f32(gust);
        let centre = 775.0 + (710.0 + 90.0 * wind) * age + 18.0 * sin(roll);
        let lift = (0.62 + 0.48 * motion + 0.24 * wind) * (1.0 + 0.14 * cos(roll));
        if part < 2u {
            let torn = part == 1u;
            let curl = sin(3.0 * phase + 4.1 * f32(gust));
            let reach = (91.0 + 46.0 * age + 24.0 * wind) * select(1.0, 0.63, torn);
            let x = centre + select(0.0, -64.0 + 35.0 * curl, torn) + corner.x * reach;
            let height = select(44.0, 27.0, torn) * lift;
            out.uv = vec2f(corner.x, 0.5 - 0.5 * corner.y);
            out.fold = select(0.04 + 0.26 * curl, -0.25 - 0.31 * curl, torn);
            out.opacity = (0.16 + 0.28 * motion) * fade * select(1.0, 0.66, torn);
            point = vec2f(x, powder_rim(x) + select(4.0, 0.0, torn) - height * out.uv.y);
        } else {
            let hop = fract(age * (2.0 + f32(part % 3u)) + rand(&seed));
            let arc = 4.0 * hop * (1.0 - hop);
            let x = centre + 194.0 * (rand(&seed) - 0.5) + (hop - 0.5) * (58.0 + 60.0 * wind);
            let height = (10.0 + 29.0 * rand(&seed)) * lift * arc;
            out.opacity = (0.25 + 0.40 * motion) * fade * arc * arc;
            out.radius = 1.14 + 0.67 * rand(&seed);
            point = vec2f(x, powder_rim(x) - height);
        }
        point.x *= aurora.size.x / 3840.0;
    }

    if out.radius > 0.0 {
        out.uv = corner * 5.0; // Include the filter footprint on a 1152-wide surface.
        point += out.uv;
    }
    out.opacity *= aurora.strength;
    point.y += select(0.0, 144.0, aurora.size.y == 2400.0);
    let screen = (point - aurora.crop.xy) / aurora.crop.zw;
    out.position = vec4f(screen * vec2f(2, -2) + vec2f(-1, 1), 0, 1);
    return out;
}

@fragment
fn snow_detail_fs(in: SnowDetailOut) -> @location(0) vec4f {
    let pixel = max(fwidth(in.uv.y), 1e-3);
    var tint: vec3f;
    var mask: f32;
    if in.radius == 0.0 {
        // Two angular crests catch skylight along different planes. A
        // softer, wider foot blends back into the blue of the snow.
        let y = in.uv.y;
        let x = in.uv.x - 0.48 * y;
        let fan = max(0.0, 1.0 - 1.42 * abs(x - in.fold));
        let lip = max(0.0, 1.0 - 2.0 * abs(x + 0.39));
        let height = 0.15 + max(0.78 * fan, 0.39 * lip);
        let edge = 0.14 + max(0.48 * fan, 0.22 * lip);
        let facet = 1.0 - smoothstep(0.0, 0.15 + 0.5 * pixel, abs(y - edge));
        let veil = 1.0 - smoothstep(0.26 * height, height, y);
        let taper = (1.0 - smoothstep(0.41, 1.0, abs(in.uv.x))) * smoothstep(0.0, 0.24, y);
        mask = taper * (0.66 * veil + 0.39 * facet);
        tint = mix(vec3f(0.62, 0.82, 1.0), vec3f(0.89, 0.96, 1.0), facet);
    } else {
        // A compact bevel with a filtered edge, down to a single texel.
        let p = abs(in.uv);
        let d = max(p.x, p.y) + 0.43 * min(p.x, p.y);
        let lit = aurora.motion.z == 3.0;
        let r = max(in.radius, select(0.47, 0.54, lit) * pixel);
        mask = 1.0 - smoothstep(r - 0.55 * pixel, r + 0.55 * pixel, d);
        let gold = mix(vec3f(1.0, 0.81, 0.20), vec3f(1.0, 0.97, 0.55), mask);
        tint = select(vec3f(0.90, 0.97, 1.0), gold, lit);
    }
    let a = in.opacity * mask;
    return vec4f(tint * a, a); // Premultiplied, encoded Display P3.
}
