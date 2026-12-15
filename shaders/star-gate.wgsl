const gate_radius = vec2f(14.0, 44.3);
const gate_foot = vec2f(3.0, -0.6);
const gate_ice = 0x74f7efu;

fn gate_cut(y: f32) -> f32 {
    let v = (y - gate_foot.y) / gate_radius.y + 1.0;
    if abs(v) > 1.0 {
        // Above and below the aperture the mask clears the entire gate.
        return -65.0;
    }
    return gate_foot.x + gate_radius.x * (1.0 - sqrt(max(0.0, 1.0 - v * v)));
}

// Palette values are already encoded Display P3.
fn gate_rgb(hex: u32) -> vec3f {
    return vec3f(vec3u(hex >> 16u, (hex >> 8u) & 255u, hex & 255u)) / 255.0;
}

fn gate_paint(dst: vec4f, hex: u32, alpha: f32) -> vec4f {
    return mix(dst, vec4f(gate_rgb(hex), 1.0), saturate(alpha));
}

fn gate_gradient(t: f32, a: u32, b: u32, c: u32, d: u32, e: u32) -> vec3f {
    let u = t * 4.0;
    var color = mix(gate_rgb(a), gate_rgb(b), saturate(u));
    color = mix(color, gate_rgb(c), saturate(u - 1.0));
    color = mix(color, gate_rgb(d), saturate(u - 2.0));
    return mix(color, gate_rgb(e), saturate(u - 3.0));
}

fn gate_glow(p: vec2f, radius: vec2f) -> f32 {
    let r = length(p / radius);
    return max(max(1.0 - 1.74 * r, 0.74 - 0.96 * r), max(0.3 - 0.3 * r, 0.0));
}

fn gate_star(p: vec2f, radius: vec2f, px: f32) -> f32 {
    let q = abs(p);
    let n = select(vec2f(3.714, 1.0), vec2f(1.0, 3.714), q.x * radius.y > q.y * radius.x) / radius;
    let edge = (dot(q, n) - 1.0) * inverseSqrt(dot(n, n));
    let d = max(edge, max(q.x - radius.x, q.y - radius.y));
    return saturate(0.5 - d / px) * saturate(radius.x / px);
}

fn gate_hem(u: f32, t: f32, band: f32) -> f32 {
    return -47.0 - 14.0 * band + 9.0 * sin(u * 4.3 - t * 1.7 + 2.0 * band)
        + 3.0 * sin(u * 8.6 + t * 1.1 + band);
}

// Trace the slanted curtain back to its hem and integrate overlapping strands.
fn gate_curtain(p: vec2f, t: f32, band: f32, px: f32) -> f32 {
    let x = p.x / 37.0;
    let dy = gate_hem(x, t, band) - p.y;
    if dy <= -0.65 * px {
        return 0.0;
    }
    let u = x + (5.0 + 2.0 * cos(t + x * 6.283)) * saturate(dy / 25.0) / 37.0;
    let v = saturate((gate_hem(u, t, band) - p.y) / 25.0);
    let wave = sin(3.141593 * u);
    let light = (0.20 + 0.56 * wave * wave) * (0.86 + 0.14 * cos(t * 4.0 + u * 23.0));
    let a = light * max(1.0 - 1.5 * v, 0.5 - 0.5 * v);
    let strands = (abs(fract(u * 32.0) - 0.5) - 0.25) * saturate(1.2 - 1.3 * px);
    return a * (1.75 - 0.75 * a + 0.44 * strands) * saturate(0.5 + dy / (1.3 * px));
}

fn gate_sky(p: vec2f, t: f32, px: f32) -> vec3f {
    var sky = gate_gradient(1.0 + p.y / 94.0, 0x0c1742, 0x18306b, 0x305a9b, 0xcd96b4, 0x48619a);
    sky = mix(sky, gate_rgb(0x00cab9), 0.52 * gate_glow(p - vec2f(18.0, -46.0), vec2f(24.0, 37.0)));
    sky = mix(sky, gate_rgb(0x72ffd8), gate_curtain(p, t, 0.0, px));
    sky = mix(sky, gate_rgb(0x76c9ff), gate_curtain(p, t, 1.0, px));
    let cell = vec2f(7.0, 10.8);
    let grid = (p - vec2f(2.0, -85.0)) / cell;
    let seed = dot(floor(grid), vec2f(13.0, 71.0));
    let jitter = fract((seed + 7.0) * vec3f(0.75488, 0.56984, 0.43819));
    let q = (fract(grid) - 0.5) * cell - (jitter.xy - 0.5) * (cell - 3.0);
    let star = gate_star(q, vec2f(1.0, 1.4) * (0.27 + 0.33 * jitter.z), px);
    return mix(sky, gate_rgb(0xeeffff), star * (0.55 + 0.39 * sin(2.8 * t + seed)));
}

fn gate_pass(p: vec2f, sky: vec3f, px: f32) -> vec3f {
    let x = p.x;
    let y = p.y;
    let aa = 1.0 / (1.4 * px);
    let west = -38.0 + max((6.0 - x) * 1.5, (x - 6.0) * 1.2);
    let east = -40.0 + max((29.0 - x) * 1.25, (x - 29.0) * (4.0 / 7.0));
    let ridge = min(west, min(-26.0 - 0.8 * (x - 16.0), east));
    var color = mix(sky, gate_rgb(0x30376a), saturate(0.5 + (y - ridge) * aa));
    let left = select(max(-31.0 - (x - 4.0), -34.0 + 0.5 * (x - 7.0)), -29.0 - x, x < 4.0);
    let right = select(-33.0 + max((24.0 - x) * 0.875, x - 24.0),
        -37.0 + max((29.0 - x) * 1.25, (x - 29.0) * 0.5), x > 25.0);
    color = mix(color, gate_rgb(0xd5ddfe), saturate(0.5 + min(y - west, left - y) * aa));
    color = mix(color, gate_rgb(0xf8cfdd), saturate(0.5 + min(y - east, right - y) * aa));

    let summit = -35.0 + max((18.0 - x) * 1.2, (x - 18.0) * (4.0 / 3.0));
    let hill = -31.0 + max((9.0 - x) * 0.4, (x - 9.0) * 0.5);
    let middle = min(min(hill, summit), -23.0 + (27.0 - x) / 3.0);
    color = mix(color, gate_rgb(0x203469), saturate(0.5 + (y - middle) * aa));
    let shadow = -27.0 + min((16.0 - x) * 0.25, (16.0 - x) * 4.0);
    let snow = select(-29.0 + max((14.0 - x) * (2.0 / 3.0), x - 14.0),
        -32.0 + max((18.0 - x) * (4.0 / 3.0), (x - 18.0) * (2.0 / 3.0)), x > 15.0);
    color = mix(color, gate_rgb(0xa5b5ed), saturate(0.5 + min(y + 17.0 + x, shadow - y) * aa));
    let peak = -35.0 + max(18.0 - x, (x - 18.0) * (5.0 / 3.0));
    return mix(color, gate_rgb(0xf6e8fe), saturate(0.5 + min(y - peak, snow - y) * aa));
}

fn gate_world(p: vec2f, t: f32, px: f32) -> vec3f {
    let forest = gate_rgb(0x151e4e);
    let slope = p.y + 14.0 + p.x * (11.0 / 36.0);
    if slope >= px {
        return forest;
    }
    var color = gate_sky(p, t, px);
    if p.y > -41.0 {
        color = gate_pass(p, color, px);
        // Only the nearest fir can cover the sample. Test its three tiers together.
        let heights = array(4.73f, 10.66f, 13.16f, 9.97f, 4.67f, 8.36f, 12.80f);
        let i = clamp(round((p.x - 3.0) / 5.0), 0.0, 6.0);
        let x = 3.0 + 5.0 * i;
        let h = heights[u32(i)];
        let dy = p.y + 12.0 + x * 0.28 + h * vec3f(1.0, 0.68, 0.36);
        let tiers = max(abs(p.x - x) - dy * vec3f(0.9, 1.4, 1.9) / (0.51 * h), dy - 0.51 * h);
        let trees = min(tiers.x, min(tiers.y, tiers.z));
        color = mix(color, forest, saturate(0.5 - min(-slope, trees) / px));
    }
    return color;
}

// Scale the implicit ellipse by its gradient. The box bounds the error at
// the tips while the opening is still a narrow slit.
fn gate_distance(q: vec2f, radius: vec2f) -> f32 {
    let v = q / radius;
    let k = max(length(v), 0.0001);
    let d = (k - 1.0) * k / max(length(v / radius), k / radius.y);
    let box = abs(q) - radius;
    return max(d, max(box.x, box.y));
}

fn gate_stroke(d: f32, width: f32, px: f32) -> f32 {
    return min(saturate(0.5 + (0.5 * width - abs(d)) / px), width / px);
}

fn gate_rim(dst: vec4f, d: f32, y: f32, a: f32, px: f32) -> vec4f {
    var c = gate_paint(dst, 0x2ca9f8, 0.09 * a * gate_stroke(d, 10.0 * a, px));
    c = gate_paint(c, 0x68f8f4, 0.19 * a * gate_stroke(d, 5.0 * a, px));
    c = gate_paint(c, 0x7781ff, 0.76 * a * gate_stroke(d, 2.3 * a, px));
    let iris = gate_gradient(y, 0xfaeba8, 0x64fbe6, 0x82c6ff, 0xaf8ffa, gate_ice);
    c = mix(c, vec4f(iris, 1.0), gate_stroke(d, 1.8 * a, px));
    return gate_paint(c, 0xf0ffff, 0.98 * a * gate_stroke(d, 0.62 * a, px));
}

// Each half runs from its own starting tip. Reflections keep the moving
// highlights and the fine arcs on opposite sides of the visitor.
fn gate_arcs(dst: vec4f, q: vec2f, radius: vec2f, rim: f32, t: f32, a: f32, px: f32) -> vec4f {
    let angle = 1.382301 * cos(t * 1.75);
    let spot = radius * vec2f(cos(angle), sin(angle));
    var c = dst;
    if q.x > -5.0 && rim > -7.0 && rim < 9.2 {
        for (var i = 0; i < 3; i++) {
            let phase = f32(i) * 2.0 + t * 1.9;
            let wave = sin(phase);
            let start = 0.9 + 0.74 * wave;
            let end = start + 1.13 + 0.22 * sin(phase + 1.4);
            let r = radius + (2.4 + 0.72 * cos(phase)) * a;
            let tip = vec2f(sin(end), -cos(end));
            let delta = q - r * tip;
            if q.x >= 0.0 && rim > -px && rim < 3.2 + px {
                let v = q / r;
                let arc = min(dot(v, vec2f(cos(start), sin(start))), dot(v, vec2f(tip.y, -tip.x)));
                let cap = saturate(0.5 + arc * length(v.yx * r) / px);
                let line = gate_stroke(gate_distance(q, r), 0.45, px) * cap;
                c = gate_paint(c, select(gate_ice, 0xf1dbfdu, i == 2), line * a * (0.38 + 0.17 * wave));
            }
            if abs(delta.x) < 5.0 && abs(delta.y) < 6.0 {
                c = gate_paint(c, gate_ice, 0.5 * a * gate_glow(delta, vec2f(5.0, 6.0)));
                c = gate_paint(c, 0xecfffc, 0.97 * a * gate_star(delta, vec2f(0.91, 1.8), px));
            }
        }
    }
    c = gate_paint(c, gate_ice, 0.57 * a * gate_glow(q - spot, vec2f(9.0, 15.0)));
    return gate_paint(c, gate_ice, 0.57 * a * gate_glow(q - vec2f(spot.x, -spot.y), vec2f(9.0, 15.0)));
}

fn gate_crown(dst: vec4f, q: vec2f, bright: f32, power: f32, px: f32) -> vec4f {
    var c = gate_paint(dst, 0xffc066, 0.70 * bright * gate_glow(q, vec2f(17.0, 16.0)));
    c = gate_paint(c, 0xffde8e, bright * gate_glow(q, vec2f(7.0, 8.0)));
    c = gate_paint(c, 0xffda83, saturate(1.7 * bright) * gate_star(q, power * vec2f(3.6, 5.3), px));
    return gate_paint(c, 0xfffde2, saturate(1.8 * bright) * gate_star(q, power * vec2f(2.3, 3.7), px));
}

// Invert the rise along each trail to sample one crystal per trail.
fn gate_crystals(dst: vec4f, p: vec2f, t: f32, power: f32, px: f32) -> vec4f {
    let trails = array(vec3f(44.0, 5.0, 0.57), vec3f(24.0, 5.0, 0.65),
        vec3f(48.0, 6.0, 0.60), vec3f(86.0, 6.0, 0.53));
    var c = dst;
    for (var i = 0; i < 4; i++) {
        let trail = trails[i];
        let u = t * trail.z * trail.y + f32(i) * 0.37;
        let index = round((-2.0 - p.y) * trail.y / trail.x - u);
        let j = fract(index * 0.618034 + f32(i) * 0.283 + 0.225);
        let f = (u + index + (j - 0.5) * 0.24) / trail.y;
        let dy = p.y + 2.0 + trail.x * f;
        let gold = i == 0;
        if f <= 0.0 || f >= 1.0 || abs(dy) > select(1.4, 2.6, gold) + 0.5 * px {
            continue;
        }
        let x = 3.0 - (5.0 + 23.0 * j) * sin(f * 1.8) + 3.0 * cos(4.0 * f + j * 7.1);
        let r = 0.45 + 0.57 * fract(index * 0.4142 + f32(i) * 0.47 + 0.465);
        let size = r * select(vec2f(1.0, 1.3), vec2f(1.6, 2.5), gold);
        let spin = select(0.53, 0.16 * sin(f * 3.5), gold);
        let axis = vec2f(cos(spin), sin(spin));
        let q = vec2f(p.x - x, dy);
        let local = vec2f(dot(q, axis), dot(q, vec2f(-axis.y, axis.x)));
        let z = sin(3.141593 * f) * power * gate_star(local, size, px);
        c = gate_paint(c, select(0xaafffau, 0xffe8beu, gold), z * select(0.70, 0.86, gold));
    }
    return c;
}

fn gate_layer(p: vec2f, time: f32, opening: f32, front: bool, crown: f32, px: f32) -> vec4f {
    let phase = 0.88 * opening;
    let power = smoothstep(0.02, 0.32, phase);
    if power <= 0.001 || p.y >= 0.0 || p.y < -118.0 || p.x < -32.0 || p.x > 66.0 {
        return vec4f(0.0);
    }
    let a = smoothstep(0.17, 0.79, phase);
    let radius = gate_radius * vec2f(smoothstep(0.32, 0.88, phase), a);
    let center = gate_foot + vec2f(radius.x, -radius.y);
    let q = p - center;
    var c = vec4f(0.0);
    if !front {
        let fade = smoothstep(0.0, 9.0, min(p.x + 32.0, 66.0 - p.x));
        c = gate_paint(c, 0x40c8fc, 0.25 * power * fade * gate_glow(q, vec2f(53.0, 69.0)));
        c = gate_paint(c, 0x66ffe8, 0.6 * power * gate_glow(vec2f(q.x, p.y + 4.0), vec2f(35.0, 7.0)));
    }
    let side = select(q, -q, front);
    if a > 0.002 && abs(q.x) < radius.x + 9.0 && abs(q.y) < radius.y + 15.0 {
        let d = gate_distance(q, max(radius, vec2f(0.001)));
        if !front && radius.x > 0.001 && d < 0.5 * px {
            let cover = min(saturate(0.5 - d / px), 2.0 * radius.x / px);
            c = mix(c, vec4f(gate_world(p, time, px), 1.0), cover);
        }
        // A single owner per sample avoids doubling the stroke at the tips.
        if (q.x < 0.0) == front && abs(d) < 5.0 + px {
            let y = 1.0 + p.y / (2.0 * radius.y - gate_foot.y);
            c = gate_rim(c, d, y, a, px);
        }
        if side.x > -9.0 {
            c = gate_arcs(c, side, radius, d, time, a, px);
        }
    }
    if front {
        let lead = smoothstep(0.015, 0.84, phase);
        let seed = center + vec2f(sin(time * 2.9) * (1.0 - a) * 5.0, -radius.y - 5.6 * lead);
        if crown > 0.0 && abs(p.y - seed.y) < 16.0 && abs(p.x - seed.x) < 17.0 {
            let bright = crown * power * (1.0 - 0.33 * a + 0.10 * sin(time * 4.1));
            c = gate_crown(c, p - seed, bright, power, px);
        }
        if p.y > -8.5 {
            c = gate_paint(c, 0x81fcdf, 0.55 * power * gate_glow(vec2f(q.x, p.y + 1.9), vec2f(24.0, 4.6)));
            c = gate_paint(c, 0x76fff0, 0.4 * power * gate_glow(vec2f(q.x + 7.0, p.y + 2.5), vec2f(8.0, 6.0)));
        }
        if p.x < 8.0 && p.y > -90.0 {
            c = gate_crystals(c, p, time, power, px);
        }
    }
    return c;
}
