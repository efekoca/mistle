struct PlowSprite {
    origin: vec2f,
    size: vec2f,
    tile: vec2f,
    pivot: vec2f,
    angle: f32,
    glow: f32,
    clip: vec2f,
}

@group(0) @binding(9) var<uniform> plow_sprites: array<PlowSprite, 9>;

struct PlowOut {
    @builtin(position) pos: vec4f,
    @location(0) world: vec2f,
    @location(1) atlas: vec2f,
    @location(2) @interpolate(flat) glow: f32,
    @location(3) @interpolate(flat) clip: vec2f,
}

@vertex
fn plow_vs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> PlowOut {
    let corner = vec2f(f32(v & 1u), f32(v >> 1u));
    let sprite = plow_sprites[i];
    // Include the clear gutter for antialiasing at fractional positions.
    let local = corner * (sprite.size + 1.0) - 0.5;
    let c = cos(sprite.angle);
    let s = sin(sprite.angle);
    let turn = mat2x2f(c, s, -s, c);
    let world = sprite.origin + sprite.pivot + turn * (local - sprite.pivot);
    return PlowOut(ndc(world), world, sprite.tile + local, sprite.glow, sprite.clip);
}

@fragment
fn plow_fs(in: PlowOut) -> @location(0) vec4f {
    // Rigid rotation leaves pixel width unchanged. Use the tree's 3× filter
    // with the plow sheet bound at the same texture slot for this draw.
    let pixel = fwidth(in.world.y) * 3.0;
    if in.world.x < in.clip.x || in.world.x >= in.clip.y || hidden(in.world, params.rects) {
        return vec4f(0.0);
    }
    var color = tree_sample(in.atlas, pixel);
    if in.glow > 0.0 {
        let on = tree_sample(in.atlas + vec2f(30.0, 0.0), pixel);
        color = mix(color, on, in.glow);
    }
    let r = params.fade_rect;
    let outside = length(max(max(r.xy - in.world, in.world - r.xy - r.zw), vec2f(0.0)));
    let shown = 1.0 - params.fade * (1.0 - smoothstep(0.0, 16.0, outside));
    let edge = select(1.0, dock_edge(in.world.x, in.clip, 32.0), (params.plow_flags & 4u) != 0u);
    return color * (shown * edge);
}
