// Faz 0 snow scene spike: fixed-seed particles, curl-noise wind, accumulation on window tops and the
// screen bottom. Coordinates are screen points, origin top-left, y down. Throwaway.

const SLOTS: u32 = 16u;
const COLS: u32 = 1024u;
const COL_W: f32 = 2.0;
// Heights are fixed point so that landing can use atomic adds.
const FIXED: f32 = 256.0;
// Slope beyond which snow slides to a neighbouring column: 0.5 pt per 2 pt column.
const REPOSE: i32 = 128;
const MAX_PARTICLES: u32 = 20000u;
const BACK: f32 = 0.35;
// Flakes between BACK and this depth land on windows; deeper ones pass in front and land only on the
// screen bottom, so a maximised window does not catch nearly all of the snow.
const WINDOW_LAYER: f32 = 0.6;
const FRONT: f32 = 0.95;

struct Surface {
    x0: f32,
    y: f32,
    width: f32,
    // Number of windows in front of this surface; they hide it.
    order: u32,
}

struct Params {
    screen: vec2f,
    time: f32,
    dt: f32,
    count: u32,
    rects: u32,
    seed: u32,
    clear_mask: u32,
    wind: f32,
    deposit: f32,
    // Depths this panel draws, z_min <= z < z_max. Above 1 the panel sits above windows: it draws the
    // accumulation and hides far flakes behind window rectangles. The hybrid's back panel sits below
    // windows, which the window server hides it behind.
    z_min: f32,
    z_max: f32,
    surface: array<Surface, 16>,
    // Window rectangles front to back: x, y, width, height.
    rect: array<vec4f, 16>,
}

struct Particle {
    pos: vec2f,
    vel: vec2f,
    z: f32,
    size: f32,
    phase: f32,
    seed: u32,
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read_write> particles: array<Particle, MAX_PARTICLES>;
@group(0) @binding(2) var<storage, read_write> heights: array<atomic<u32>, 16384>;
@group(0) @binding(3) var<storage, read_write> relaxed: array<atomic<u32>, 16384>;
@group(0) @binding(4) var<storage, read> particles_ro: array<Particle, MAX_PARTICLES>;
@group(0) @binding(5) var<storage, read> heights_ro: array<u32, 16384>;

fn pcg(v: u32) -> u32 {
    let s = v * 747796405u + 2891336453u;
    let w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
    return (w >> 22u) ^ w;
}

fn rand(s: ptr<function, u32>) -> f32 {
    *s = pcg(*s);
    return f32(*s) / 4294967295.0;
}

fn fall_speed(z: f32) -> f32 {
    return mix(14.0, 46.0, z);
}

fn max_height(slot: u32) -> f32 {
    return select(12.0, 22.0, slot == 0u);
}

fn spawn(i: u32, seed: u32, anywhere: bool) -> Particle {
    var s = pcg(i ^ pcg(seed));
    var p: Particle;
    let front = rand(&s) < 0.03;
    let z = rand(&s);
    p.z = select(z * FRONT, FRONT + 0.05 * z, front);
    p.size = select(mix(0.7, 2.2, p.z) * mix(0.8, 1.25, rand(&s)), mix(3.5, 6.5, rand(&s)), front);
    let y = select(-10.0 - rand(&s) * 40.0, rand(&s) * params.screen.y, anywhere);
    p.pos = vec2f(rand(&s) * params.screen.x, y);
    p.vel = vec2f(0.0, fall_speed(p.z));
    p.phase = rand(&s) * 6.2831853;
    p.seed = s;
    return p;
}

// Velocity of a divergence-free swirl: the curl of a sum of travelling sine waves.
fn swirl(p: vec2f, t: f32) -> vec2f {
    let waves = array<vec4f, 3>(
        vec4f(0.0061, 0.0043, 0.21, 0.0),
        vec4f(-0.0037, 0.0089, 0.13, 1.7),
        vec4f(0.011, -0.0071, 0.33, 4.1),
    );
    let amps = array<f32, 3>(900.0, 700.0, 300.0);
    var v = vec2f(0.0);
    for (var i = 0; i < 3; i++) {
        let k = waves[i];
        let c = cos(k.x * p.x + k.y * p.y + k.z * t + k.w) * amps[i];
        v += vec2f(c * k.y, -c * k.x);
    }
    return v;
}

fn inside(pt: vec2f, r: vec4f) -> bool {
    return pt.x >= r.x && pt.x < r.x + r.z && pt.y >= r.y && pt.y < r.y + r.w;
}

// True if one of the first `order` windows covers the point.
fn hidden(pt: vec2f, order: u32) -> bool {
    for (var r = 0u; r < min(order, params.rects); r++) {
        if inside(pt, params.rect[r]) {
            return true;
        }
    }
    return false;
}

fn ndc(p: vec2f) -> vec4f {
    return vec4f(p.x / params.screen.x * 2.0 - 1.0, 1.0 - p.y / params.screen.y * 2.0, 0.0, 1.0);
}

@compute @workgroup_size(64)
fn init(@builtin(global_invocation_id) id: vec3u) {
    if id.x < MAX_PARTICLES {
        particles[id.x] = spawn(id.x, params.seed, true);
    }
    if id.x < SLOTS * COLS {
        atomicStore(&heights[id.x], 0u);
        atomicStore(&relaxed[id.x], 0u);
    }
}

// Swept test against every surface's snow line between the previous and the new position.
fn land(prev: vec2f, p: Particle) -> bool {
    let slots = select(1u, SLOTS, p.z < WINDOW_LAYER);
    for (var s = 0u; s < slots; s++) {
        let surf = params.surface[s];
        let u = p.pos.x - surf.x0;
        if u < 0.0 || u >= surf.width {
            continue;
        }
        let c = min(u32(u / COL_W), COLS - 1u);
        let idx = s * COLS + c;
        let h = f32(atomicLoad(&heights[idx])) / FIXED;
        let top = surf.y - h;
        if prev.y <= top && p.pos.y >= top && !hidden(vec2f(p.pos.x, surf.y - 0.5), surf.order) {
            if h < max_height(s) {
                // Spread over three columns so single landings don't leave spikes.
                let q = u32(params.deposit * p.size * FIXED / 4.0);
                let n = surface_columns(s);
                atomicAdd(&heights[idx], 2u * q);
                atomicAdd(&heights[select(idx, idx - 1u, c > 0u)], q);
                atomicAdd(&heights[select(idx, idx + 1u, c + 1u < n)], q);
            }
            return true;
        }
    }
    return false;
}

@compute @workgroup_size(64)
fn update(@builtin(global_invocation_id) id: vec3u) {
    let i = id.x;
    if i >= params.count {
        return;
    }
    var p = particles[i];
    let t = params.time;
    let gust = 0.6 + 0.4 * sin(t * 0.07 + 1.3);
    let wind = swirl(p.pos, t) * params.wind + vec2f(params.wind * 6.0 * gust, 0.0);
    let sway = vec2f(cos(t * mix(0.6, 1.4, fract(p.phase)) + p.phase) * mix(4.0, 12.0, p.z), 0.0);
    let target_vel = vec2f(0.0, fall_speed(p.z)) + (wind + sway) * mix(0.4, 1.0, p.z);
    p.vel = mix(p.vel, target_vel, 1.0 - exp(-3.0 * params.dt));
    let prev = p.pos;
    p.pos += p.vel * params.dt;
    let span = params.screen.x + 20.0;
    if p.pos.x < -10.0 {
        p.pos.x += span;
    } else if p.pos.x > params.screen.x + 10.0 {
        p.pos.x -= span;
    }
    let lands = p.z > BACK && p.z < FRONT && land(prev, p);
    if lands || p.pos.y > params.screen.y + 12.0 {
        p = spawn(i, p.seed, false);
    }
    particles[i] = p;
}

fn surface_columns(slot: u32) -> u32 {
    return u32(ceil(params.surface[slot].width / COL_W));
}

// Snow that slides from a column of height `a` to a neighbour of height `b`. Both columns compute
// the same value, so mass is conserved exactly.
fn slide(a: i32, b: i32) -> i32 {
    return max(a - b - REPOSE, 0) / 4;
}

@compute @workgroup_size(64)
fn relax(@builtin(global_invocation_id) id: vec3u) {
    let idx = id.x;
    if idx >= SLOTS * COLS {
        return;
    }
    let s = idx / COLS;
    let c = idx % COLS;
    let n = surface_columns(s);
    if c >= n || (params.clear_mask & (1u << s)) != 0u {
        atomicStore(&relaxed[idx], 0u);
        return;
    }
    let h = i32(atomicLoad(&heights[idx]));
    // The screen bottom is walled; snow slides off the ends of a window.
    let wall = s == 0u;
    // `select` evaluates both sides, so the neighbour indices are clamped into the buffer.
    let l = i32(atomicLoad(&heights[max(idx, 1u) - 1u]));
    let r = i32(atomicLoad(&heights[min(idx + 1u, SLOTS * COLS - 1u)]));
    let left = select(select(0, h, wall), l, c > 0u);
    let right = select(select(0, h, wall), r, c + 1u < n);
    let inflow = select(0, slide(left, h), c > 0u) + select(0, slide(right, h), c + 1u < n);
    let out = h - slide(h, left) - slide(h, right) + inflow;
    atomicStore(&relaxed[idx], u32(max(out, 0)));
}

struct SnowOut {
    @builtin(position) pos: vec4f,
    @location(0) world: vec2f,
    @location(1) @interpolate(flat) slot: u32,
}

@vertex
fn snow_vs(@builtin(vertex_index) v: u32, @builtin(instance_index) slot: u32) -> SnowOut {
    let surf = params.surface[slot];
    let corner = vec2f(f32(v & 1u), f32(v >> 1u)) * select(0.0, 1.0, params.z_max > 1.0);
    let top = surf.y - max_height(slot) - 2.0;
    let world = vec2f(surf.x0 + corner.x * surf.width, mix(top, surf.y, corner.y));
    return SnowOut(ndc(world), world, slot);
}

fn column_height(slot: u32, c: i32) -> f32 {
    let n = i32(surface_columns(slot));
    return f32(heights_ro[slot * COLS + u32(clamp(c, 0, n - 1))]) / FIXED;
}

@fragment
fn snow_fs(in: SnowOut) -> @location(0) vec4f {
    let surf = params.surface[in.slot];
    let u = (in.world.x - surf.x0) / COL_W - 0.5;
    let c = i32(floor(u));
    let h0 = column_height(in.slot, c);
    let h1 = column_height(in.slot, c + 1);
    var h = mix(h0, h1, smoothstep(0.0, 1.0, fract(u)));
    // Thin out toward a window's rounded corners.
    if in.slot != 0u {
        h *= smoothstep(0.0, 10.0, min(in.world.x - surf.x0, surf.x0 + surf.width - in.world.x));
    }
    let depth = in.world.y - (surf.y - h);
    let aa = max(fwidth(in.world.y), 1e-3);
    var a = clamp(depth / aa + 0.5, 0.0, 1.0) * clamp((surf.y - in.world.y) / aa + 0.5, 0.0, 1.0);
    a *= smoothstep(0.15, 0.5, h);
    if hidden(in.world, surf.order) {
        a = 0.0;
    }
    let slope = (h1 - h0) / COL_W;
    let lit = clamp(dot(normalize(vec2f(slope, 1.0)), normalize(vec2f(0.35, 1.0))), 0.0, 1.0);
    var color = mix(vec3f(0.80, 0.86, 0.95), vec3f(1.0), lit);
    color = mix(color, vec3f(1.0), 0.6 * (1.0 - smoothstep(0.0, 1.6, depth)));
    color *= 1.0 - 0.18 * (1.0 - smoothstep(0.0, 2.5, surf.y - in.world.y));
    let alpha = a * 0.97;
    return vec4f(color * alpha, alpha);
}

struct FlakeOut {
    @builtin(position) pos: vec4f,
    @location(0) local: vec2f,
    @location(1) radius: f32,
    @location(2) alpha: f32,
    @location(3) soft: f32,
}

@vertex
fn flake_vs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> FlakeOut {
    let p = particles_ro[i];
    let front = p.z >= FRONT;
    var alpha = select(mix(0.30, 0.92, p.z), 0.18, front);
    // Far flakes fall behind windows.
    let behind = p.z <= BACK && params.z_max > 1.0 && hidden(p.pos, params.rects);
    if behind || p.z < params.z_min || p.z >= params.z_max {
        alpha = 0.0;
    }
    let soft = select(0.0, 0.8, front);
    // Room for the soft edge, which reaches half its width past the radius, plus a pixel of AA.
    let extent = p.size * (1.0 + 0.5 * soft) + 1.0;
    let corner = vec2f(f32(v & 1u), f32(v >> 1u)) * 2.0 - 1.0;
    let local = corner * extent * select(0.0, 1.0, alpha > 0.0);
    return FlakeOut(ndc(p.pos + local), local, p.size, alpha, soft);
}

@fragment
fn flake_fs(in: FlakeOut) -> @location(0) vec4f {
    let d = length(in.local) - in.radius;
    let width = max(in.soft * in.radius, max(fwidth(d), 1e-3));
    let a = clamp(0.5 - d / width, 0.0, 1.0) * in.alpha;
    return vec4f(vec3f(a), a);
}
