// Small patches of light over the winter HEICs. All positions are in the
// original drawings, before the laptop extension and the screen's fill crop.
const FLUE = 1u;
const WINDOW = 2u;
const LANTERN = 3u;
const GLINT = 4u;

struct Patch {
    centre: vec2f,
    radius: vec2f,
    kind: u32,
}

fn flue(house: vec3f, mouth: vec2f) -> Patch {
    return Patch(house.xy + (mouth + vec2f(50, -84)) * house.z, vec2f(100, 84) * house.z, FLUE);
}

fn window_light(house: vec3f, pane: vec4f) -> Patch {
    return Patch(house.xy + pane.xy * house.z, pane.zw * house.z * 1.45, WINDOW);
}

fn alpine(i: u32, wide: bool) -> Patch {
    // Foot of each gable and its scale. The road widens separately.
    let main = select(vec3f(1269, 1480, 1.03), vec3f(1614, 1488, 1.07), wide);
    let left = select(vec3f(828, 1449, 0.76), vec3f(1184, 1458, 0.78), wide);
    let rear = select(vec3f(1641, 1393, 0.61), vec3f(2086, 1394, 0.65), wide);
    switch i {
        case 0u: { return flue(main, vec2f(87, -235)); }
        case 1u: { return Patch(vec2f(select(1794.0, 2278.0, wide), 1483.5), vec2f(104), LANTERN); }
        case 2u: { return Patch(vec2f(select(2261.0, 2888.0, wide), 1401.13), vec2f(76), LANTERN); }
        case 3u: { return window_light(main, vec4f(-54.5, -47, 47, 46)); }
        case 4u: { return window_light(main, vec4f(12.5, -47, 39, 44)); }
        case 5u: { return window_light(main, vec4f(-18.5, -128.5, 27, 33)); }
        case 6u: { return window_light(main, vec4f(141, -57.3, 30, 35)); }
        case 7u: { return window_light(left, vec4f(57, -51.5, 36, 41)); }
        case 8u: { return window_light(left, vec4f(20.5, -130, 25, 26)); }
        case 9u: { return window_light(rear, vec4f(-50, -48.5, 32, 39)); }
        case 10u: { return window_light(rear, vec4f(12.5, -46.5, 31, 37)); }
        default: { return Patch(); }
    }
}

// Horizontal offset from the pier light, depth from the waterline and
// half-length of individual highlights, clear of the pilings and the bow.
const LAKE = array(
    vec3f(-3, 3, 21), vec3f(5, 12, 16), vec3f(-3, 21, 26),
    vec3f(6, 28, 15), vec3f(-7, 38, 23), vec3f(-4, 52, 22),
    vec3f(-3, 64, 28), vec3f(9, 77, 24), vec3f(0, 83, 34),
    vec3f(-12, 92, 30), vec3f(7, 104, 28), vec3f(11, 112, 23),
);

fn pine(i: u32, wide: bool) -> Patch {
    let cabin = select(vec3f(1138, 1542, 1.22), vec3f(1460, 1542, 1.24), wide);
    let pier = cabin.xy + vec2f(348, -39) * cabin.z;
    switch i {
        case 0u: { return flue(cabin, vec2f(-12, -154)); }
        case 1u: { return Patch(pier, vec2f(96), LANTERN); }
        case 2u: { return window_light(cabin, vec4f(28.5, -31.5, 31, 24)); }
        case 3u: { return window_light(cabin, vec4f(-37, -79.5, 10.4, 11.4)); }
        default: {
            let mark = LAKE[i - 4u];
            let water = vec2f(pier.x, cabin.y + 54.0 * cabin.z);
            return Patch(water + mark.xy, vec2f(mark.z, 12), GLINT);
        }
    }
}

// Depth, sideways stagger and half-length along the two sloping reflections.
const STREAM = array(
    vec3f(0.05, 2, 22), vec3f(0.13, -4, 34), vec3f(0.22, 5, 44),
    vec3f(0.33, -7, 52), vec3f(0.45, 6, 58), vec3f(0.58, -5, 48),
);

fn bridge(i: u32, wide: bool) -> Patch {
    let x = select(1780.0, 2420.0, wide);
    let right = (i % 2u) == 1u;
    if i < 2u {
        return Patch(vec2f(x + select(-340.0, 340.0, right), 1163.7), vec2f(126), LANTERN);
    }
    if i < 4u {
        let head = select(vec2f(-740.9, 1377.4), vec2f(780.9, 1367.4), right);
        return Patch(vec2f(x, 0) + head, vec2f(103), LANTERN);
    }
    // Only the ultrawide drawing has path lights in the two forest clearings.
    if i >= 16u {
        let head = select(vec2f(392.8, 1411.6), vec2f(4667.2, 1403.6), right);
        return Patch(head, vec2f(93), LANTERN);
    }
    let mark = STREAM[(i - 4u) / 2u];
    let top = x + select(-168.0, 152.0, right);
    let drift = select(-115.0, -105.0, right);
    let p = vec2f(top + drift * mark.x + mark.y, 1556.0 + 190.0 * mark.x);
    return Patch(p, vec2f(mark.z, 12), GLINT);
}

struct CozyOut {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) @interpolate(flat) kind: u32,
    @location(2) @interpolate(flat) light: f32,
    @location(3) clearance: f32,
}

@vertex
fn cozy_vs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> CozyOut {
    let wide = aurora.size.x == 5120.0;
    var spot: Patch;
    switch u32(aurora.motion.z) {
        case 1u: { spot = alpine(i, wide); }
        case 2u: { spot = pine(i, wide); }
        case 3u: { spot = bridge(i, wide); }
        default: {}
    }
    // Empty slots make degenerate strips. By day only the chimneys are at work.
    if aurora.strength == 0.0 && (spot.kind != FLUE || aurora.air.x * aurora.air.w == 0.0) {
        spot = Patch();
    }
    var out: CozyOut;
    out.uv = 2.0 * vec2f(f32(v % 2u), f32(v / 2u)) - 1.0;
    out.kind = spot.kind;
    let phase = curtain_phase();
    let motion = curtain_motion();
    let seed = f32(i) * 2.4;
    if spot.kind == GLINT {
        // Follow the water towards the viewer. Wave crests slide sideways
        // and widen as they catch the light, then fade back into the HEIC.
        let lake = aurora.motion.z == 2.0;
        let depth = (spot.centre.y - select(1556.0, 1608.0, lake)) / 120.0;
        let swell = 10.0 * depth - 3.0 * phase + select(0.0, 1.8, !lake && i % 2u == 1u);
        let ripple = sin(phase * 2.0 + seed);
        let shine = 0.5 + 0.38 * cos(swell) + 0.12 * ripple;
        let sway = vec2f(8.0 * sin(swell) + 4.0 * ripple, 2.8 * sin(swell + 0.7));
        spot.centre += sway * (0.32 + 0.86 * motion) * select(1.0, 0.65, lake);
        spot.radius.x *= 0.68 + 0.48 * shine;
        out.light = (0.16 + 0.27 * motion) * (1.0 - 0.52 * depth) * (0.12 + 0.88 * shine);
        // Fade before the last piling or the projecting edge of the ice.
        let p = spot.centre + out.uv * spot.radius;
        if lake {
            let piling = select(1531.0, 1860.0, wide);
            out.clearance = p.x - piling + max(0.0, p.y - 1634.0);
        } else {
            let ice = select(1585.0, 2225.0, wide);
            out.clearance = p.x - ice + 1.4 * (p.y - 1568.0);
        }
    } else if spot.kind == WINDOW || spot.kind == LANTERN {
        let rate = select(2.0, 3.0, i % 2u == 1u);
        let pulse = 0.5 + 0.36 * cos(rate * phase + seed) + 0.14 * sin(phase + seed * 1.7);
        out.light = 0.08 + (0.18 + 0.32 * motion) * pulse;
        spot.radius *= 1.0 - (1.0 - pulse) * (0.12 + 0.20 * motion);
    }
    let top = select(0.0, 144.0, aurora.size.y == 2400.0);
    let point = spot.centre + out.uv * spot.radius + vec2f(0, top);
    let screen = (point - aurora.crop.xy) / aurora.crop.zw;
    out.position = vec4f(screen * vec2f(2, -2) + vec2f(-1, 1), 0, 1);
    return out;
}

// By day the smoke has to show against pale mist, so it is whiter and thicker.
fn woodsmoke_tint() -> vec3f {
    return mix(vec3f(0.88, 0.94, 1.0), vec3f(1.0), aurora.air.x);
}

fn woodsmoke(uv: vec2f, village: bool, seed: f32) -> f32 {
    // Height above the flue in unscaled house coordinates. Follow the
    // painted S-bend in the village and the longer diagonal elsewhere.
    let u = 0.5 - 0.5 * uv.y;
    let h = 168.0 * u;
    let tip = smoothstep(120.0, 170.0, h);
    let bend = -11.0 * smoothstep(10.0, 50.0, h) + 60.0 * smoothstep(54.0, 99.0, h) + 35.0 * tip * tip;
    let path = select(u * (18.0 + 66.0 * u), bend, village);

    // Advect both the curl and the denser parts of the plume upwards.
    // The foot stays fixed even as the wind carries the tip to the right.
    let motion = curtain_motion();
    let phase = curtain_phase();
    let roll = 11.0 * u - 3.0 * phase + 0.5 * sin(4.0 * u - phase) + seed;
    let eddy = sin(18.0 * u - 5.0 * phase + 0.9 + 2.0 * seed);
    let curl = sin(roll) + 0.31 * eddy;
    let wind = 24.0 * u * u * aurora.motion.w;
    let drift = wind + (3.5 + 9.0 * motion) * smoothstep(0.0, 0.42, u) * curl;
    let dx = 100.0 * uv.x + 50.0 - path - drift;
    let elbow = select(0.0, 1.0 - smoothstep(0.0, 23.0, abs(h - 77.0)), village);
    let width = (8.0 + 6.0 * smoothstep(0.0, 0.36, u) + 11.0 * elbow)
              * (1.0 - 0.72 * smoothstep(0.52, 1.0, u)) * (1.0 + 0.15 * eddy);
    let wisp = 1.0 - smoothstep(0.08, 1.0, abs(dx) / width);
    let fade = smoothstep(0.0, 9.0, h) * (1.0 - smoothstep(0.43, 0.99, u));
    let density = 0.66 + 0.26 * cos(roll) + 0.08 * eddy;
    return (0.19 + 0.24 * motion) * wisp * fade * density;
}

@fragment
fn cozy_fs(in: CozyOut) -> @location(0) vec4f {
    let pixel = fwidth(in.uv.y);
    let p = abs(in.uv);
    var tint: vec3f;
    var a: f32;
    if in.kind == FLUE {
        tint = woodsmoke_tint();
        a = woodsmoke(in.uv, aurora.motion.z == 1.0, 0.0);
    } else if in.kind == GLINT {
        // Filter thin, tapered flecks when the same library draws Home's preview.
        let height = min(0.95, max(0.41, 0.62 * pixel));
        let edge = abs(in.uv.y + 0.05 * in.uv.x) / height + 0.75 * p.x * p.x;
        let mask = (1.0 - smoothstep(0.12, 1.0, edge)) * (1.0 - smoothstep(0.65, 1.0, p.x));
        tint = mix(vec3f(1.0, 0.67, 0.31), vec3f(1.0, 0.92, 0.64), mask);
        a = in.light * mask * (0.41 / height) * smoothstep(0.0, 7.0, in.clearance);
    } else {
        let window = in.kind == WINDOW;
        let r = length(p);
        let halo = 1.0 - smoothstep(0.12, 1.0, r);
        let glass = select(r * 1.65, max(p.x, p.y), window);
        let core = 1.0 - smoothstep(0.15, 0.41, glass);
        tint = mix(vec3f(1.0, 0.74, 0.36), vec3f(1.0, 0.95, 0.73), core);
        a = in.light * (0.72 * halo + 0.28 * core);
    }
    let smoke = max(aurora.strength, 1.5 * aurora.air.x * aurora.air.w);
    a *= select(aurora.strength, smoke, in.kind == FLUE);
    return vec4f(tint * a, a); // Premultiplied, encoded Display P3.
}
