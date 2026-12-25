// The same edge hides the blade and the snow it carries in the needles.
fn plow_edge(x: f32, clip: vec2f, feather: f32) -> f32 {
    if (params.plow_flags & 8u) != 0u {
        return smoothstep(8.5, 15.0, min(x - clip.x, clip.y - x));
    }
    return select(1.0, dock_edge(x, clip, feather), (params.plow_flags & 4u) != 0u);
}

struct PathUniforms {
    lane: vec4f,   // left, right, ground, front layer
    gate: vec4f,   // openings, elapsed flight, duration
    fir: vec4f,    // growth, seconds from contact
}
@group(0) @binding(16) var<uniform> path: PathUniforms;

struct PathOut {
    @builtin(position) pos: vec4f,
    @location(0) world: vec2f,
    @location(1) local: vec2f,
    @location(2) @interpolate(flat) style: vec4f,
    @location(3) @interpolate(flat) kind: u32,
}

fn path_flight(t: f32) -> vec2f {
    let v = saturate(t / path.gate.w);
    let u = mix(v, smoothstep(0.0, 1.0, v), 0.52);
    let r = 1.0 - u;
    let reach = path.lane.y - path.lane.x;
    let a = vec2f(path.lane.y - 17.0, -94.8);
    let b = vec2f(path.lane.y - reach * 0.184, 3.0);
    let c = vec2f(path.lane.x + reach * 0.17, 2.0);
    let d = vec2f(path.lane.x + 15.0, -107.0);
    return (a*r + 3.0*b*u)*r*r + (d*u + 3.0*c*r)*u*u;
}

fn path_seed(i: f32) -> f32 {
    return fract(sin(i * 93.51 + 7.21) * 4312.1);
}

fn path_fir_size(amount: f32, front: bool) -> vec2f {
    let t = select(saturate(amount * 1.22), saturate((amount - 0.05) * 1.08), front);
    let h = smoothstep(0.0, 1.0, t);
    return vec2f(smoothstep(0.0, 0.82, t), h);
}

@vertex
fn path_vs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> PathOut {
    let uv = vec2f(f32(v & 1u), f32(v >> 1u));
    let unit = uv * 2.0 - 1.0;
    let front = path.lane.w > 0.5;
    let flight = path.gate.z;
    let t = params.time;
    var out: PathOut;
    out.pos = vec4f(-2.0, -2.0, 0.0, 1.0);
    var p: vec2f;
    if i < 2u {
        // On a consecutive invitation the old fir folds below the opening gate.
        let repeating = i == 1u && path.gate.x > 0.0 && path.fir.x > 0.0;
        let side = select(i, 0u, repeating);
        let sign_x = select(1.0, -1.0, side == 1u);
        if path.gate[side] > 0.0 && !repeating {
            out.kind = 0u;
            out.local = vec2f(-32.0, -118.0) + vec2f(98.0, 118.0) * uv;
            out.style = vec4f(t, path.gate[side], path.lane.w, select(1.0, 0.0, side == 1u && flight >= 0.0));
            p = out.local;
        } else if path.fir[side] > 0.0 {
            out.kind = 1u;
            out.local = vec2f(-32.0, -112.0) + vec2f(80.0, 116.0) * uv;
            let size = path_fir_size(path.fir[side], front);
            let pressure = path.fir[2u + side];
            let push = smoothstep(0.0, 0.23, pressure) * (1.0 - smoothstep(0.90, 1.47, pressure));
            let sway = 0.72 * sin(t * 2.4 + path.lane.w) + 0.18 * sin(t * 5.7) + sign_x * push;
            out.style = vec4f(path.lane.w, push, size.y, sway);
            let root = vec2f(select(-1.0, 15.0, front), 0.0);
            // Both trees unfold from one patch of supported snow.
            p = root + size * (out.local - root);
            if !front {
                p.x += 16.0 * (1.0 - size.x);
            }
        } else {
            return out;
        }
        p.x = path.lane[side] + sign_x * p.x;
    } else if i == 2u {
        // The crown leaves the right rim and settles on the tip of the left fir.
        out.kind = 2u;
        let height = path_fir_size(path.fir.x, true).y;
        var center = vec2f(path.lane.x + 15.0, -107.0 * height);
        var light = smoothstep(0.28, 0.86, height) * (1.0 - smoothstep(0.04, 0.54, path.fir.z));
        var pulse = 0.96;
        if flight >= 0.0 {
            let since = flight - path.gate.w;
            if since < 0.0 {
                center = path_flight(flight);
            }
            light = 1.0 - smoothstep(0.30, 0.67, since);
            pulse = 1.0 + 0.25 * exp(-72.0 * since * since) + 0.06 * sin(flight * 11.0);
        }
        if light < 0.001 { return out; }
        out.local = unit * 22.0;
        out.style = vec4f(light, pulse, 0.0, 0.0);
        p = center + out.local;
    } else if flight >= 0.0 {
        if i < 31u {
            // Adjoining strips use the same normal at each joint.
            let age = (f32(i - 3u) + uv.x) / 28.0;
            let sample_time = flight - 0.23 * age;
            let point = path_flight(sample_time);
            let d = path_flight(sample_time + 0.01) - path_flight(sample_time - 0.01);
            let normal = vec2f(-d.y, d.x) * inverseSqrt(max(dot(d, d), 0.0001));
            out.kind = 3u;
            out.local = vec2f(unit.y * 2.0, 1.0 - age);
            p = point + normal * out.local.x;
        } else {
            let j = f32(i - 31u);
            let age = (floor(flight * 45.0) + j) % 24.0;
            let born = (floor(flight * 45.0) - age) / 45.0;
            if born < 0.0 || born > path.gate.w { return out; }
            let dt = flight - born;
            let seed = path_seed(born * 17.0);
            let life = dt / (0.26 + 0.23 * seed);
            if life >= 1.0 { return out; }
            let drift = vec2f(20.0 * seed - 8.0, 32.0 * path_seed(born) - 20.0 + dt * 30.0);
            out.kind = 4u;
            out.local = unit * 2.6;
            out.style = vec4f((1.0 - life) * smoothstep(0.0, 0.045, dt), 0.5 + 0.7 * seed, seed, 0.0);
            p = path_flight(born) + dt * drift + out.local;
        }
    } else {
        // Release a little loose snow from the boughs the cab brushes.
        let side = (i - 3u) / 16u;
        let j = f32((i - 3u) % 16u);
        let seed = path_seed(j);
        let wind = path_seed(j + 11.0);
        let age = path.fir[2u + side] - (0.12 + 0.029*j + 0.048*wind);
        if age < 0.0 || age > 0.72 || path.fir[side] < 0.84 { return out; }
        let root = array(vec2f(35.0, -32.0), vec2f(31.0, -58.0), vec2f(38.0, -15.0), vec2f(28.0, -72.0));
        let start = root[u32(j) / 4u];
        let drop = start + vec2f((3.0 + 15.0 * seed) * age, (2.0 - 20.0 * wind) * age + 92.0 * age * age);
        if drop.y >= -1.0 { return out; }
        let a = smoothstep(0.0, 0.05, age) * (1.0 - smoothstep(0.40, 0.72, age)) * smoothstep(1.0, 5.0, -drop.y);
        out.kind = 5u;
        out.local = 2.0 * unit;
        out.style = vec4f(a, 0.38 + 0.66 * seed, 0.0, 0.0);
        p = vec2f(path.lane[side] + select(drop.x, -drop.x, side == 1u), drop.y) + out.local;
    }
    out.world = p + vec2f(0.0, path.lane.z);
    out.pos = ndc(out.world);
    return out;
}

@fragment
fn path_fs(in: PathOut) -> @location(0) vec4f {
    let px = fwidth(in.world.y);
    let shown = object_visibility(in.world, true, px);
    if shown <= 0.0 { return vec4f(0.0); }
    let p = in.local;
    let s = in.style;
    var color = vec4f(0.0);
    switch in.kind {
        case 0u: {
            color = gate_layer(p, s.x, s.y, s.z > 0.5, s.w, px);
        }
        case 1u: {
            var q = p;
            q.x += s.w * p.y / 107.0;
            let bend = s.y * s.x * smoothstep(15.0, 34.0, p.x);
            q.y += 2.1 * bend;
            q.x += 2.9 * bend;
            let atlas = vec2f(s.x * 80.0 + 32.0, 112.0) + q;
            color = tree_sample(atlas, 3.0 * px) * smoothstep(0.0, 0.15, s.z);
        }
        case 2u: {
            color = gate_crown(color, p, 0.9 * s.x, s.y, px);
        }
        case 3u: {
            let halo = gate_glow(vec2f(p.x, 0.0), vec2f(2.0));
            color = gate_paint(color, 0xeeb46du, 0.32 * p.y * halo);
            color = gate_paint(color, 0xffebbau, 0.78 * p.y * saturate(0.5 + (0.55 * p.y - abs(p.x)) / px));
        }
        case 4u: {
            color = gate_paint(color, select(0xffdda0u, 0xaafff9u, s.z < 0.3), s.x * gate_star(p, s.y * vec2f(1.0, 1.45), px));
        }
        default: {
            let d = dot(abs(p), vec2f(0.93, 0.76)) - s.y;
            color = gate_paint(color, select(0xf1fbffu, 0x9abfe7u, p.y > 0.12), s.x * saturate(0.5 - d / px));
        }
    }
    return color * shown;
}
