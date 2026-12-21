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

fn deposit_bell(slot: u32, n: i32, centre: f32, radius: f32, units: u32, ceiling: u32) -> u32 {
    let r = clamp(radius, 1.0, 0.5 * f32(n));
    let c0 = clamp(centre, r, f32(n) - r);
    let lo = max(0, i32(floor(c0 - r)));
    let hi = min(n, i32(ceil(c0 + r)));
    var left = units;
    var assigned = 0u;
    for (var c = lo; c < hi; c++) {
        let t = clamp((f32(c + 1) - c0) / r, -1.0, 1.0);
        let fraction = 0.5 * (1.0 + t + sin(PI * t) / PI);
        let total = clamp(u32(round(f32(units) * fraction)), assigned, units);
        let add = add_to_pile(slot * COLS + u32(c), total - assigned, ceiling);
        assigned = total;
        left -= add;
    }
    return left;
}

@compute @workgroup_size(1)
fn deposit_shatter() {
    let count = min(shatter_deposits.header.x, MAX_SHATTER_DEPOSITS);
    for (var k = 0u; k < count; k++) {
        let item = shatter_deposits.items[k];
        let x = bitcast<f32>(item.x);
        let spread = bitcast<f32>(item.y);
        let units = item.z;
        let slot = item.w;
        if units == 0u || slot >= SLOTS {
            continue;
        }
        let surf = params.surface[slot];
        let n = i32(surface_columns(slot));
        if n <= 0 {
            continue;
        }
        let radius = clamp(spread * surf.inv_col_w, 1.0, 0.5 * f32(n));
        let centre = (x - surf.x0) * surf.inv_col_w;
        let ceiling = u32((max_height(slot) + 1.0) * FIXED);
        // Cascade overflow through wider smooth bells so deposits never flat-top into cliffs.
        var left = deposit_bell(slot, n, centre, radius, units, ceiling);
        if left > 0u {
            left = deposit_bell(slot, n, centre, radius * 1.9, left, ceiling);
        }
        if left > 0u {
            left = deposit_bell(slot, n, centre, 0.5 * f32(n), left, ceiling);
        }
        for (var i = 0; i < 2 * n && left > 0u; i++) {
            let step = (i + 1) / 2;
            let c = i32(clamp(centre, 0.0, f32(n - 1))) + select(-step, step, i % 2 == 0);
            if c < 0 || c >= n { continue; }
            left -= add_to_pile(slot * COLS + u32(c), left, ceiling);
        }
    }
}

fn shatter_visibility(world: vec2f, slot: u32, foreground: bool, px: f32) -> f32 {
    if foreground {
        let dock = params.surface[DOCK].width > 0.0 && slot != DOCK && inside(world, params.rect[0]);
        return select(1.0, 0.0, dock);
    }
    if slot > 0u && slot < SLOTS {
        return uncovered(world, params.surface[slot].order, params.window_corner.x, px);
    }
    return object_visibility(world, false);
}

struct ShatterClumpOut {
    @builtin(position) pos: vec4f,
    @location(0) world: vec2f,
    @location(1) @interpolate(flat) pos_axes: vec4f,
    @location(2) @interpolate(flat) shape: vec4f,
    @location(3) @interpolate(flat) flags: vec2u,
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
    let world = c.pos_axes.xy + corner * extent;
    return ShatterClumpOut(ndc(world), world, c.pos_axes, c.shape, c.flags.xy);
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
        let s = in.shape.y;
        let theta = atan2(q.y, q.x);
        let q2 = max(dot(q, q), 1e-4);
        let dtheta = vec2f(-q.y, q.x) / q2;
        let p2 = s * 19.3;
        let p3 = s * 37.1 + 1.2;
        let p5 = s * 61.7 + 2.4;
        let lobes = 0.24 * cos(2.0 * theta + p2)
            + 0.20 * cos(3.0 * theta + p3)
            + 0.11 * cos(5.0 * theta + p5);
        let dlobes = -0.48 * sin(2.0 * theta + p2)
            - 0.60 * sin(3.0 * theta + p3)
            - 0.55 * sin(5.0 * theta + p5);
        let crag = noise_gradient(q * 1.35 + seed * 1.37 + 19.0);
        relief = rough * (lobes + 1.15 * (crag.x - 0.5) + 0.65 * (pack.x - 0.5) + 0.25 * (clump.x - 0.5));
        relief_grad = rough * (dlobes * dtheta + 1.15 * 1.35 * crag.yz + 0.65 * 1.65 * pack.yz + 0.25 * 4.4 * clump.yz);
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
    let a = clamp(0.5 - edge / px, 0.0, 1.0) * shown;
    let n = normalize(vec3f(slope, sqrt(max(-field, 0.0))));
    let lit = clamp(dot(n, normalize(BALL_LIGHT)), 0.0, 1.0);
    let grain = noise(q * max(7.0, 0.72 * r) + seed) - 0.5;
    let albedo = min(1.0, 0.98 + 0.055 * (clump.x - 0.5) + 0.065 * grain);
    let color = mix(SKY, vec3f(1.0), smoothstep(0.05, 0.85, lit)) * albedo;
    let rim = RIM_ALPHA * (1.0 - smoothstep(0.0, RIM, edge)) * clamp(edge / px + 0.5, 0.0, 1.0) * shown;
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
    let px = max(fwidth(in.world.y), 1e-3);
    let shown = shatter_visibility(in.world, in.flags.x, in.flags.y != 0u, px);
    if shown <= 0.0 {
        return vec4f(0.0);
    }
    var a = 0.0;
    var color = vec3f(1.0);
    if soft >= 0.7 {
        let u = length(in.local) / r;
        let gauss = exp(-3.4 * u * u) * smoothstep(1.0, 0.22, u);
        a = gauss * saturate(alpha) * shown;
        color = mix(vec3f(1.0), SKY, saturate(in.info.w + 0.30 * u));
    } else {
        let d = length(in.local) - r;
        let width = max(soft * r, max(fwidth(d), 1e-3));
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
    let a = cos(acc.pose.z);
    let b = sin(acc.pose.z);
    let world = acc.world_scale.xy
        + mat2x2f(a, b, -b, a) * ((local - acc.pose.xy) * acc.world_scale.zw);
    let uv = (acc.atlas.xy + local) / vec2f(160.0, 96.0);
    return ShatterAccOut(ndc(world), world, uv, acc.pose.w, acc.flags.xy);
}

@fragment
fn shatter_acc_fs(in: ShatterAccOut) -> @location(0) vec4f {
    if in.alpha <= 0.0 {
        return vec4f(0.0);
    }
    let px = max(fwidth(in.world.y), 1e-3);
    let shown = shatter_visibility(in.world, in.flags.x, in.flags.y != 0u, px) * saturate(in.alpha);
    if shown <= 0.0 {
        return vec4f(0.0);
    }
    return textureSample(tree_atlas, tree_linear, in.uv) * shown;
}
