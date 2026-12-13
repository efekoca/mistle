// The origin is on screen. Size and tile stay in the 3x Display P3 atlas's point space.
struct TreeSprite {
    origin: vec2f,
    size: vec2f,
    tile: vec2f,
    glow: f32,
    scale: f32,
}

@group(0) @binding(8) var<uniform> tree_sprites: array<TreeSprite, 47>;
@group(1) @binding(0) var tree_atlas: texture_2d<f32>;
@group(1) @binding(1) var tree_linear: sampler;

struct TreeOut {
    @builtin(position) pos: vec4f,
    @location(0) world: vec2f,
    @location(1) atlas: vec2f,
    @location(2) @interpolate(flat) glow: f32,
}

@vertex
fn tree_vs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> TreeOut {
    let sprite = tree_sprites[i];
    let local = vec2f(f32(v & 1u), f32(v >> 1u)) * sprite.size;
    let world = sprite.origin + local * sprite.scale;
    return TreeOut(ndc(world), world, sprite.tile + local, sprite.glow);
}

fn tree_tap(uv: vec2f) -> vec4f {
    return textureSampleLevel(tree_atlas, tree_linear, uv, 0.0);
}

fn tree_sample(at: vec2f, width: f32) -> vec4f {
    let texel = 1.0 / vec2f(textureDimensions(tree_atlas));
    let center = at * 3.0;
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

@fragment
fn tree_fs(in: TreeOut) -> @location(0) vec4f {
    let pixel = fwidth(in.atlas.y) * 3.0;
    if hidden(in.world, params.rects) {
        return vec4f(0.0);
    }
    var color = tree_sample(in.atlas, pixel);
    if in.glow > 0.0 {
        let bright = tree_sample(in.atlas + vec2f(100.0, 0.0), pixel);
        color = mix(color, bright, in.glow);
    }
    let r = params.fade_rect;
    let outside = length(max(max(r.xy - in.world, in.world - r.xy - r.zw), vec2f(0.0)));
    let shown = 1.0 - params.fade * (1.0 - smoothstep(0.0, 16.0, outside));
    return color * shown;
}
