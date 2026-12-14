@group(0) @binding(13) var<storage, read> plow_density: array<u32, 32768>;

struct PlowSnowOut {
    @builtin(position) pos: vec4f,
    @location(0) world: vec2f,
    @location(1) cell: vec2f,
}

@vertex
fn plow_snow_vs(@builtin(vertex_index) v: u32) -> PlowSnowOut {
    var out: PlowSnowOut;
    let slot = params.plow_slot;
    if slot >= SLOTS {
        out.pos = vec4f(2.0, 2.0, 0.0, 1.0);
        return out;
    }

    // One strip covers the splat grid. Rows run up from the lane, with
    // integer sample coordinates at cell centres.
    let corner = vec2f(f32(v & 1u), 1.0 - f32(v >> 1u));
    let grid = corner * vec2f(256.0, 128.0);
    let origin = vec2f(params.plow.y - 20.0, params.surface[slot].y);
    out.world = origin + grid * vec2f(0.75, -0.75);
    out.pos = ndc(out.world);
    out.cell = grid - 0.5;
    return out;
}

fn plow_sample(cell: vec2f) -> f32 {
    let p = clamp(cell, vec2f(0.0), vec2f(255.0, 127.0));
    let lo = min(vec2u(p), vec2u(254u, 126u));
    let t = p - vec2f(lo);
    let i = lo.y * 256u + lo.x;
    let a = mix(f32(plow_density[i]), f32(plow_density[i + 1u]), t.x);
    let b = mix(f32(plow_density[i + 256u]), f32(plow_density[i + 257u]), t.x);
    return mix(a, b, t.y) / 4096.0;
}

@fragment
fn plow_snow_fs(in: PlowSnowOut) -> @location(0) vec4f {
    let slot = params.plow_slot;
    let surf = params.surface[slot];
    let up = surf.y - in.world.y;
    let p = in.cell;
    let d = plow_sample(p);
    let above = plow_sample(p + vec2f(0.0, 3.0));

    // Only close the lower edge where a packed layer reaches the actual
    // resting pile. Require a kernel tail here so airborne chips stay free.
    var clearance = up;
    if up < max_height(slot) + 6.0 {
        clearance -= pile_height(slot, in.world.x).x;
    }
    let foot = 1.0 - smoothstep(0.0, 3.0, clearance);
    let contact = foot * smoothstep(0.35, 0.60, above) * smoothstep(0.01, 0.10, d);
    let density = mix(d, max(d, above), contact);
    let width = clamp(1.1 * fwidth(density), 0.025, 0.40);
    let coverage = saturate(0.5 + (density - 0.245) / width);
    if coverage <= 0.0 || in.world.x < surf.x0 || in.world.x >= surf.x0 + surf.width
        || up < 0.0 || hidden(in.world, params.rects) {
        return vec4f(0.0);
    }

    // Orient a softly rounded face from the outward density gradient.
    // A wider pair of skylight samples cools folds under the crest.
    let left = plow_sample(p - vec2f(3.0, 0.0));
    let right = plow_sample(p + vec2f(3.0, 0.0));
    let below = plow_sample(p - vec2f(0.0, 3.0));
    let normal = normalize(vec3f(left - right, below - above, 0.32 + 0.48 * saturate(density)));
    let sun = saturate(dot(normal, vec3f(-0.44, 0.73, 0.52)));
    let high = plow_sample(p + vec2f(-4.0, 8.0));
    let side = plow_sample(p + vec2f(3.0, 6.0));
    let shade = smoothstep(0.05, 0.83, 0.4 * above + 0.35 * high + 0.25 * side);
    let hollow = smoothstep(0.0, 0.38, 0.25 * (left + right + below + above) - density);

    // The steel takes some light off the snow touching the solver's curved
    // face. Neither this shadow nor the fine frost changes the silhouette.
    let back = blade_face(up).x;
    let steel = (1.0 - smoothstep(0.0, 4.5, abs(in.world.x - params.plow.y + back)))
        * (1.0 - smoothstep(26.0, 36.0, up));
    let frost = noise(p * 0.91) - 0.5;
    let cool = saturate(0.42 * (1.0 - sun) + 0.32 * shade + 0.16 * hollow
        + 0.06 * foot + 0.22 * steel - 0.14 * frost);
    let color = mix(vec3f(1.0), vec3f(0.60, 0.75, 0.93), cool * (1.0 - 0.36 * foot));

    let r = params.fade_rect;
    let outside = length(max(max(r.xy - in.world, in.world - r.xy - r.zw), vec2f(0.0)));
    let shown = 1.0 - params.fade * (1.0 - smoothstep(0.0, 16.0, outside));
    // A newly gathered bank should never appear ahead of a still invisible blade.
    let entering = smoothstep(0.0, BLADE_FADE, params.plow.y - surf.x0);
    let clip = vec2f(surf.x0, surf.x0 + surf.width);
    let edge = select(1.0, dock_edge(in.world.x, clip, 12.0), slot == DOCK);
    let a = 0.97 * coverage * shown * entering * edge;
    return vec4f(encode(color) * a, a);
}
