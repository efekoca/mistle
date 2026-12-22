// Discrete, frictional snow in a side view. Positions (pt) are measured right
// and UP from the lane. A grain carries an integer number of height units from
// one column. Only its area in the contact solve depends on the column pitch.
struct PlowGrain {
    pos: vec2f,
    vel: vec2f,
    radius: f32,
    mass: f32,
    lateral: f32,
    age: f32,
}

struct PlowState {
    grains: array<PlowGrain, 256>,
    cut: u32,
    spilled: atomic<u32>,
    residual: u32,
    serial: u32,
}

@group(0) @binding(12) var<storage, read_write> load_state: PlowState;

struct PlowScratch {
    packets: array<vec4f, 256>,
    heads: array<atomic<u32>, 512>,
    links: array<u32, 256>,
    nodes: array<vec4f, 256>,
    starts: array<vec2f, 256>,
    batch: vec2u,
}
var<workgroup> bed: PlowScratch;

fn grain_mass(serial: u32, inv_width: f32, height: u32) -> u32 {
    let u = f32(pcg(serial + 127u) & 65535u) / 65535.0;
    // Small, friable grains form among the larger clods of compacted snow.
    let depth = smoothstep(6.0, 22.0, f32(height) / FIXED);
    let clod = mix(4.5 + 5.0 * u, 13.0 + 5.0 * u, depth);
    let fracture = pcg(serial + 913u) & 255u;
    let chunk = select(clod, 1.35 + 1.8 * u, fracture < 72u);
    let area = select(chunk, 0.50 + 0.44 * u, fracture < 39u);
    return max(1u, u32(round(area * inv_width * FIXED)));
}

// The cutter converts the exact volume from the post-relaxation surface into
// packets. A partial packet survives frame boundaries, including at high FPS.
fn cut_layer(slot: u32, reset: bool) {
    let surf = params.surface[slot];
    let n = surface_columns(slot);
    let path = vec2u(max(vec2f(0.0), ceil((params.plow - surf.x0) * surf.inv_col_w - 0.5)));
    // A half-width final column can have its centre exactly on the edge.
    // Cut it once, then only transport the load around the curved lip.
    let edge = surf.x0 + surf.width - 0.001;
    let first = select(path.x, n, params.plow.x >= edge);
    let last = params.plow.y >= edge;
    let end = select(min(n, path.y), n, last);
    if reset {
        load_state.cut = 0u;
        load_state.serial = 0u;
        load_state.residual = 0u;
        atomicStore(&load_state.spilled, 0u);
    }
    let begin = load_state.serial;
    var serial = begin;
    var loose = load_state.residual;
    var removed = 0u;
    for (var c = first; c < end; c++) {
        let idx = slot * COLS + c;
        let height = atomicLoad(&relaxed[idx]);
        // Keep the compressed layer below the cutting edge; a shallow dusting
        // leaves a proportionally thinner bed. Never borrow from the next column.
        let keep = min(u32(2.2 * FIXED), (height * 23u) / 100u);
        atomicStore(&relaxed[idx], keep);
        tracks[track_index(slot, c)] = 0u;
        let taken = height - keep;
        removed += taken;
        loose += taken;
        let x = surf.x0 + (f32(c) + 0.5) * surf.col_w;
        let t = saturate((x - params.plow.x) / max(0.001, params.plow.y - params.plow.x));
        while serial - begin < 256u {
            let mass = grain_mass(serial, surf.inv_col_w, height);
            if loose < mass {
                break;
            }
            loose -= mass;
            let y = (f32(keep + min(taken, loose)) + 0.5 * f32(mass)) / FIXED;
            bed.packets[serial % 256u] = vec4f(f32(mass), t, y, f32(serial));
            serial += 1u;
        }
    }
    bed.batch = vec2u(begin, serial - begin);
    load_state.serial = serial;
    load_state.cut += removed;
    if last {
        atomicAdd(&load_state.spilled, loose);
        loose = 0u;
    }
    load_state.residual = loose;
}

// Neighbour lists in the moving frame of the blade. A cell is slightly larger
// than the maximum contact diameter. Edge cells also catch long ballistic arcs.

fn bin_at(p: vec2f, tip: f32) -> vec2i {
    return vec2i(clamp(floor((p - vec2f(tip - 20.0, 0.0)) / 5.0), vec2f(0.0), vec2f(31.0, 15.0)));
}

// Jacobi contact projection. Momentum exchange is weighted by inverse mass.
// Tangential slip is opposed up to the Coulomb limit of each normal impulse.
fn contacts(i: u32, cell: vec2i, g: PlowGrain) -> vec2f {
    var shift = vec2f(0.0);
    for (var y = max(0, cell.y - 1); y <= min(15, cell.y + 1); y++) {
        for (var x = max(0, cell.x - 1); x <= min(31, cell.x + 1); x++) {
            var j = atomicLoad(&bed.heads[u32(32 * y + x)]);
            while j < 256u {
                let b = bed.nodes[j];
                let d = g.pos - b.xy;
                let r = g.radius + b.z;
                let dist2 = dot(d, d);
                if j != i && dist2 < r * r {
                    let dist = sqrt(max(0.000001, dist2));
                    let normal = d / dist;
                    let tangent = vec2f(-normal.y, normal.x);
                    let penetration = r - dist;
                    let slip = dot(d - (bed.starts[i] - bed.starts[j]), tangent);
                    let limit = 0.39 * penetration;
                    let impulse = normal * penetration - tangent * clamp(slip, -limit, limit);
                    shift += impulse * (b.w / (g.mass + b.w));
                }
                j = bed.links[j];
            }
        }
    }
    return 0.73 * shift;
}

// Interpolate the actual bed that remains after cutting. The stored heights
// also include any snow removed by a ball or pointer in this frame.
fn support_height(slot: u32, x: f32) -> f32 {
    let surf = params.surface[slot];
    let u = (x - surf.x0) * surf.inv_col_w - 0.5;
    let last = i32(surface_columns(slot)) - 1;
    let col = i32(floor(u));
    let a = slot * COLS + u32(clamp(col, 0, last));
    let b = slot * COLS + u32(clamp(col + 1, 0, last));
    return mix(f32(atomicLoad(&relaxed[a])), f32(atomicLoad(&relaxed[b])), fract(u)) / FIXED;
}

// (setback, slope) of the polished steel in plow.svg, relative to the
// cutting tip. The top of the mouldboard curls forward and sheds the load.
fn blade_face(y: f32) -> vec2f {
    if y < 4.0 { return vec2f(0.0, 0.0); }
    if y < 11.0 { return vec2f((y - 4.0) * (6.0/7.0), 6.0/7.0); }
    if y < 17.0 { return vec2f(6.0 + (y - 11.0) * 0.5, 0.5); }
    if y < 26.0 { return vec2f(9.0, 0.0); }
    if y < 35.0 { return vec2f(9.0 - (y - 26.0) * (5.0/9.0), -5.0/9.0); }
    return vec2f(4.0, 0.0);
}

fn project(p: vec2f, radius: f32, tip: f32, slot: u32) -> vec2f {
    var q = vec2f(p.x, max(p.y, support_height(slot, p.x) + radius));
    let face = blade_face(q.y);
    let n = vec2f(1.0, face.y);
    let pen = tip - face.x + radius * length(n) - q.x;
    if pen > 0.0 {
        q += n * (pen / dot(n, n));
    }
    return q;
}

fn section_width(i: u32) -> f32 {
    return 39.0 + 49.0 * (f32(pcg(i + 919u) & 65535u) / 65535.0);
}

// Compact-support density kernel, sampled at 0.75 pt. This is only a drawing
// surface; particle contacts and the mass ledger never consult it.
@group(0) @binding(14) var<storage, read_write> packing: array<atomic<u32>, 32768>;

fn splat(g: PlowGrain, i: u32) {
    let grid = (g.pos - vec2f(params.plow.y - 20.0, 0.0)) / 0.75 - 0.5;
    let reach = max(2.9, 3.7 * g.radius / 0.75);
    let lo = vec2i(max(ceil(grid - reach), vec2f(0.0)));
    let hi = vec2i(min(floor(grid + reach), vec2f(255.0, 127.0)));
    let part = smoothstep(0.0, 7.0, section_width(i) - g.lateral);
    // Two scales: a field shared by touching grains and a tighter core on
    // individual chips that have broken free of the load.
    let fineness = 1.0 - smoothstep(0.78, 1.36, g.radius);
    let weight = 4096.0 * part;
    for (var y = lo.y; y <= hi.y; y++) {
        for (var x = lo.x; x <= hi.x; x++) {
            let r = vec2f(f32(x), f32(y)) - grid;
            let rr = dot(r, r) / (reach * reach);
            let k = max(0.0, 1.0 - rr);
            let core = max(0.0, 1.0 - 5.8 * rr);
            let d = (0.269 + 0.20 * fineness) * k * k * k + (0.19 + 0.33 * fineness) * core * core;
            atomicAdd(&packing[u32(y * 256 + x)], u32(weight * d));
        }
    }
}

@compute @workgroup_size(256)
fn plow_step(@builtin(local_invocation_index) i: u32) {
    let slot = params.plow_slot;
    let surf = params.surface[slot];
    let reset = (params.plow_flags & 1u) != 0u;
    let reduced = (params.plow_flags & 2u) != 0u;
    for (var j = i; j < 32768u; j += 256u) {
        atomicStore(&packing[j], 0u);
    }
    if i == 0u {
        cut_layer(slot, reset);
    }
    storageBarrier();
    workgroupBarrier();
    var g = PlowGrain();
    if !reset {
        g = load_state.grains[i];
    }
    let fresh = (i + 256u - bed.batch.x % 256u) % 256u < bed.batch.y;
    let dt = params.dt;
    let steps = u32(clamp(round(dt * 120.0), 1.0, 8.0));
    let step = dt / f32(steps);
    let speed = min(220.0, (params.plow.y - params.plow.x) / dt);
    let right = surf.x0 + surf.width;
    var birth = steps;
    var dropped = 0u;
    if fresh {
        let packet = bed.packets[i];
        dropped += u32(g.mass);
        birth = min(u32(packet.y * f32(steps)), steps - 1u);
        let x = mix(params.plow.x, params.plow.y, f32(birth) / f32(steps));
        let area = packet.x * surf.col_w / FIXED;
        let r = sqrt(area / PI);
        var seed = pcg(u32(packet.w) + 9967u);
        let lift = mix(0.04, 0.20, rand(&seed)) * select(1.0, 0.22, reduced);
        var velocity = speed * vec2f(0.65, lift);
        if r < 0.56 && !reduced {
            // Fracture at the cutting edge: a share of the blade work on a
            // clod launches its fine fraction up the near side of the load.
            // Both the impulse and the snow mass come from the current cut.
            let impact = speed * sqrt(5.0 / area);
            let angle = mix(0.96, 1.34, rand(&seed));
            velocity = min(410.0, impact) * vec2f(cos(angle), sin(angle));
            velocity.x += 0.6 * speed;
        }
        g = PlowGrain(vec2f(x + 0.25 * r, max(r, packet.z)),
            velocity, r, packet.x, 0.0, 0.0);
    }
    for (var sub = 0u; sub < steps; sub++) {
        let tip = mix(params.plow.x, params.plow.y, f32(sub + 1u) / f32(steps));
        let alive = g.mass > 0.0 && (!fresh || sub >= birth);
        // Fines rise in front of the packed layer. They rejoin it on the
        // way down; no precomputed flight path or decorative particles.
        let deflected = alive && g.radius < 0.56 && g.vel.y > 0.0 && !reduced;
        let start = g.pos;
        bed.starts[i] = start;
        if alive {
            g.vel.y -= GRAVITY * step;
            g.pos += g.vel * step;
            g.pos = project(g.pos, g.radius, tip, slot);
        }
        for (var iter = 0u; iter < 3u; iter++) {
            atomicStore(&bed.heads[i], 256u);
            atomicStore(&bed.heads[i + 256u], 256u);
            workgroupBarrier();
            let cell = bin_at(g.pos, tip);
            if alive && !deflected {
                bed.nodes[i] = vec4f(g.pos, g.radius, g.mass);
                bed.links[i] = atomicExchange(&bed.heads[u32(cell.x + 32 * cell.y)], i);
            }
            workgroupBarrier();
            if alive && !deflected {
                g.pos = project(g.pos + contacts(i, cell, g), g.radius, tip, slot);
            }
            workgroupBarrier();
        }
        if alive {
            g.age += step;
            var v = (g.pos - start) / step;
            // A compacting impact dissipates energy. Separating clumps that
            // overlapped in the cut must not launch them by the whole correction.
            if !deflected {
                let compaction = select(0.25, 0.74, g.age <= 2.0 * step);
                v.y = mix(v.y, g.vel.y, compaction * smoothstep(0.0, max(0.8 * speed, 1e-3), v.y - g.vel.y));
            }
            // Static and sliding friction from the bed's normal impulse.
            if g.pos.y - g.radius <= support_height(slot, g.pos.x) + 0.04 {
                let shear = 0.32 * max(0.0, v.y - g.vel.y);
                v.y = clamp(v.y, 0.0, max(0.0, g.vel.y));
                v.x -= clamp(v.x, -shear, shear);
            }
            let bulk_limit = vec2f(1.68, select(0.84, 0.38, reduced)) * speed + 24.0;
            let max_v = select(bulk_limit, vec2f(355.0, 465.0), deflected);
            g.vel = clamp(v, vec2f(-speed * 0.25, -380.0), max_v) * exp(-step * 1.25);
            // In side view the component along the angled blade exits the
            // visible strip after traversing a finite width across the road.
            g.lateral += 0.49 * max(0.0, g.vel.x) * step;
            let width = section_width(i);
            if g.pos.x - g.radius >= right || g.lateral >= width || g.pos.y > 70.0 {
                dropped += u32(g.mass);
                g = PlowGrain();
            }
        }
    }
    if dropped > 0u {
        atomicAdd(&load_state.spilled, dropped);
    }
    if g.mass > 0.0 {
        splat(g, i);
    }
    load_state.grains[i] = g;
}
