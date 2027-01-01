// The origin is on screen. Size and tile stay in the 3x Display P3 atlas's point space.
struct TreeSprite {
    origin: vec2f,
    size: vec2f,
    tile: vec2f,
    // From 0 to 1 a bulb blends into its lit tile. At -1 and below the sprite is the light one
    // throws around it and `tile` the tree underneath: -(1 + palette index + strength).
    glow: f32,
    scale: f32,
}

@group(0) @binding(8) var<uniform> tree_sprites: array<TreeSprite, 69>;
@group(1) @binding(0) var tree_atlas: texture_2d<f32>;
@group(1) @binding(1) var tree_linear: sampler;

struct TreeOut {
    @builtin(position) pos: vec4f,
    @location(0) world: vec2f,
    @location(1) atlas: vec2f,
    @location(2) @interpolate(flat) glow: f32,
    @location(3) span: vec2f,
}

@vertex
fn tree_vs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> TreeOut {
    let sprite = tree_sprites[i];
    let corner = vec2f(f32(v & 1u), f32(v >> 1u));
    let local = corner * sprite.size;
    let world = sprite.origin + local * sprite.scale;
    return TreeOut(ndc(world), world, sprite.tile + local, sprite.glow, corner * 2.0 - 1.0);
}

fn tree_tap(uv: vec2f) -> vec4f {
    return textureSampleLevel(tree_atlas, tree_linear, uv, 0.0);
}

fn tree_sample(at: vec2f, width: f32) -> vec4f {
    return atlas_sample(at * 3.0, width);
}

// `center` and the width of the pixel are in texels.
fn atlas_sample(center: vec2f, width: f32) -> vec4f {
    let texel = 1.0 / vec2f(textureDimensions(tree_atlas));
    let uv = center * texel;
    if width < 1.75 {
        return tree_tap(uv);
    }
    // Keep the original 1x filter, including its result at half-point bulb offsets.
    if abs(width - 3.0) < 0.001 {
        let d = (2.0 / 3.0) * texel;
        let e = vec2f(d.x, -d.y);
        return 0.25 * (tree_tap(uv - d) + tree_tap(uv + d) + tree_tap(uv - e) + tree_tap(uv + e));
    }

    // Integrate the pixel's box in atlas texels. Split each axis at the nearest
    // boundary. Above three texels the middle pair is always fully covered.
    let mid = round(center);
    let inner = select(0.0, 1.0, width > 3.0);
    let left = (width * 0.5 - inner) + (mid - center);
    let right = (width * 0.5 - inner) + (center - mid);
    // Each remaining strip spans at most two texels. One linear tap combines
    // a full texel and the covered fraction of its neighbour.
    let lo = (mid - (inner + 1.5) + 1.0 / max(left, vec2f(1.0))) * texel;
    let hi = (mid + (inner + 1.5) - 1.0 / max(right, vec2f(1.0))) * texel;
    var sum = left.y * (left.x * tree_tap(lo) + right.x * tree_tap(vec2f(hi.x, lo.y))) +
             right.y * (left.x * tree_tap(vec2f(lo.x, hi.y)) + right.x * tree_tap(hi));
    if width > 3.0 {
        let m = mid * texel;
        sum += 2.0 * (left.x * tree_tap(vec2f(lo.x, m.y)) + right.x * tree_tap(vec2f(hi.x, m.y)) +
                      left.y * tree_tap(vec2f(m.x, lo.y)) + right.y * tree_tap(vec2f(m.x, hi.y)) +
                      2.0 * tree_tap(m));
    }
    return sum / (width * width);
}

fn ground(dock_flag: u32) -> u32 {
    return select(0u, DOCK, (params.stand_flags & dock_flag) != 0u);
}

fn box_ground() -> u32 {
    return ground(4u);
}

// What stands in the pile of `slot` ends at its surface. The snow below is already drawn.
fn sunk(color: vec4f, world: vec2f, slot: u32) -> vec4f {
    let px = max(fwidth(world.y), 1e-3);
    let span = pile_span(slot);
    let surf = params.surface[slot];
    if world.y < span.x || world.y > span.y || world.x < surf.x0 || world.x >= surf.x0 + surf.width {
        return color;
    }
    let snow = shade_pile(slot, world, px);
    return (snow * color.a + color * (1.0 - snow.a)) * (1.0 - smoothstep(0.85, 0.97, snow.a));
}

// It has six texels for each point, as it can be drawn larger than the rest.
fn cozy_box_sample(at: vec2f) -> vec4f {
    return atlas_sample(at * 6.0, min(fwidth(at.y) * 6.0, 6.0));
}

// The two unlit box sprites use the glow channel for their own window layer.
@fragment
fn cozy_box_fs(in: TreeOut) -> @location(0) vec4f {
    let shown = object_visibility(in.world, in.glow > 0.0, fwidth(in.world.y));
    return sunk(cozy_box_sample(in.atlas) * shown, in.world, box_ground());
}

// How much the light brightens the branches instead of veiling them.
const LIT: f32 = 0.6;

fn thrown_light(in: TreeOut) -> vec4f {
    let bulb = floor(-in.glow);
    let d2 = dot(in.span, in.span);
    let near = max(1.0 - d2, 0.0);
    let strength = (-in.glow - bulb) * near * near / (1.0 + 8.0 * d2);
    let texel = 3.0 / vec2f(textureDimensions(tree_atlas));
    // The halo of the lit tile just below the glass has the colour of the light.
    let halo = tree_tap(vec2f(91.0 + 18.0 * bulb, 237.0) * texel);
    let tree = tree_tap(in.atlas * texel);
    return strength * halo / halo.a * (1.0 - LIT * tree);
}

@fragment
fn tree_fs(in: TreeOut) -> @location(0) vec4f {
    let pixel = fwidth(in.atlas.y) * 3.0;
    let shown = object_visibility(in.world, (params.stand_flags & 1u) != 0u, fwidth(in.world.y));
    if shown <= 0.0 {
        return vec4f(0.0);
    }
    if in.glow < 0.0 {
        return thrown_light(in) * shown;
    }
    var color = tree_sample(in.atlas, pixel);
    if in.glow > 0.0 {
        let bright = tree_sample(in.atlas + vec2f(100.0, 0.0), pixel);
        color = mix(color, bright, in.glow);
    }
    return sunk(color * shown, in.world, ground(2u));
}
