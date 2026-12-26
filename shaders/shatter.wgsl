// Snowman impact shatter: heightfield deposits, irregular SDF snow clumps,
// fine snow powder / mist, and tumbling snowman accessories.

const MAX_SHATTER_DEPOSITS: u32 = 24u;
const MAX_SHATTER_CLUMPS: u32 = 32u;
const MAX_SHATTER_POWDER: u32 = 96u;
const MAX_SHATTER_ACCESSORIES: u32 = 24u;

struct ShatterDeposits {
    header: vec4u,
    items: array<vec4u, 24>,
}

struct ShatterClump {
    pos_axes: vec4f,
    shape: vec4f,
    flags: vec4u,
}

struct ShatterClumps {
    header: vec4u,
    items: array<ShatterClump, 32>,
}

struct ShatterPowder {
    pos_size: vec4f,
    vis: vec4f,
}

struct ShatterPowders {
    header: vec4u,
    items: array<ShatterPowder, 96>,
}

struct ShatterAccessory {
    world_scale: vec4f,
    atlas: vec4f,
    pose: vec4f,
    flags: vec4u,
}

struct ShatterAccessories {
    header: vec4u,
    items: array<ShatterAccessory, 24>,
}

@group(0) @binding(21) var<uniform> shatter_deposits: ShatterDeposits;
@group(0) @binding(22) var<uniform> shatter_clumps: ShatterClumps;
@group(0) @binding(23) var<uniform> shatter_powder: ShatterPowders;
@group(0) @binding(24) var<uniform> shatter_acc: ShatterAccessories;

// Integrate the profile at column boundaries. Rounding the running total
// leaves the last column with the exact balance, even on a narrow ledge.
fn heap_area(t: f32) -> f32 {
    // Loose shoulders, a few compacted lobes and a rounded crown. Integrate
    // the linear segments so the same profile fits any surface resolution.
    let height = array<f32, 31>(
        0.0, 2.0, 7.0, 16.0, 15.0, 26.0, 37.0, 40.0, 49.0, 62.0, 64.0, 75.0, 87.0, 85.0, 94.0, 100.0, 95.0, 85.0, 87.0, 78.0, 65.0, 54.0, 56.0, 46.0, 33.0, 24.0, 22.0, 12.0, 4.0, 1.0, 0.0);
    let area = array<f32, 31>(
        0.0, 2.0, 11.0, 34.0, 65.0, 106.0, 169.0, 246.0, 335.0, 446.0, 572.0, 711.0, 873.0, 1045.0, 1224.0, 1418.0, 1613.0, 1793.0, 1965.0, 2130.0, 2273.0, 2392.0, 2502.0, 2604.0, 2683.0, 2740.0, 2786.0, 2820.0, 2836.0, 2841.0, 2842.0);
    let u = (t + 1.0) * 15.0;
    let i = min(u32(u), 29u);
    let f = u - f32(i);
    return (area[i] + f * (height[i] + mix(height[i], height[i + 1u], f))) / area[30];
}

@compute @workgroup_size(1)
fn deposit_shatter() {
    let count = min(shatter_deposits.header.x, MAX_SHATTER_DEPOSITS);
    for (var k = 0u; k < count; k++) {
        let item = shatter_deposits.items[k];
        let slot = item.w;
        let n = i32(surface_columns(slot));
        if n <= 0 { continue; }
        let surf = params.surface[slot];
        let r = min(bitcast<f32>(item.y) * surf.inv_col_w, 0.5 * f32(n));
        let x = (bitcast<f32>(item.x) - surf.x0) * surf.inv_col_w;
        let middle = clamp(x, r, f32(n) - r);
        let lo = max(0, i32(floor(middle - r)));
        let hi = min(n, i32(ceil(middle + r)));
        var assigned = 0u;
        var previous = 0i;
        let limit = u32(PACKED_REPOSE * FIXED * surf.col_w);
        for (var c = lo; c < hi; c++) {
            let t = clamp((f32(c + 1) - middle) / r, -1.0, 1.0);
            let total = clamp(u32(round(f32(item.z) * heap_area(t))), assigned, item.z);
            let idx = slot * COLS + u32(c);
            let added = total - assigned;
            let h = atomicAdd(&relaxed[idx], added) + added;
            record_peak(slot, h);
            if c > lo {
                atomicStore(&relaxed[SLOTS * COLS + idx], min(limit, u32(abs(i32(h) - previous))));
            }
            previous = i32(h);
            assigned = total;
        }
    }
}

fn shatter_visibility(world: vec2f, slot: u32, foreground: bool, px: f32) -> f32 {
    if foreground {
        return select(1.0, past_glass(world, px), slot != DOCK && at_dock(world));
    }
    if slot > 0u && slot < SLOTS {
        return uncovered(world, params.surface[slot].order, params.window_corner.x, px);
    }
    return object_visibility(world, false, px);
}

struct ShatterClumpOut {
    @builtin(position) pos: vec4f,
    @location(0) world: vec2f,
    @location(1) @interpolate(flat) pos_axes: vec4f,
    @location(2) @interpolate(flat) shape: vec4f,
    @location(3) @interpolate(flat) flags: vec4u,
}

@vertex
fn shatter_clump_vs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> ShatterClumpOut {
    if i >= min(shatter_clumps.header.x, MAX_SHATTER_CLUMPS) {
        return ShatterClumpOut();
    }
    let c = shatter_clumps.items[i];
    let corner = vec2f(f32(v & 1u), f32(v >> 1u)) * 2.0 - 1.0;
    let rough = c.shape.z;
    let swell = 1.0 + 0.62 * rough + 0.12;
    let extent = max(c.pos_axes.z, c.pos_axes.w) * swell + RIM + 1.5;
    var axes = c.pos_axes;
    if c.flags.z != 0u {
        axes.y -= bitcast<f32>(c.flags.z) * pile_height(c.flags.x, axes.x).x;
    }
    let world = axes.xy + corner * extent;
    return ShatterClumpOut(ndc(world), world, axes, c.shape, c.flags);
}

@fragment
fn shatter_clump_fs(in: ShatterClumpOut) -> @location(0) vec4f {
    let axes = in.pos_axes.zw;
    if axes.x <= 0.0 || axes.y <= 0.0 || in.shape.w <= 0.0 {
        return vec4f(0.0);
    }
    let d = in.world - in.pos_axes.xy;
    let angle = in.shape.x;
    let ca = cos(angle);
    let sa = sin(angle);
    let rot = mat2x2f(ca, -sa, sa, ca);
    let local = rot * d;
    let q = local / axes;
    let r = sqrt(axes.x * axes.y);
    let seed = vec2f(53.1, 97.7) * in.shape.y + 7.0;
    let rough = in.shape.z;

    let pack = noise_gradient(q * 1.65 + seed);
    let clump = noise_gradient(q * 4.4 + seed.yx);
    var relief = 0.0;
    var relief_grad = vec2f(0.0);
    if rough <= 0.001 {
        let scale = ball_relief_scale(r);
        relief = (0.14 * (pack.x - 0.5) + 0.035 * (clump.x - 0.5)) * scale;
        relief_grad = (0.14 * 1.65 * pack.yz + 0.035 * 4.4 * clump.yz) * scale;
    } else {
        relief = rough * (0.85 * (pack.x - 0.5) + 0.32 * (clump.x - 0.5));
        relief_grad = rough * (0.85 * 1.65 * pack.yz + 0.32 * 4.4 * clump.yz);
    }

    let px = max(fwidth(in.world.y), 1e-3);
    let field = dot(q, q) - 1.0 - relief;
    // Transform local gradient back to world space for consistent upper-left lighting.
    let local_grad = (q - 0.5 * relief_grad) / axes;
    let inv_rot = mat2x2f(ca, sa, -sa, ca);
    let slope = r * (inv_rot * local_grad);
    let edge = 0.5 * r * field / max(length(slope), 1e-3);
    if edge >= RIM {
        return vec4f(0.0);
    }
    let shown = shatter_visibility(in.world, in.flags.x, in.flags.y != 0u, px) * saturate(in.shape.w);
    if shown <= 0.0 {
        return vec4f(0.0);
    }
    let base = params.surface[in.flags.x].y;
    let bed = base - pile_height(in.flags.x, in.world.x).x;
    let mask = 1.0 - smoothstep(bed - 0.2, bed + 2.0, in.world.y);
    let a = clamp(0.5 - edge / px, 0.0, 1.0) * shown * mask;
    let n = normalize(vec3f(slope, sqrt(max(-field, 0.0))));
    let lit = clamp(dot(n, normalize(BALL_LIGHT)), 0.0, 1.0);
    let grain = noise(q * max(7.0, 0.72 * r) + seed) - 0.5;
    let albedo = min(1.0, 0.98 + 0.055 * (clump.x - 0.5) + 0.065 * grain);
    var color = mix(SKY, vec3f(1.0), smoothstep(0.05, 0.85, lit)) * albedo;
    if in.flags.w != 0u {
        let load = bitcast<f32>(in.flags.w);
        let seam = q.x + (clump.x - 0.5) * 0.22 + (pack.x - 0.5) * 0.26;
        let split = abs(seam) - 0.3 * max(0.0, 0.22 - q.y);
        let crack = (1.0 - smoothstep(0.0, 1.2, r * abs(split))) * smoothstep(0.0, 0.42, q.y + 2.1 * load - 0.95);
        color = mix(color, vec3f(0.31, 0.43, 0.57), crack * 0.68);
    }
    let rim = RIM_ALPHA * (1.0 - smoothstep(0.0, RIM, edge)) * clamp(edge / px + 0.5, 0.0, 1.0) * shown * mask;
    let under = rim * (1.0 - a);
    return vec4f(encode(color) * a + encode(SHADE) * under, a + under);
}

struct ShatterPowderOut {
    @builtin(position) pos: vec4f,
    @location(0) world: vec2f,
    @location(1) local: vec2f,
    @location(2) @interpolate(flat) info: vec4f,
    @location(3) @interpolate(flat) flags: vec2u,
}

@vertex
fn shatter_powder_vs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> ShatterPowderOut {
    if i >= min(shatter_powder.header.x, MAX_SHATTER_POWDER) {
        return ShatterPowderOut();
    }
    let p = shatter_powder.items[i];
    let r = p.pos_size.z;
    let soft = p.pos_size.w;
    let alpha = p.vis.x;
    if r <= 0.0 || alpha <= 0.0 {
        return ShatterPowderOut();
    }
    let corner = vec2f(f32(v & 1u), f32(v >> 1u)) * 2.0 - 1.0;
    let extent = select(r * (1.0 + 0.5 * soft) + 1.0, r * 1.05 + 1.0, soft >= 0.7);
    let local = corner * extent;
    let world = p.pos_size.xy + local;
    return ShatterPowderOut(
        ndc(world),
        world,
        local,
        vec4f(r, soft, alpha, p.vis.y),
        vec2u(u32(p.vis.z + 0.5), u32(p.vis.w + 0.5)),
    );
}

@fragment
fn shatter_powder_fs(in: ShatterPowderOut) -> @location(0) vec4f {
    let r = in.info.x;
    let soft = in.info.y;
    let alpha = in.info.z;
    if r <= 0.0 || alpha <= 0.0 {
        return vec4f(0.0);
    }
    // Neighbouring pixels have to take these together, also where a window hides some of them.
    let d = length(in.local) - r;
    let px = max(fwidth(in.world.y), 1e-3);
    let width = max(soft * r, max(fwidth(d), 1e-3));
    let shown = shatter_visibility(in.world, in.flags.x, in.flags.y != 0u, px);
    if shown <= 0.0 {
        return vec4f(0.0);
    }
    var a = 0.0;
    var color = vec3f(1.0);
    if soft >= 0.7 {
        let u = length(in.local) / r;
        let gauss = exp(-3.4 * u * u) * (1.0 - smoothstep(0.22, 1.0, u));
        a = gauss * saturate(alpha) * shown;
        color = mix(vec3f(1.0), SKY, saturate(in.info.w + 0.30 * u));
    } else {
        a = clamp(0.5 - d / width, 0.0, 1.0) * saturate(alpha) * shown;
        color = mix(vec3f(1.0), SKY, saturate(in.info.w * 0.55));
    }
    return vec4f(encode(color) * a, a);
}

struct ShatterAccOut {
    @builtin(position) pos: vec4f,
    @location(0) world: vec2f,
    @location(1) uv: vec2f,
    @location(2) @interpolate(flat) alpha: f32,
    @location(3) @interpolate(flat) flags: vec2u,
}

@vertex
fn shatter_acc_vs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> ShatterAccOut {
    if i >= min(shatter_acc.header.x, MAX_SHATTER_ACCESSORIES) {
        return ShatterAccOut();
    }
    let acc = shatter_acc.items[i];
    let local = vec2f(f32(v & 1u), f32(v >> 1u)) * acc.atlas.zw;
    let slot = acc.flags.x;
    let contact = bitcast<f32>(acc.flags.z);
    var origin = acc.world_scale.xy;
    var angle = acc.pose.z;
    let cloth = acc.flags.w != 0u;
    if contact > 0.0 && !cloth {
        let span = acc.atlas.z * acc.world_scale.z;
        let half_width = max(span * 0.38, 2.0);
        let left = pile_height(slot, origin.x - half_width).x;
        let right = pile_height(slot, origin.x + half_width).x;
        let slope = (left - right) / (2.0 * half_width);
        angle += contact * atan(slope);
        origin.y -= contact * pile_height(slot, origin.x).x;
    }
    let a = cos(angle);
    let b = sin(angle);
    var world = origin
        + mat2x2f(a, b, -b, a) * ((local - acc.pose.xy) * acc.world_scale.zw);
    if cloth && contact > 0.0 {
        world.y -= contact * pile_height(slot, world.x).x;
    }
    let uv = (acc.atlas.xy + local) / vec2f(160.0, 96.0);
    return ShatterAccOut(ndc(world), world, uv, acc.pose.w, acc.flags.xy);
}

@fragment
fn shatter_acc_fs(in: ShatterAccOut) -> @location(0) vec4f {
    if in.alpha <= 0.0 {
        return vec4f(0.0);
    }
    // As above.
    let px = max(fwidth(in.world.y), 1e-3);
    let color = textureSample(tree_atlas, tree_linear, in.uv);
    let shown = shatter_visibility(in.world, in.flags.x, in.flags.y != 0u, px) * saturate(in.alpha);
    if shown <= 0.0 {
        return vec4f(0.0);
    }
    let base = params.surface[in.flags.x].y;
    let depth = in.world.y - base + pile_height(in.flags.x, in.world.x).x;
    let exposed = 1.0 - smoothstep(0.0, 0.9, depth);
    return color * shown * exposed;
}
