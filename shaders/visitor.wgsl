struct VisitorSprite {
    origin: vec2f,
    size: vec2f,
    tile: vec2f,
    rotation: vec2f,
    clip: vec2f,
    opacity: f32,
    padding: f32,
}

@group(0) @binding(15) var<uniform> visitor_sprites: array<VisitorSprite, 19>;

struct VisitorOut {
    @builtin(position) pos: vec4f,
    @location(0) world: vec2f,
    @location(1) atlas: vec2f,
    @location(2) @interpolate(flat) clip: vec2f,
    @location(3) @interpolate(flat) opacity: f32,
}

// Both boots use the same post-relaxation bed as the visible pile. Average
// across a sole so a single flake landing cannot jerk all 19 parts upwards.
fn sole_height(slot: u32, x: f32) -> f32 {
    let surf = params.surface[slot];
    let c = i32(floor((x - surf.x0) * surf.inv_col_w));
    let last = max(0, i32(surface_columns(slot)) - 1);
    let span = max(1, i32(round(3.0 * surf.inv_col_w)));
    let h = 0.25 * (column_height(slot, c - span, last)
        + 2.0 * column_height(slot, c, last)
        + column_height(slot, c + span, last));
    if slot == DOCK {
        // The visible bed in snow_fs thins and curves down at both ends.
        let d = min(x - surf.x0, surf.x0 + surf.width - x);
        if d <= STEEP {
            return 0.0;
        }
        if d < CORNER {
            let r = CORNER - d;
            let drop = CORNER - sqrt(CORNER * CORNER - r * r);
            return max(0.0, h * smoothstep(STEEP, CORNER, d) - drop);
        }
    }
    return h;
}

@vertex
fn visitor_vs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> VisitorOut {
    let sprite = visitor_sprites[i];
    let corner = vec2f(f32(v & 1u), f32(v >> 1u));
    // Carry a half-point of clear gutter through the rotation for filtered edges.
    let local = corner * (sprite.size + 1.0) - 0.5;
    let axis = sprite.rotation;
    let turn = mat2x2f(axis, vec2f(-axis.y, axis.x));
    var world = sprite.origin + turn * local;
    let stance = params.boots;
    if stance.w > 0.0 {
        let slot = u32(stance.w) - 1u;
        let h = mix(sole_height(slot, stance.x), sole_height(slot, stance.y), stance.z);
        world.y -= h - min(1.6, 0.4 * h);
    }
    return VisitorOut(ndc(world), world, sprite.tile + local, sprite.clip, sprite.opacity);
}

@fragment
fn visitor_fs(in: VisitorOut) -> @location(0) vec4f {
    // Subpixel vertex snapping on small rotated limbs can move the derivative
    // across the 1× filter threshold. Keep a stable 3×3 footprint there.
    let width = 3.0 * fwidth(in.world.y);
    let pixel = select(width, 3.0, abs(width - 3.0) < 0.01);
    if in.opacity <= 0.0 || in.world.x < in.clip.x || in.world.x >= in.clip.y || hidden(in.world, params.rects) {
        return vec4f(0.0);
    }
    let r = params.fade_rect;
    let outside = length(max(max(r.xy - in.world, in.world - r.xy - r.zw), vec2f(0.0)));
    let shown = 1.0 - params.fade * (1.0 - smoothstep(0.0, 16.0, outside));
    return tree_sample(in.atlas, pixel) * (shown * in.opacity);
}
