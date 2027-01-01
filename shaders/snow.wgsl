// Snow: fixed-seed particles, curl-noise wind, accumulation on window tops, the Dock and the screen
// bottom.
// Coordinates are screen points, origin top-left, y down. Layouts mirror `effects_render`.

const SLOTS: u32 = 16u;
// Slot 0 is the screen bottom and the last the Dock; the rest belong to windows.
const DOCK: u32 = SLOTS - 1u;
const RECTS: u32 = 32u;
const COLS: u32 = 1024u;
const COL_W: f32 = 2.0;
const BLADE_FADE: f32 = 76.0;
// Heights are fixed point so that landing can use atomic adds.
const FIXED: f32 = 256.0;
// Slope beyond which snow slides to a neighbouring column.
const REPOSE: f32 = 0.25;
const PACKED_REPOSE: f32 = 0.72;
const MAX_PARTICLES: u32 = 20000u;
// Clumps of thrown snow follow the flakes in the particle buffer, used in turn.
const DEBRIS: u32 = SLOTS * COLS;
const PARTICLES: u32 = MAX_PARTICLES + DEBRIS;
const DEBRIS_LIFE: f32 = 4.0;
// Points per second squared, pulling clumps down.
const GRAVITY: f32 = 1800.0;
// Columns that tear off together, so a throw takes the pile in pieces.
const BAND: u32 = 8u;
// The share shed by a window that closed on screen: all of its pile drops, unkicked.
const SPILL: f32 = 1.0;
// Balls of desktop objects on one screen at most, and the share of the snow a rolling ball
// leaves in its track.
const BALLS: u32 = 24u;
// Front sets every bit in foreground_balls. A grasp clears the ball's own
// bit, but bit 31 lies outside the ball slots and still identifies the layer.
const FRONT_LAYER: u32 = 0x80000000u;
const SCOOP_KEEP: f32 = 0.15;
const GROOVE_KEEP: f32 = 0.6;
const GROOVE_HOLD: f32 = 8.0;
// Spread of clump velocities, low and high corners as x, y, x, y: thrown snow is kicked up to clear
// the pile, spilled snow just drops, swept snow sprays up a little.
const THROWN: vec4f = vec4f(-40.0, -100.0, 40.0, -300.0);
const SPILLED: vec4f = vec4f(-15.0, 0.0, 15.0, 60.0);
const SWEPT: vec4f = vec4f(-30.0, -30.0, 30.0, -150.0);
const PI: f32 = 3.1415927;
// Depths: flakes up to BACK fall behind every window, flakes from WINDOW_LAYER pass in front of them
// all and land only on the Dock and the screen bottom, so a maximised window does not catch nearly
// all of the snow; flakes from FRONT land nowhere.
const BACK: f32 = 0.35;
const WINDOW_LAYER: f32 = 0.6;
const FRONT: f32 = 0.95;
// Seconds a flake would take to fade away in front of a window.
const VEILING: f32 = 0.7;
// Where a window in front lies under another's edge, the edge keeps this share of the depths it
// would catch and the window under it the rest: each catches some of the snow, however many stand
// behind. Elsewhere edges catch alike, since the order of windows that don't overlap can't be seen.
const BEHIND: f32 = 0.5;
// Flakes wrap around horizontally this far off screen, out of sight.
const WRAP: f32 = 10.0;
const TAU: f32 = 6.2831853;
// Whole turns per clock wrap (~63 min), matching every periodic shader frequency.
const CLOCK_TURNS: f32 = 600.0;

struct Surface {
    x0: f32,
    y: f32,
    width: f32,
    // Number of windows in front of this surface; they hide it.
    order: u32,
    // This frame's throw: the snow's velocity, the share of bands torn off and the first clump.
    vel: vec2f,
    shed: f32,
    debris: u32,
    // Columns the pile moves by this frame, so that it stays put on screen as the surface changes
    // width or slides along it, and the columns it had before; none if it stayed. What leaves an end
    // falls at `vel`.
    shift: i32,
    had: u32,
    // Points per column and columns per point. Wide floors and windows stretch their columns to fit.
    col_w: f32,
    inv_col_w: f32,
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
    // Share of large, soft foreground flakes and their opacity.
    front_share: f32,
    front_alpha: f32,
    // Slots whose pile is kept unchanged while their window is off screen.
    hold_mask: u32,
    // How far far flakes fade inside `fade_rect`: their mask trails a moving window on screen.
    fade: f32,
    // Clumps to run and draw after the flakes.
    debris: u32,
    // The wind's drift to the right at the height of a gust, in points per second; `wind` scales
    // its swirl.
    drift: f32,
    surface: array<Surface, 16>,
    // The Dock, then window rectangles front to back: x, y, width, height. Panels and small windows
    // are among them, though they catch no snow.
    rect: array<vec4f, RECTS>,
    fade_rect: vec4f,
    // The pointer's path this frame, from x, y to x, y, and the velocity of the snow it sweeps.
    sweep: vec4f,
    sweep_vel: vec2f,
    // Slots the pointer may sweep this frame, and how far from its path it reaches.
    sweep_mask: u32,
    reach: f32,
    // Slots that catch no snow: windows are kept clean.
    clean_mask: u32,
    ball_count: u32,
    // Where a ball rolled along the floor this frame, from x to x: it picks up the snow there.
    scoop: vec2f,
    // Where it rolled on the Dock, also in screen coordinates.
    dock_scoop: vec2f,
    // Lowered blade tip in screen points, before and after the step. SLOTS when lifted.
    plow: vec2f,
    plow_slot: u32,
    plow_flags: u32,
    tire: vec2f,
    tire_slot: u32,
    track_mask: u32,
    foot_x: f32,
    foot_load: f32,
    boots: vec4f,
    // Radius, inset at 45 degrees, inverse taper width and radius squared.
    window_corner: vec4f,
    dock_corner: vec4f,
    // The Dock's glass in its rectangle: the gaps on its left, right and lower side, and its radius.
    dock_glass: vec4f,
    // Desktop objects' balls in drawing order: centre, radius and how far each has rolled.
    balls: array<vec4f, 24>,
    foreground_balls: u32,
    // Bit 0: the tree is before the windows. Bits 1 and 2: it and the Cozy Box are over the Dock.
    stand_flags: u32,
    scoop_radii: vec2f,
    // Horizontal and vertical radii in points, ground contact and a seed fixed to the snow.
    ball_shape: array<vec4f, 24>,
    // Centre distance and half-width of the top and bottom contact chords, in points.
    ball_seams: array<vec4f, 24>,
    crystal_mode: u32,
    crystal_scale: f32,
    crystal_time: f32,
    crystal_accents: u32,
    gather_slot: u32,
    gather_limit: u32,
    return_x: f32,
    return_units: u32,
    gather_columns: vec2i,
    scoop_limit: u32,
    return_radius: f32,
    // The ball being gathered: its index, how much it still rides on the snow, its surface, and
    // how much of that snow lies in front of it.
    clump: vec4f,
    // Where free balls pressed the snow this frame: from x to x, the ball's radius if a window can
    // hide it, and the surface. Unlike a scoop, the snow stays, packed under the track.
    grooves: array<vec4f, 4>,
    // Up to four live cat contact spans at the snow crest: (left_x, right_x, lift_pt, slot + 1).
    cat_contact: array<vec4f, 4>,
    // Cat contact: (x, slot + 1, near side or body depth, body radius or 0).
    paw_prints: array<vec4f, 4>,
    heap: array<vec4f, 4>,
    // The first flake that isn't replaced when it lands, the radius such a flake loses per second,
    // how faint the flakes a preview added still are, and whether new ones appear anywhere.
    supply: vec4f,
    // The share of its opacity a flake loses in front of a window, so that the window can be read.
    veil: f32,
    // Balls in the user's hand or in flight. The hosts draw them in front of the cat.
    held_balls: u32,
    // Bit r: the window at rect[r] catches snow, so it takes some from the edges behind it.
    catching: u32,
    // How round the floor's pile ends beside the Dock: 0 without one at the bottom, 1 once it is up.
    floor_round: f32,
    // How many times as large as in her rig the cat is, and so are her prints.
    cat_size: f32,
    // 1 once she has another size: the prints on the ground were measured by the one before.
    forget_prints: u32,
}

struct Particle {
    pos: vec2f,
    vel: vec2f,
    z: f32,
    size: f32,
    phase: f32,
    seed: u32,
    // The share of its opacity it has lost.
    veil: f32,
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read_write> particles: array<Particle, PARTICLES>;
// The second half stores the slopes of compacted snow, followed by per-slot peak heights.
const PEAKS_OFFSET: u32 = 2u * SLOTS * COLS;
const BED_SIZE: u32 = PEAKS_OFFSET + SLOTS;
// Ignore tiny ambient snowfall overshoots when tracking packed snow above the ambient cap.
const HEAP_THRESHOLD: f32 = 0.375;
@group(0) @binding(2) var<storage, read_write> heights: array<atomic<u32>, BED_SIZE>;
@group(0) @binding(3) var<storage, read_write> relaxed: array<atomic<u32>, BED_SIZE>;
@group(0) @binding(4) var<storage, read> particles_ro: array<Particle, PARTICLES>;
@group(0) @binding(5) var<storage, read> heights_ro: array<u32, 16384>;
// Rolling deltas use standard columns. A pointer cut uses native heights
// so an aborted stroke can restore every unit, even on wide screens.
@group(0) @binding(6) var<storage, read_write> scooped: atomic<u32>;
// Tires and boots store 13 bits of bed, 3 of sole pressure, 13 of peak height.
// Paws use 9 bits of bed (1/16 pt), a body flag, 3 of offset, zero sole
// pressure (fresh_share), 9 of cover, 4 of progress, 2 of depth and a flag.
const PAW: u32 = 1u << 31u;
// A body contact reuses the three offset and two depth bits for
// a sampled depth in 1/32 pt. Neither contact has any sole pressure.
const REST: u32 = 1u << 9u;
const PAW_MIN: u32 = 640u; // 2.5 pt
const PRESSED: u32 = 8191u;
@group(0) @binding(10) var<storage, read_write> tracks: array<u32, 16384>;
@group(0) @binding(11) var<storage, read> tracks_ro: array<u32, 16384>;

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
    let front = rand(&s) < params.front_share;
    let z = rand(&s);
    p.z = select(z * FRONT, FRONT + 0.05 * z, front);
    p.size = select(mix(0.7, 2.2, p.z) * mix(0.8, 1.25, rand(&s)), mix(2.1, 3.6, rand(&s)), front);
    let y = select(-10.0 - rand(&s) * 40.0, rand(&s) * params.screen.y, anywhere);
    // Across the whole wrap span: spawning only on screen leaves a gap the wind carries in from the
    // left edge.
    p.pos = vec2f(rand(&s) * (params.screen.x + 2.0 * WRAP) - WRAP, y);
    p.vel = vec2f(0.0, fall_speed(p.z));
    p.phase = rand(&s) * 6.2831853;
    p.seed = s;
    p.veil = veil_at(p);
    return p;
}

// A flake where none was. A preview fills the whole sky and fades it in, which a negative radius
// marks. Otherwise the flake waits above the screen for as long as another one, picked by how much
// of the sky its kind takes up, still has to fall: the snow is as heavy at once as it will stay.
fn arrive(i: u32, seed: u32) -> Particle {
    let anywhere = params.supply.w != 0.0;
    var p = spawn(i, seed, anywhere);
    var s = p.seed;
    if !anywhere {
        let other = fall_speed(0.0) * pow(fall_speed(1.0) / fall_speed(0.0), rand(&s));
        p.pos.y -= fall_speed(p.z) / other * rand(&s) * params.screen.y;
        p.seed = s;
    } else if params.supply.z > 0.0 {
        p.size = -p.size;
    }
    return p;
}

// Velocity of a divergence-free swirl: the curl of a sum of travelling sine waves. Horizontal wave
// numbers are rounded to whole periods over the wrap span, so flakes leaving one edge meet the same
// wind at the other; otherwise the density jumps at the seam.
fn swirl(p: vec2f, t: f32) -> vec2f {
    let waves = array<vec4f, 3>(
        vec4f(0.0061, 0.0043, 0.21, 0.0),
        vec4f(-0.0037, 0.0089, 0.13, 1.7),
        vec4f(0.011, -0.0071, 0.33, 4.1),
    );
    let amps = array<f32, 3>(900.0, 700.0, 300.0);
    let span = params.screen.x + 2.0 * WRAP;
    var v = vec2f(0.0);
    for (var i = 0; i < 3; i++) {
        let k = waves[i];
        let periods = max(1.0, round(abs(k.x) * span / TAU));
        let kx = sign(k.x) * periods * TAU / span;
        let c = cos(kx * (p.x + WRAP) + k.y * p.y + k.z * t + k.w) * amps[i];
        v += vec2f(c * k.y, -c * kx);
    }
    return v;
}

fn inside(pt: vec2f, r: vec4f) -> bool {
    return pt.x >= r.x && pt.x < r.x + r.z && pt.y >= r.y && pt.y < r.y + r.w;
}

// The Dock, when present, is always the first rectangle. Without it the first can be an app.
fn at_dock(pt: vec2f) -> bool {
    return params.surface[DOCK].width > 0.0 && inside(pt, params.rect[0]);
}

// How much of what is behind the Dock shows at `pt`, in a pixel `px` points wide: its glass has
// round corners and floats off the edge of the screen. To physics it fills its rectangle.
fn past_glass(pt: vec2f, px: f32) -> f32 {
    if px == 0.0 {
        return 0.0;
    }
    let r = params.rect[0];
    let g = params.dock_glass;
    let q = max(r.xy + vec2f(g.x, 0.0) - pt, pt - r.xy - r.zw + g.yz) + g.w;
    let outside = length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - g.w;
    return saturate(0.5 + outside / px);
}

// Snow can peek through an upper corner of a window.
// Only what is drawn needs partial pixel coverage. Physics samples points.
fn uncovered(pt: vec2f, order: u32, radius: f32, px: f32) -> f32 {
    var visible = 1.0;
    for (var r = 0u; r < min(order, params.rects); r++) {
        let rect = params.rect[r];
        if !inside(pt, rect) {
            continue;
        }
        if r == 0u && at_dock(pt) {
            visible = past_glass(pt, px);
            if visible > 0.0 {
                continue;
            }
            return 0.0;
        }
        let dy = pt.y - rect.y;
        if dy < radius {
            let d = min(pt.x - rect.x, rect.x + rect.z - pt.x);
            if d < radius {
                let delta = vec2f(radius - d, radius - dy);
                let outside = dot(delta, delta) - radius * radius;
                if px > 0.0 {
                    // Linearise the signed distance over the single pixel at the rim.
                    visible = min(visible, saturate(0.5 + outside / (2.0 * radius * px)));
                    continue;
                }
                if outside > 0.0 {
                    continue;
                }
            }
        }
        return 0.0;
    }
    return visible;
}

// Foreground art is in front of the windows but still behind the Dock.
fn object_visibility(pt: vec2f, foreground: bool, px: f32) -> f32 {
    if foreground {
        return select(1.0, past_glass(pt, px), at_dock(pt));
    }
    let visible = uncovered(pt, params.rects, 0.0, px);
    if visible == 0.0 { return 0.0; }
    let r = params.fade_rect;
    let outside = length(max(max(r.xy - pt, pt - r.xy - r.zw), vec2f(0.0)));
    return visible * (1.0 - params.fade * (1.0 - smoothstep(0.0, 16.0, outside)));
}

fn snow_hidden(pt: vec2f, order: u32) -> bool {
    return uncovered(pt, order, params.window_corner.x, 0.0) == 0.0;
}

fn surface_corner(slot: u32) -> vec4f {
    return select(params.window_corner, params.dock_corner, slot == DOCK);
}

// Contact and shading share the same taper to zero at the 45-degree tangent.
fn corner_profile(d: f32, curve: vec4f) -> vec4f {
    let dx = curve.x - d;
    let dy = sqrt(max(curve.w - dx * dx, 0.0));
    let t = saturate((d - curve.y) * curve.z);
    // Downward offset, thickness fraction and their inward slopes (up positive).
    return vec4f(curve.x - dy, t * t * (3.0 - 2.0 * t),
                 dx / max(dy, 1e-3), 6.0 * t * (1.0 - t) * curve.z);
}

const FLOOR_END: f32 = 30.0;

// The share of a pile's height that shows at `x`, and its slope: the floor's pile curves down to
// nothing beside the Dock instead of being cut off by it.
fn floor_end(slot: u32, x: f32) -> vec2f {
    if slot != 0u || params.floor_round == 0.0 {
        return vec2f(1.0, 0.0);
    }
    let dock = params.rect[0];
    let before = dock.x - x;
    let after = x - dock.x - dock.z;
    let d = max(before, after);
    if d <= 0.0 {
        return vec2f(1.0 - params.floor_round, 0.0);
    }
    let rest = 1.0 - min(d / FLOOR_END, 1.0);
    let share = sqrt(1.0 - rest * rest);
    let slope = rest / (max(share, 0.05) * FLOOR_END);
    return vec2f(mix(1.0, share, params.floor_round),
                 params.floor_round * select(slope, -slope, before > after));
}

// Linear light to the sRGB transfer curve, which Display P3 shares. The compositor blends the stored
// bytes as encoded and premultiplied, so colour is computed linear and stored as (encode(c) * a, a).
fn encode(c: vec3f) -> vec3f {
    return select(1.055 * pow(max(c, vec3f(0.0)), vec3f(1.0 / 2.4)) - 0.055, 12.92 * c, c <= vec3f(0.0031308));
}

fn ndc(p: vec2f) -> vec4f {
    return vec4f(p.x / params.screen.x * 2.0 - 1.0, 1.0 - p.y / params.screen.y * 2.0, 0.0, 1.0);
}

@compute @workgroup_size(64)
fn init(@builtin(global_invocation_id) id: vec3u) {
    if id.x < SLOTS * COLS {
        tracks[id.x] = 0u;
    }
    if id.x < MAX_PARTICLES {
        var p = spawn(id.x, params.seed, true);
        if f32(id.x) >= params.supply.x {
            p.size = 0.0;
        }
        particles[id.x] = p;
    } else if id.x < PARTICLES {
        particles[id.x] = Particle();
    }
    if id.x < BED_SIZE {
        atomicStore(&heights[id.x], 0u);
        atomicStore(&relaxed[id.x], 0u);
    }
}

// Swept test against the snow lines, between the previous and the new position, of the surfaces the
// particle is not in front of. The particle's area is spread over three columns.
fn land(prev: vec2f, p: Particle, area: f32) -> bool {
    for (var s = 0u; s < SLOTS; s++) {
        if land_on(s, prev, p, area) {
            return true;
        }
    }
    return false;
}

// Column `c` of slot `s` in the heights stored before this frame: a surface's columns move when it
// changes width.
fn stored(s: u32, c: i32) -> i32 {
    let k = c + params.surface[s].shift;
    return select(-1, i32(s * COLS) + k, k >= 0 && k < i32(COLS));
}

fn stored_height(s: u32, c: i32) -> i32 {
    let at = stored(s, c);
    return select(0, i32(atomicLoad(&heights[u32(max(at, 0))])), at >= 0);
}

// How near the back a flake must be to land on surface `s` at `x` rather than pass in front of it.
// The Dock and the screen bottom stand in front of every window.
fn depth(s: u32, x: f32) -> f32 {
    if s == 0u || s == DOCK {
        return FRONT;
    }
    let surf = params.surface[s];
    var d = WINDOW_LAYER;
    for (var r = 0u; r < min(surf.order, params.rects); r++) {
        let w = params.rect[r];
        let catches = (params.catching & (1u << r)) != 0u;
        if catches && x >= w.x && x < w.x + w.z && w.y > surf.y {
            d = mix(BACK, d, BEHIND);
        }
    }
    return d;
}

fn land_on(s: u32, prev: vec2f, p: Particle, area: f32) -> bool {
    let surf = params.surface[s];
    let u = p.pos.x - surf.x0;
    if u < 0.0 || u >= surf.width {
        return false;
    }
    let c = i32(min(u32(u * surf.inv_col_w), COLS - 1u));
    let at = stored(s, c);
    if at < 0 {
        return false;
    }
    let idx = u32(at);
    let units = atomicLoad(&heights[idx]);
    let h = f32(units) / FIXED;
    var base = surf.y;
    var top = base - h * floor_end(s, p.pos.x).x;
    let d = min(u, surf.width - u);
    let curve = surface_corner(s);
    if s != 0u && d < curve.x {
        if d <= curve.y {
            return false;
        }
        let profile = corner_profile(d, curve);
        base += profile.x;
        top = base - h * profile.y;
    }
    if prev.y > top || p.pos.y < top || snow_hidden(vec2f(p.pos.x, base - 0.5), surf.order)
        || p.z >= depth(s, p.pos.x) || (params.clean_mask & (1u << s)) != 0u {
        return false;
    }
    if h < max_height(s) {
        // Spread over three columns so single landings don't leave spikes.
        let q = u32(area * surf.inv_col_w * (FIXED / 4.0));
        let n = i32(surface_columns(s));
        let left = select(idx, idx - 1u, c > 0 && stored(s, c - 1) >= 0);
        let right = select(idx, idx + 1u, c + 1 < n && stored(s, c + 1) >= 0);
        var a = q;
        var b = q;
        if (params.track_mask & (1u << (SLOTS + s))) != 0u {
            a = fresh_share(s, idx, left, units, q);
            b = fresh_share(s, idx, right, units, q);
        }
        atomicAdd(&heights[idx], 4u * q - a - b);
        atomicAdd(&heights[left], a);
        atomicAdd(&heights[right], b);
    }
    return true;
}

@compute @workgroup_size(64)
fn update(@builtin(global_invocation_id) id: vec3u) {
    let i = id.x;
    if i >= params.count + params.debris {
        return;
    }
    if i >= params.count {
        fly(particle(i));
        return;
    }
    var p = particles[i];
    let last = f32(i) >= params.supply.x;
    // As a preview fades in it fetches the flakes that still wait above the screen.
    let fetched = params.supply.z > 0.0 && params.supply.w != 0.0 && p.pos.y < -50.0;
    if last && p.size == 0.0 {
        return;
    }
    if !last && (p.size == 0.0 || fetched) {
        p = arrive(i, p.seed);
    } else if last {
        let shown = select(1.0, 1.0 - params.supply.z, p.size < 0.0);
        p.size = max(abs(p.size) * shown - params.supply.y * params.dt, 0.0);
    } else if params.supply.z == 0.0 {
        p.size = abs(p.size);
    }
    let t = params.time;
    let gust = 0.6 + 0.4 * sin(t * 0.07 + 1.3);
    let wind = swirl(p.pos, t) * params.wind + vec2f(params.drift * gust, 0.0);
    let rate = round(mix(0.6, 1.4, fract(p.phase)) * CLOCK_TURNS) / CLOCK_TURNS;
    let sway = vec2f(cos(t * rate + p.phase) * mix(4.0, 12.0, p.z), 0.0);
    let target_vel = vec2f(0.0, fall_speed(p.z)) + (wind + sway) * mix(0.4, 1.0, p.z);
    p.vel = mix(p.vel, target_vel, 1.0 - exp(-3.0 * params.dt));
    let prev = p.pos;
    p.pos += p.vel * params.dt;
    let span = params.screen.x + 2.0 * WRAP;
    if p.pos.x < -WRAP {
        p.pos.x += span;
    } else if p.pos.x > params.screen.x + WRAP {
        p.pos.x -= span;
    }
    let lands = p.z > BACK && p.z < FRONT && land(prev, p, params.deposit * abs(p.size) * COL_W);
    if lands || p.pos.y > params.screen.y + 12.0 {
        p = spawn(i, p.seed, false);
        if last {
            p.size = 0.0;
        }
    }
    let change = params.dt / VEILING;
    p.veil = clamp(veil_at(p), p.veil - change, p.veil + change);
    particles[i] = p;
}

// The share of its opacity a flake loses where it is. The Dock comes first when there is one.
fn veil_at(p: Particle) -> f32 {
    if params.veil == 0.0 || p.z <= BACK {
        return 0.0;
    }
    for (var r = select(0u, 1u, params.surface[DOCK].width > 0.0); r < params.rects; r++) {
        if inside(p.pos, params.rect[r]) {
            return params.veil;
        }
    }
    return 0.0;
}

// Buffer index of the `i`th particle run or drawn: flakes, then clumps.
fn particle(i: u32) -> u32 {
    return select(MAX_PARTICLES + i - params.count, i, i < params.count);
}

fn alive(p: Particle) -> bool {
    return p.size > 0.0 && p.phase < DEBRIS_LIFE;
}

// A clump flies until it lands, which gives back the snow it carries, or leaves the screen.
fn fly(i: u32) {
    var p = particles[i];
    if !alive(p) {
        return;
    }
    p.phase += params.dt;
    if p.phase >= DEBRIS_LIFE {
        p.size = 0.0;
        particles[i] = p;
        return;
    }
    p.vel.y += GRAVITY * params.dt;
    let prev = p.pos;
    p.pos += p.vel * params.dt;
    let outside = abs(p.pos.x - 0.5 * params.screen.x) > 0.5 * params.screen.x + WRAP;
    if outside || land(prev, p, PI * p.size * p.size) || p.pos.y > params.screen.y + 12.0 {
        p.size = 0.0;
    }
    particles[i] = p;
}

// Whether column `c` of `slot` is in a band this frame's throw tears off.
fn torn(slot: u32, c: u32) -> bool {
    var s = pcg(slot * COLS + c / BAND) ^ bitcast<u32>(params.time);
    return rand(&s) < params.surface[slot].shed;
}

// Throws the snow of column `c` between heights `base` and `base + h` as one clump of the same area,
// at `vel` give or take a fifth plus a random `spread`; `clump` is its place among the surface's
// clumps this frame. Snow hidden behind a window in front goes unseen.
fn toss(slot: u32, c: i32, clump: u32, base: f32, h: f32, vel: vec2f, spread: vec4f) {
    let surf = params.surface[slot];
    var s = pcg(slot * COLS + clump) ^ pcg(bitcast<u32>(params.time));
    var p: Particle;
    p.pos.x = surf.x0 + (f32(c) + rand(&s)) * surf.col_w;
    p.pos.y = surf.y - (base + h * rand(&s)) * floor_end(slot, p.pos.x).x;
    if snow_hidden(p.pos, surf.order) {
        return;
    }
    let scale = mix(0.8, 1.2, rand(&s));
    let x = rand(&s);
    let y = rand(&s);
    p.vel = vel * scale + mix(spread.xy, spread.zw, vec2f(x, y));
    p.z = 0.5;
    p.size = sqrt(h * surf.col_w / PI);
    p.phase = 0.0;
    p.seed = s;
    particles[MAX_PARTICLES + (surf.debris + clump) % DEBRIS] = p;
}

// Narrows `t` to where `a + t * d` lies between `lo` and `hi`.
fn within(t: vec2f, a: f32, d: f32, lo: f32, hi: f32) -> vec2f {
    if abs(d) < 1e-6 {
        return select(vec2f(1.0, 0.0), t, a >= lo && a <= hi);
    }
    let u = (lo - a) / d;
    let v = (hi - a) / d;
    return vec2f(max(t.x, min(u, v)), min(t.y, max(u, v)));
}

// The stored height the column of slot `s` at `x` keeps after the pointer's path this frame, or -1
// if the path misses it. The pointer sweeps the snow from its depth up, and reaches a pile only from
// above the surface's edge: never through its own window.
fn swept(s: u32, x: f32) -> f32 {
    let y = params.surface[s].y;
    let r = params.reach;
    let a = params.sweep.xy;
    let d = params.sweep.zw - a;
    var t = within(vec2f(0.0, 1.0), a.x, d.x, x - r, x + r);
    t = within(t, a.y, d.y, -1e9, y);
    if t.x > t.y {
        return -1.0;
    }
    return max(y - max(a.y + t.x * d.y, a.y + t.y * d.y) - r, 0.0) / max(floor_end(s, x).x, 0.05);
}

// A hard crop in the middle of the desktop cuts straight through a moving
// silhouette. Ease to zero inside the two ends, in screen points.
fn dock_edge(x: f32, clip: vec2f, reach: f32) -> f32 {
    return smoothstep(0.0, reach, min(x - clip.x, clip.y - x));
}

fn surface_columns(slot: u32) -> u32 {
    let surf = params.surface[slot];
    return min(COLS, u32(ceil(surf.width * surf.inv_col_w)));
}

// Snow that slides from a column of height `a` to a neighbour of height `b`. Both columns compute
// the same value, so mass is conserved exactly.
fn slide(a: i32, b: i32, repose: i32) -> i32 {
    return max(a - b - repose, 0) / 4;
}

fn slope_limits(s: u32, c: u32, n: u32, clear: bool) -> vec2i {
    let surf = params.surface[s];
    let loose = vec2i(i32(round(REPOSE * FIXED * surf.col_w)));
    if s != 0u && s != DOCK && params.heap[s / 4u][s % 4u] == 0.0 {
        return loose;
    }
    // Each edge belongs to the column on its right. Worn slopes can't stiffen again.
    let j = (SLOTS + s) * COLS + c;
    var slopes = vec2u(0u);
    let stable = !clear && surf.had == 0u && c < n;
    if stable && c > 0u {
        slopes.x = atomicLoad(&heights[j]);
    }
    if stable && c + 1u < n {
        slopes.y = atomicLoad(&heights[j + 1u]);
    }
    var retained = 0u;
    if slopes.x > u32(loose.x) {
        let drop = stored_height(s, i32(c)) - stored_height(s, i32(c) - 1);
        retained = min(slopes.x, u32(abs(drop)));
    }
    atomicStore(&relaxed[j], retained);
    return max(loose, vec2i(slopes));
}

// The rolling ball itself holds up the snow around its contact until it has passed.
fn groove_held(s: u32, x: f32) -> bool {
    for (var i = 0u; i < 4u; i++) {
        let g = params.grooves[i];
        if g.x >= g.y {
            break;
        }
        if u32(g.w) == s && min(abs(x - g.x), abs(x - g.y)) < GROOVE_HOLD {
            return true;
        }
    }
    return false;
}

fn relax_column(s: u32, c: u32, n: u32, blade: u32, repose: vec2i) -> i32 {
    let surf = params.surface[s];
    let h = stored_height(s, i32(c));
    if surf.shed > 0.0 && torn(s, c) {
        if h >= i32(FIXED / 2.0) {
            let spill = surf.shed >= SPILL;
            toss(s, i32(c), c, 0.0, f32(h) / FIXED, select(surf.vel, vec2f(0.0), spill), select(THROWN, SPILLED, spill));
        }
        return 0;
    }
    let x = surf.x0 + (f32(c) + 0.5) * surf.col_w;
    if (params.sweep_mask & (1u << s)) != 0u {
        let keep = i32(swept(s, x) * FIXED);
        let mid = surf.y - 0.5 * f32(h + keep) / FIXED;
        if keep >= 0 && h > keep && !snow_hidden(vec2f(x, mid), surf.order) {
            if h - keep >= i32(FIXED / 4.0) {
                toss(s, i32(c), c, f32(keep) / FIXED, f32(h - keep) / FIXED, params.sweep_vel, SWEPT);
            }
            return keep;
        }
    }
    // The screen bottom is walled; snow slides off the ends of a window.
    let wall = s == 0u;
    let l = stored_height(s, i32(c) - 1);
    let r = stored_height(s, i32(c) + 1);
    let half_w = 0.5 * surf.col_w;
    let stop_l = c == blade || groove_held(s, x - half_w);
    let stop_r = c + 1u == blade || groove_held(s, x + half_w);
    let left = select(select(0, h, wall), select(l, h, stop_l), c > 0u);
    let right = select(select(0, h, wall), select(r, h, stop_r), c + 1u < n);
    let inflow = select(0, slide(left, h, repose.x), c > 0u) + select(0, slide(right, h, repose.y), c + 1u < n);
    var out = max(h - slide(h, left, repose.x) - slide(h, right, repose.y) + inflow, 0);
    let scoop = select(params.scoop, params.dock_scoop, s == DOCK);
    if (wall || s == DOCK) && x >= scoop.x && x < scoop.y {
        // The Dock pile can be in front of the window hiding the roller.
        let radius = select(params.scoop_radii.x, params.scoop_radii.y, s == DOCK);
        if radius > 0.0 && object_visibility(vec2f(x, surf.y - radius), false, 0.0) == 0.0 {
            return out;
        }
        var cut = out - i32(f32(out) * SCOOP_KEEP);
        if params.scoop_limit > 0u {
            // Split the last bite between columns without racing the shared counter.
            let range = clamp(ceil((scoop - surf.x0) * surf.inv_col_w - 0.5), vec2f(0.0), vec2f(f32(n)));
            let count = max(1u, u32(range.y - range.x));
            let room = u32(ceil(f32(params.scoop_limit) * surf.inv_col_w));
            let share = room / count + select(0u, 1u, c - u32(range.x) < room % count);
            cut = min(cut, i32(share));
        }
        atomicAdd(&scooped, u32(round(f32(cut) * (surf.col_w / COL_W))));
        out -= cut;
    }
    if wall || s == DOCK {
        for (var i = 0u; i < 4u; i++) {
            let g = params.grooves[i];
            if g.x >= g.y {
                break;
            }
            if u32(g.w) == s && x >= g.x && x < g.y
                && (g.z == 0.0 || object_visibility(vec2f(x, surf.y - g.z), false, 0.0) > 0.0) {
                out = i32(f32(out) * GROOVE_KEEP);
            }
        }
    }
    return out;
}

fn track_index(s: u32, c: u32) -> u32 {
    return s * COLS + c;
}

const COVER: u32 = 640u; // 2.5 pt of fresh snow, in fixed point.
const PAW_COVER: u32 = 448u; // 1.75 pt of fresh snow fills a shallow cat print.
// Share the visitor's scale between the boot pressure, support and artwork.
const VISITOR_SCALE: f32 = 0.92;
const SOLE_RADIUS: f32 = 4.5 * VISITOR_SCALE;

fn press_track(s: u32, c: u32, height: u32) {
    let j = track_index(s, c);
    if (params.clear_mask & (1u << (SLOTS + s))) != 0u {
        tracks[j] = 0u;
        return;
    }
    let surf = params.surface[s];
    let x = surf.x0 + (f32(c) + 0.5) * surf.col_w;
    if s == params.tire_slot && x >= params.tire.x && x < params.tire.y {
        tracks[j] = select(0u, (height << 16u) | height, height >= 64u && height <= PRESSED);
        return;
    }
    let mark = tracks[j];
    if mark == 0u {
        return;
    }
    if (mark & PAW) != 0u {
        let bed = (mark & 511u) << 4u;
        let old = (mark >> 16u) & 511u;
        // Both fresh cover and loss of the pressed layer erase a mark for good.
        var fill = max(old, max(height, bed) - bed);
        fill = max(fill, 2u * (max(height, bed) - height));
        // At the pile ceiling new flakes disappear without raising the bed.
        // Integrate the mean incoming area there, only on exposed columns.
        if height >= u32(max_height(s) * FIXED) && params.supply.x > 0.0
            && !snow_hidden(vec2f(x, surf.y - 0.5), surf.order) {
            let flux = params.supply.x * (depth(s, x) - BACK) * params.deposit
                * (1.45 * COL_W * 30.0 * FIXED) / (params.screen.x * (params.screen.y + 30.0));
            fill += u32(floor(params.time * flux) - floor((params.time - params.dt) * flux));
        }
        if height <= PAW_MIN || fill >= PAW_COVER || surf.had != 0u || params.forget_prints != 0u {
            tracks[j] = 0u;
            return;
        }
        let age = min(15u, ((mark >> 25u) & 15u) + u32(round(params.dt * 120.0)));
        let next = (mark & 0xe000ffffu) | (age << 25u) | (fill << 16u);
        if next != mark { tracks[j] = next; }
        return;
    }
    let pressed = mark & PRESSED;
    let prev_peak = (mark >> 16u) & PRESSED;
    let peak = max(prev_peak, min(height, PRESSED));
    if height < 64u || height + 96u < pressed || peak >= pressed + COVER || surf.had != 0u {
        tracks[j] = 0u;
    } else if peak > prev_peak {
        tracks[j] = (mark & 0xe000ffffu) | (peak << 16u);
    }
}

fn record_peak(s: u32, height: u32) {
    if params.heap[s / 4u][s % 4u] > 0.0 && height > u32((max_height(s) + HEAP_THRESHOLD) * FIXED) {
        atomicMax(&relaxed[PEAKS_OFFSET + s], height);
    }
}

@compute @workgroup_size(64)
fn relax(@builtin(global_invocation_id) id: vec3u) {
    let idx = id.x;
    if idx >= SLOTS * COLS {
        return;
    }
    let s = idx / COLS;
    let c = idx % COLS;
    if c == 0u {
        atomicStore(&heights[PEAKS_OFFSET + s], 0u);
    }
    if (params.hold_mask & (1u << s)) != 0u {
        let height = atomicLoad(&heights[idx]);
        atomicStore(&relaxed[idx], height);
        if s == DOCK || params.heap[s / 4u][s % 4u] > 0.0 {
            let slope = SLOTS * COLS + idx;
            atomicStore(&relaxed[slope], atomicLoad(&heights[slope]));
        }
        record_peak(s, height);
        return;
    }
    let n = surface_columns(s);
    let surf = params.surface[s];
    let clear = (params.clear_mask & (1u << s)) != 0u;
    let repose = slope_limits(s, c, n, clear);
    // Stored column `c` lies at `at` now. Past the surface's new ends, its snow falls; the clumps
    // of the left end come first.
    let at = i32(c) - surf.shift;
    if !clear && c < surf.had && (at < 0 || at >= i32(n)) {
        let had = i32(atomicLoad(&heights[idx]));
        if had >= i32(FIXED / 2.0) {
            let clump = select(u32(max(surf.shift, 0) + at - i32(n)), c, at < 0);
            toss(s, at, clump, 0.0, f32(had) / FIXED, surf.vel, SPILLED);
        }
    }
    if c >= n || clear {
        if (params.track_mask & (1u << s)) != 0u {
            tracks[track_index(s, c)] = 0u;
        }
        atomicStore(&relaxed[idx], 0u);
        return;
    }
    // The blade stops the unswept pack sliding back into its track. A separate
    // contact solve lifts the cut only after the ball and pointer have taken their share.
    var blade = COLS + 1u;
    if s == params.plow_slot {
        blade = u32(max(0.0, ceil((params.plow.x - surf.x0) * surf.inv_col_w - 0.5)));
    }
    let height = u32(relax_column(s, c, n, blade, repose));
    if (params.track_mask & (1u << s)) != 0u {
        press_track(s, c, height);
    }
    atomicStore(&relaxed[idx], height);
    record_peak(s, height);
}

fn add_to_pile(idx: u32, amount: u32, ceiling: u32) -> u32 {
    let h = atomicLoad(&relaxed[idx]);
    let add = min(amount, ceiling - min(h, ceiling));
    atomicStore(&relaxed[idx], h + add);
    return add;
}

fn return_clump(slot: u32, surf: Surface) {
    let n = i32(surface_columns(slot));
    if n <= 0 {
        return;
    }
    let radius = min(params.return_radius * surf.inv_col_w, 0.5 * f32(n));
    let centre = clamp((params.return_x - surf.x0) * surf.inv_col_w, radius, f32(n) - radius);
    let lo = max(0, i32(floor(centre - radius)));
    let hi = min(n, i32(ceil(centre + radius)));
    let ceiling = u32((max_height(slot) + 1.25) * FIXED);
    var left = params.return_units;
    var assigned = 0u;
    for (var c = lo; c < hi; c++) {
        // Integrate a raised cosine at column boundaries so rounding never accumulates.
        let t = clamp((f32(c + 1) - centre) / radius, -1.0, 1.0);
        let fraction = 0.5 * (1.0 + t + sin(PI * t) / PI);
        let total = clamp(u32(round(f32(params.return_units) * fraction)), assigned, params.return_units);
        let add = add_to_pile(slot * COLS + u32(c), total - assigned, ceiling);
        if c > lo {
            // The mound grows over several frames; hold the slope it has reached so far.
            let i = slot * COLS + u32(c);
            let drop = i32(atomicLoad(&relaxed[i])) - i32(atomicLoad(&relaxed[i - 1u]));
            let slope = min(u32(abs(drop)), u32(PACKED_REPOSE * FIXED * surf.col_w));
            atomicStore(&relaxed[(SLOTS + slot) * COLS + u32(c)], slope);
        }
        assigned = total;
        left -= add;
    }
    for (var i = 0; i < 2 * n && left > 0u; i++) {
        let d = (i + 1) / 2;
        let c = i32(centre) + select(-d, d, i % 2 == 0);
        if c < 0 || c >= n { continue; }
        left -= add_to_pile(slot * COLS + u32(c), left, ceiling);
    }
    if left > 0u {
        let h = atomicAdd(&relaxed[slot * COLS + u32(centre)], left) + left;
        record_peak(slot, h);
    }
}

// A clump spans the track and its two shoulders. Touch is local: a bare
// column or a wobble above the pile must not veto an entire fast stroke.
@compute @workgroup_size(1)
fn gather() {
    let slot = params.gather_slot;
    let surf = params.surface[slot];
    if params.return_units > 0u {
        return_clump(slot, surf);
        return;
    }
    let n = i32(surface_columns(slot));
    let a = params.sweep.xy;
    let b = params.sweep.zw;
    if n <= 0 || abs(b.x - a.x) < 1e-6 {
        return;
    }
    let step = select(-1, 1, b.x > a.x);
    let reach = i32(ceil(20.0 * surf.inv_col_w));
    let first = clamp(params.gather_columns.x - step * reach, 0, n - 1);
    let last = clamp(params.gather_columns.y + step * reach, 0, n - 1);
    let front = (params.foreground_balls & FRONT_LAYER) != 0u;
    var left = params.gather_limit;
    // Some Metal compilers turn a division by u32(abs(last - c)) into 0, so count the columns.
    let count = u32((last - first) * step);
    for (var i = 0u; i < count; i++) {
        let c = first + step * i32(i);
        let idx = slot * COLS + u32(c);
        let h = atomicLoad(&relaxed[idx]);
        let x = surf.x0 + (f32(c) + 0.5) * surf.col_w;
        let y = mix(a.y, b.y, saturate((x - a.x) / (b.x - a.x)));
        var depth = f32(h) / FIXED * floor_end(slot, x).x;
        if slot == DOCK {
            let d = min(x - surf.x0, surf.x0 + surf.width - x);
            if d < params.dock_corner.x {
                let profile = corner_profile(d, params.dock_corner);
                depth = depth * profile.y - profile.x;
            }
        }
        let pt = vec2f(x, max(y, surf.y - depth));
        if depth <= 0.0 || y + 6.0 < surf.y - depth || snow_hidden(pt, surf.order)
            || object_visibility(pt, front, 0.0) == 0.0 {
            continue;
        }
        let remaining = count - i;
        let want = (left + remaining - 1u) / remaining;
        let cut = min(want, h);
        atomicStore(&relaxed[idx], h - cut);
        left -= cut;
    }
    if left < params.gather_limit {
        atomicAdd(&scooped, 1u + params.gather_limit - left);
    }
}

// Cool sky light in hollows and toward the base of a pile.
const SKY: vec3f = vec3f(0.74, 0.82, 0.95);
// The slope at which a pile is fully lit or fully in shade.
const SLOPE_LIGHT: f32 = 0.2;
// A soft shadow where a pile meets its window, and a faint rim so it reads on light backgrounds.
const SHADE: vec3f = vec3f(0.02, 0.03, 0.06);
const SHADOW: f32 = 3.0;
const SHADOW_ALPHA: f32 = 0.35;
const RIM: f32 = 1.25;
const RIM_ALPHA: f32 = 0.22;

struct SnowOut {
    @builtin(position) pos: vec4f,
    @location(0) world: vec2f,
    @location(1) @interpolate(flat) slot: u32,
}

@vertex
fn snow_vs(@builtin(vertex_index) v: u32, @builtin(instance_index) slot: u32) -> SnowOut {
    let surf = params.surface[slot];
    let corner = vec2f(f32(v & 1u), f32(v >> 1u));
    let span = pile_span(slot);
    let world = vec2f(surf.x0 + corner.x * surf.width, mix(span.x, span.y, corner.y));
    return SnowOut(ndc(world), world, slot);
}

// The highest and lowest points a pile, its rim and its shadow can reach.
fn pile_span(slot: u32) -> vec2f {
    let y = params.surface[slot].y;
    let top = y - max_height(slot) - params.heap[slot / 4u][slot % 4u] - 2.0;
    return vec2f(top, y + select(0.0, surface_corner(slot).y + SHADOW, slot != 0u));
}

fn column_height(slot: u32, c: i32, last: i32) -> f32 {
    return f32(heights_ro[slot * COLS + u32(clamp(c, 0, last))]) / FIXED;
}

// The pile's height at `x`, along a Catmull-Rom curve through the columns, and its slope for
// shading: the curve's tangents at the columns, blended so a peak turns over a column's width.
fn pile_height(slot: u32, x: f32) -> vec2f {
    let surf = params.surface[slot];
    let u = (x - surf.x0) * surf.inv_col_w - 0.5;
    let c = i32(floor(u));
    let t = fract(u);
    let last = max(i32(surface_columns(slot)) - 1, 0);
    let p0 = column_height(slot, c - 1, last);
    let p1 = column_height(slot, c, last);
    let p2 = column_height(slot, c + 1, last);
    let p3 = column_height(slot, c + 2, last);
    let a = 0.5 * (p2 - p0);
    let b = p0 - 2.5 * p1 + 2.0 * p2 - 0.5 * p3;
    let d = 1.5 * (p1 - p2) + 0.5 * (p3 - p0);
    var h = p1 + t * (a + t * (b + t * d));
    let slope = mix(a, 0.5 * (p3 - p1), t) * surf.inv_col_w;
    let end = floor_end(slot, x);
    return select(vec2f(0.0), vec2f(h * end.x, slope * end.x + h * end.y), h > 0.0);
}

// The pile where it meets one point of the screen.
struct Bank {
    slope: f32,
    trace: vec4f,
    h: f32,
    base: f32,
    depth: f32,
    into: f32,
    over_base: f32,
    present: f32,
    cover: f32,
}

fn bank(slot: u32, world: vec2f, px: f32) -> Bank {
    let surf = params.surface[slot];
    let x = world.x;
    var pile = pile_height(slot, x);
    var base = surf.y;
    if slot != 0u {
        let u = x - surf.x0;
        let d = min(u, surf.width - u);
        let curve = surface_corner(slot);
        if d <= curve.y {
            return Bank();
        }
        if d < curve.x {
            let profile = corner_profile(d, curve);
            base += profile.x;
            let slope = profile.z + pile.x * profile.w;
            pile = pile * profile.y + vec2f(0.0, select(-slope, slope, u < surf.width - u));
        }
    }
    var trace = vec4f(0.0);
    if (params.track_mask & (1u << slot)) != 0u && pile.x > 0.0 {
        trace = track_imprint(slot, x - surf.x0, pile.x, world.y - base + pile.x, px);
    }
    let slope = pile.y + trace.w;
    let h = pile.x - trace.x;
    let present = smoothstep(0.15, 0.5, h);
    let depth = world.y - (base - h);
    // Across the surface rather than straight down, so steep ends stay as sharp as flat tops.
    let into = depth / sqrt(1.0 + slope * slope);
    let over_base = clamp((base - world.y) / px + 0.5, 0.0, 1.0);
    let cover = clamp(into / px + 0.5, 0.0, 1.0) * over_base * present * 0.97;
    return Bank(slope, trace, h, base, depth, into, over_base, present, cover);
}

@fragment
fn snow_fs(in: SnowOut) -> @location(0) vec4f {
    return shade_pile(in.slot, in.world, max(fwidth(in.world.y), 1e-3));
}

fn shade_pile(slot: u32, world: vec2f, px: f32) -> vec4f {
    let visible = uncovered(world, params.surface[slot].order, params.window_corner.x, px);
    if visible == 0.0 {
        return vec4f(0.0);
    }
    let pile = bank(slot, world, px);
    if pile.present == 0.0 {
        return vec4f(0.0);
    }
    let h = pile.h;
    let base = pile.base;
    let depth = pile.depth;
    let a = pile.cover;

    // Light from the upper left: the surface is white where it faces the light and takes the sky's
    // tone where it turns away. Below it the body cools toward the base of a tall pile. Bands
    // scale with the height so that thin piles stay white.
    let facing = clamp(pile.slope / SLOPE_LIGHT, -1.0, 1.0);
    let surface = mix(vec3f(1.0), SKY, 0.85 * max(-facing, 0.0));
    let down = clamp(depth / max(h, 1e-3), 0.0, 1.0);
    let tall = smoothstep(1.0, 5.0, h);
    let body = mix(vec3f(1.0), SKY, (0.15 + 0.6 * smoothstep(0.4, 1.0, down)) * tall);
    var color = mix(body, surface, 1.0 - smoothstep(0.0, clamp(0.35 * h, 0.5, 2.0), depth));
    color *= 1.0 - 0.1 * tall * (1.0 - smoothstep(0.0, clamp(0.3 * h, 0.5, 2.5), base - world.y));

    color = mix(color, vec3f(0.38, 0.54, 0.76), pile.trace.y);
    color = mix(color, vec3f(1.0), pile.trace.z);

    let rim = RIM_ALPHA * (1.0 - smoothstep(0.0, RIM, -pile.into)) * pile.over_base * pile.present;
    let below = world.y - base;
    let fade = 1.0 - smoothstep(0.0, SHADOW, below);
    let shadow = SHADOW_ALPHA * fade * fade * clamp(below / px + 0.5, 0.0, 1.0)
        * smoothstep(0.15, 3.0, h);
    let under = (rim + shadow) * (1.0 - a);
    return vec4f(encode(color) * a + encode(SHADE) * under, a + under) * visible;
}

// Share of its radius a ball being gathered sinks into the snow it rides on.
const SUNK: f32 = 0.35;
// Light falls on a ball from the upper left and in front.
const BALL_LIGHT: vec3f = vec3f(-0.45, -0.6, 0.66);

struct BallOut {
    @builtin(position) pos: vec4f,
    @location(0) world: vec2f,
    @location(1) @interpolate(flat) ball: vec4f,
    @location(2) @interpolate(flat) foreground: u32,
    @location(3) @interpolate(flat) shape: vec4f,
    @location(4) @interpolate(flat) seams: vec4f,
    @location(5) @interpolate(flat) cover: f32,
}

@vertex
fn ball_vs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> BallOut {
    return ball_quad(v, i);
}

fn ball_axes(i: u32) -> vec2f {
    let axes = params.ball_shape[i].xy;
    return select(vec2f(params.balls[i].z), axes, all(axes > vec2f(0.0)));
}

// Ease both the lumps and their fine shading back to the rolled surface.
fn small_ball_weight(radius: f32) -> f32 {
    return 1.0 - smoothstep(20.0, 24.0, radius);
}

fn ball_relief_scale(radius: f32) -> f32 {
    let small = saturate((30.0 - radius) / 22.0);
    return 1.0 + 2.25 * small * small * small_ball_weight(radius);
}

fn ball_quad(v: u32, i: u32) -> BallOut {
    var b = params.balls[i];
    var cover = 0.0;
    if i == u32(params.clump.x) && params.clump.w > 0.0 {
        cover = params.clump.w;
        b.y -= params.clump.y * max(pile_height(u32(params.clump.z), b.x).x - SUNK * b.z, 0.0);
    }
    let shape = vec4f(ball_axes(i), params.ball_shape[i].zw);
    let seams = params.ball_seams[i];
    let corner = vec2f(f32(v & 1u), f32(v >> 1u)) * 2.0 - 1.0;
    // sqrt(1 + relief) <= 1 + relief / 2, with peak relief 0.0875 before scaling.
    let swell = 1.0 + 0.05 * ball_relief_scale(b.z);
    var world = b.xy + corner * (shape.xy * swell + RIM + 1.0);
    // Both quads use the upper ball's exact edge. Each sample belongs to just
    // one ball, even during a window fade or at fractional screen coordinates.
    if corner.y < 0.0 && seams.y > 0.0 {
        world.y = params.balls[i + 1u].y + params.ball_seams[i + 1u].z;
    } else if corner.y > 0.0 && seams.w > 0.0 {
        world.y = b.y + seams.z;
    }
    let foreground = params.foreground_balls & ((1u << i) | FRONT_LAYER);
    return BallOut(ndc(world), world, b, foreground, shape, seams, cover);
}

// The snow a gathered ball still sinks into covers its foot.
fn ball_cover(x: f32, y: f32, cover: f32) -> f32 {
    if cover <= 0.0 {
        return 1.0;
    }
    let slot = u32(params.clump.z);
    let line = params.surface[slot].y - cover * pile_height(slot, x).x;
    return 1.0 - smoothstep(line - 0.75, line + 0.75, y);
}

fn hash2(p: vec2f) -> f32 {
    return f32(pcg(bitcast<u32>(i32(p.x)) ^ pcg(bitcast<u32>(i32(p.y))))) / 4294967295.0;
}

// Value and its two partials share the same four lattice samples.
fn noise_gradient(p: vec2f) -> vec3f {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash2(i);
    let b = hash2(i + vec2f(1.0, 0.0));
    let c = hash2(i + vec2f(0.0, 1.0));
    let d = hash2(i + vec2f(1.0, 1.0));
    let lo = mix(a, b, u.x);
    let hi = mix(c, d, u.x);
    let slope = 6.0 * f * (1.0 - f) * vec2f(mix(b - a, d - c, u.y), hi - lo);
    return vec3f(mix(lo, hi, u.y), slope);
}

fn noise(p: vec2f) -> f32 {
    return noise_gradient(p).x;
}

fn smooth_slope(lo: f32, hi: f32, x: f32) -> f32 {
    let t = saturate((x - lo) / (hi - lo));
    return 6.0 * t * (1.0 - t) / (hi - lo);
}

// At the foot, cancel x² in the ellipse over a short flat patch. A smooth minimum
// rounds its shoulders back into the ball without letting snow below y = 1.
fn ball_foot(x: f32, contact: f32) -> vec2f {
    let x2 = x * x;
    let cap = 0.08 * contact;
    let blend = max(0.5 * cap - abs(x2 - cap), 0.0);
    let height = min(x2, cap) - blend * blend / max(2.0 * cap, 1e-5);
    return vec2f(height, 2.0 * x * saturate(1.5 - x2 / cap));
}

@fragment
fn ball_fs(in: BallOut) -> @location(0) vec4f {
    return shade_ball(in.world, in.ball, in.foreground, in.shape, in.seams)
        * ball_cover(in.world.x, in.world.y, in.cover);
}

fn shade_ball(world: vec2f, b: vec4f, foreground: u32, shape: vec4f, seams: vec4f) -> vec4f {
    let d = world - b.xy;
    let q = d / shape.xy;
    // Undo the roll after the squeeze. Both scales of relief follow the same snow as the grain.
    let c = cos(b.w);
    let s = sin(b.w);
    let roll = mat2x2f(c, -s, s, c);
    let turn = roll * q;
    let seed = vec2f(53.1, 97.7) * shape.w + 7.0;
    let pack = noise_gradient(turn * 1.85 + seed);
    let clump = noise_gradient(turn * 5.0 + seed.yx);
    let scale = ball_relief_scale(b.z);
    var relief = (0.14 * (pack.x - 0.5) + 0.035 * (clump.x - 0.5)) * scale;
    // Differentiate in q, rotating the gradient back out of the snow's frame.
    var relief_grad = (0.14 * 1.85 * pack.yz + 0.035 * 5.0 * clump.yz) * roll * scale;
    if shape.z > 0.0 {
        let foot = ball_foot(q.x, shape.z);
        let weight = smoothstep(0.55, 1.0, q.y);
        relief_grad = mix(relief_grad, vec2f(foot.y, 0.0), weight);
        relief_grad.y += (foot.x - relief) * smooth_slope(0.55, 1.0, q.y);
        relief = mix(relief, foot.x, weight);
    }

    let px = max(fwidth(world.y), 1e-3);
    var field = dot(q, q) - 1.0;
    var gradient = q;
    let top = d.y < 0.0;
    let seam = select(seams.zw, seams.xy, top);
    var waist_edge = RIM;
    var shadow = 0.0;
    if seam.y > 0.0 {
        let h = seam.x - abs(d.y);
        let band = max(1.75 * px, max(0.14 * shape.y, 0.48 * seam.y));
        if h < band {
            let fade = smoothstep(px, band, h);
            relief_grad *= fade;
            relief_grad.y -= sign(d.y) * shape.y * relief * smooth_slope(px, band, h);
            relief *= fade;
            // Round the squared cross-section into a common waist. The slope
            // vanishes at the join and the displaced snow swells slightly there.
            let swell = 1.08;
            let w = seam.y / shape.x;
            let shoulder = 2.0 * (swell * swell - 1.0) * w * w;
            let t = saturate(1.0 - (1.0 - q.y * q.y - w * w) / shoulder);
            field -= 0.5 * shoulder * t * t;
            gradient.y *= 1.0 - t;
            // On a shallow cap the ellipse's AA would fade inside the shared chord.
            waist_edge = abs(d.x) - swell * seam.y;

            // The upper ball beds into the lower one, casting a wider shadow below.
            let x = d.x / seam.y;
            let sag = 0.065 * seam.y * max(1.0 - x * x, 0.0);
            let depth = select(-h, h, top) - sag;
            let reach = max(1.3 * px, select(0.22, 0.36, depth > 0.0) * seam.y);
            shadow = (1.0 - smoothstep(0.0, reach, abs(depth)))
                * (1.0 - smoothstep(0.65, 1.35, abs(x)));
        }
    }

    // Quad derivatives show up as 2x2 steps when the relief is magnified.
    let coarse = vec2f(dpdx(relief), dpdy(relief)) / px;
    let fine = relief_grad / shape.xy;
    let surface = mix(coarse, fine, small_ball_weight(b.z));
    // The front surface satisfies field + (z / radius)² = 0. Its gradient
    // gives both the edge distance in points and the normal, including the flattened base.
    field -= relief;
    let slope = b.z * (gradient / shape.xy - 0.5 * surface);
    let edge = min(waist_edge, 0.5 * b.z * field / max(length(slope), 1e-3));
    if edge >= RIM || (shape.z > 0.0 && d.y >= shape.y) {
        return vec4f(0.0);
    }
    let shown = object_visibility(world, foreground != 0u, px);
    if shown <= 0.0 {
        return vec4f(0.0);
    }
    let a = clamp(0.5 - edge / px, 0.0, 1.0) * shown;
    let n = normalize(vec3f(slope, sqrt(max(-field, 0.0))));
    let lit = clamp(dot(n, normalize(BALL_LIGHT)), 0.0, 1.0);
    let grain = noise(turn * max(8.0, 0.75 * b.z) + seed) - 0.5;
    let shade = 0.05 * shape.z * smoothstep(0.72, 1.0, q.y);
    let albedo = min(1.0, 0.98 + 0.05 * (clump.x - 0.5) + 0.065 * grain - shade);
    var color = mix(SKY, vec3f(1.0), smoothstep(0.05, 0.85, lit)) * albedo;
    if shadow > 0.0 {
        color = mix(color, vec3f(0.55, 0.67, 0.84) * albedo, shadow);
    }
    let rim = RIM_ALPHA * (1.0 - smoothstep(0.0, RIM, edge)) * clamp(edge / px + 0.5, 0.0, 1.0) * shown;
    let under = rim * (1.0 - a);
    return vec4f(encode(color) * a + encode(SHADE) * under, a + under);
}

@group(1) @binding(2) var crystal_atlas: texture_2d_array<f32>;
@group(1) @binding(3) var crystal_linear: sampler;

struct FlakeOut {
    @builtin(position) pos: vec4f,
    @location(0) local: vec2f,
    @location(1) radius: f32,
    @location(2) alpha: f32,
    @location(3) soft: f32,
    @location(4) @interpolate(flat) crystal: u32,
}

@vertex
fn flake_vs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> FlakeOut {
    let p = particles_ro[particle(i)];
    let front = p.z >= FRONT;
    let corner = vec2f(f32(v & 1u), f32(v >> 1u)) * 2.0 - 1.0;
    var alpha = select(mix(0.30, 0.92, p.z), params.front_alpha, front);
    let size = abs(p.size);
    // A flake that dwindles away ends as a fainter dot: below this radius the edge fills a pixel.
    var shown = saturate(2.0 * size) * select(1.0, 1.0 - params.supply.z, p.size < 0.0) * (1.0 - p.veil);
    if i >= params.count {
        shown = 1.0;
        alpha = select(0.0, 0.95, alive(p));
    } else if !front && params.crystal_mode != 0u {
        let rich = params.crystal_mode == 2u;
        // A particle keeps its own shape, orientation and spin until it lands.
        // Draw from a private stream so changing style cannot change the next spawn.
        var seed = p.seed ^ i;
        let roll = rand(&seed);
        if p.z > select(0.45, 0.32, rich) && roll < select(0.095, 0.24, rich) {
            let accent = params.crystal_accents != 0u && p.z > 0.86 && roll < select(0.035, 0.05, rich);
            var size = select(7.5 + 5.4 * p.z, 10.5 + 9.0 * p.z, rich);
            alpha = select(0.38 + 0.24 * p.z, 0.50 + 0.30 * p.z, rich);
            if accent {
                size = select(13.8 + 16.0 * (p.z - 0.86), 19.5 + 30.0 * (p.z - 0.86), rich);
                alpha = select(0.48 + 0.14 * p.z, 0.62 + 0.20 * p.z, rich);
            }
            size *= params.crystal_scale;
            let small = array<u32, 5>(0u, 1u, 2u, 3u, 6u);
            seed = pcg(seed);
            let layer = select(small[seed % 5u], seed % 10u, accent || (rich && size >= 15.5));
            let turns = round((rand(&seed) - 0.5) * (0.42 * CLOCK_TURNS));
            let angle = p.phase + turns * (params.crystal_time / CLOCK_TURNS);
            let axis = vec2f(cos(angle), sin(angle));
            let offset = (corner.x * axis + corner.y * vec2f(-axis.y, axis.x)) * (0.5 * size);
            // Only a large crystal can still reach the screen when its centre wraps.
            if size > 2.0 * WRAP {
                let edge = min(min(p.pos.x, params.screen.x - p.pos.x), min(p.pos.y, params.screen.y - p.pos.y));
                alpha *= smoothstep(-WRAP, 0.0, edge);
            }
            if p.z <= BACK {
                alpha *= far_visibility(p.pos);
            }
            return FlakeOut(ndc(p.pos + offset), 0.5 + 0.5 * corner, 0.0, alpha * shown, 0.0, layer + 1u);
        }
    }
    // Far flakes fall behind windows.
    if p.z <= BACK {
        alpha *= far_visibility(p.pos);
    }
    alpha *= shown;
    let soft = select(0.0, 0.8, front);
    // Room for the soft edge, which reaches half its width past the radius, plus a pixel of AA.
    let extent = size * (1.0 + 0.5 * soft) + 1.0;
    let local = corner * extent * select(0.0, 1.0, alpha > 0.0);
    return FlakeOut(ndc(p.pos + local), local, size, alpha, soft, 0u);
}

fn far_visibility(pos: vec2f) -> f32 {
    let r = params.fade_rect;
    let outside = length(max(max(r.xy - pos, pos - r.xy - r.zw), vec2f(0.0)));
    return select(1.0 - params.fade * (1.0 - smoothstep(0.0, 16.0, outside)),
                  0.0, snow_hidden(pos, params.rects));
}

// Microflakes need area coverage to retain thin arms. At larger sizes use the
// median of the three signed distances to resolve corners at native resolution.
fn crystal_coverage(uv: vec2f, layer: u32, step_uv: vec2f) -> f32 {
    let texels = 128.0 * length(step_uv);
    let lod = max(log2(texels) - 0.5, 0.0);
    let area = textureSampleLevel(crystal_atlas, crystal_linear, uv, layer, lod).a;
    if texels >= 6.0 {
        return area;
    }
    let s = textureSampleLevel(crystal_atlas, crystal_linear, uv, layer, 0.0).rgb;
    let median = max(min(s.x, s.y), min(max(s.x, s.y), s.z));
    let edge = saturate(0.5 + (median - 0.5) * 8.0 / texels);
    return mix(edge, area, smoothstep(3.0, 6.0, texels));
}

@fragment
fn flake_fs(in: FlakeOut) -> @location(0) vec4f {
    let d = length(in.local) - in.radius;
    let width = max(in.soft * in.radius, max(fwidth(d), 1e-3));
    let step_uv = dpdx(in.local);
    if in.crystal != 0u {
        let a = crystal_coverage(in.local, in.crystal - 1u, step_uv) * in.alpha;
        return vec4f(vec3f(0.941, 0.973, 1.0) * a, a);
    }
    let a = clamp(0.5 - d / width, 0.0, 1.0) * in.alpha;
    // White encodes to itself.
    return vec4f(vec3f(a), a);
}
