struct VisitorSprite {
    origin: vec2f,
    size: vec2f,
    tile: vec2f,
    rotation: vec2f,
    clip: vec2f,
    opacity: f32,
    feather: f32,
}

@group(0) @binding(15) var<uniform> visitor_sprites: array<VisitorSprite, 19>;

struct VisitorOut {
    @builtin(position) pos: vec4f,
    @location(0) world: vec2f,
    @location(1) atlas: vec2f,
    @location(2) @interpolate(flat) clip: vec2f,
    @location(3) @interpolate(flat) opacity: f32,
    @location(4) @interpolate(flat) feather: f32,
}

// The nine-point sole spans at most five column centres. Fade their weights
// to zero at the edges so crossing a column boundary never jolts the pose.
fn sole_height(slot: u32, x: f32) -> f32 {
    let surf = params.surface[slot];
    let u = (x - surf.x0) * surf.inv_col_w;
    let c = i32(floor(u));
    let offset = fract(u) - 0.5;
    let last = max(0, i32(surface_columns(slot)) - 1);
    let radius = max(1.0, SOLE_RADIUS * surf.inv_col_w);
    var sum = 0.0;
    var weight = 0.0;
    for (var i = -2; i <= 2; i++) {
        let w = 1.0 - smoothstep(0.0, radius, abs(f32(i) - offset));
        sum += w * column_height(slot, c + i, last);
        weight += w;
    }
    let h = sum / weight;
    if slot == DOCK {
        // The visible bed in snow_fs thins and curves down at both ends.
        let u = x - surf.x0;
        let d = min(u, surf.width - u);
        let curve = params.dock_corner;
        if d <= curve.y {
            return 0.0;
        }
        if d < curve.x {
            let profile = corner_profile(d, curve);
            return max(0.0, h * profile.y - profile.x);
        }
    }
    return h;
}

@vertex
fn visitor_vs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> VisitorOut {
    let sprite = visitor_sprites[i];
    let corner = vec2f(f32(v & 1u), f32(v >> 1u));
    // Keep a half screen point of clear gutter for the 1× filter.
    let local = corner * (sprite.size * VISITOR_SCALE + 1.0) - 0.5;
    let axis = sprite.rotation;
    let turn = mat2x2f(axis, vec2f(-axis.y, axis.x));
    var world = sprite.origin + turn * local;
    let stance = params.boots;
    if stance.w > 0.0 {
        let slot = u32(stance.w) - 1u;
        let h = mix(sole_height(slot, stance.x), sole_height(slot, stance.y), stance.z);
        world.y -= max(0.0, h - 0.35);
    }
    let atlas = sprite.tile + local / VISITOR_SCALE;
    return VisitorOut(ndc(world), world, atlas, sprite.clip, sprite.opacity, sprite.feather);
}

@fragment
fn visitor_fs(in: VisitorOut) -> @location(0) vec4f {
    // One screen pixel in atlas texels, independent of joint rotation.
    let pixel = 3.0 * length(dpdx(in.atlas));
    if in.opacity <= 0.0 || in.world.x < in.clip.x || in.world.x >= in.clip.y || object_visibility(in.world, true) == 0.0 {
        return vec4f(0.0);
    }
    var edge = 1.0;
    if in.feather < 0.0 {
        let cut = gate_cut(in.world.y - params.surface[DOCK].y);
        let d = min(in.world.x - in.clip.x, in.clip.y - in.world.x);
        edge = saturate(0.5 + (d - cut) * (3.0 / VISITOR_SCALE) / pixel);
    } else if in.feather > 0.0 {
        edge = dock_edge(in.world.x, in.clip, in.feather);
    }
    return tree_sample(in.atlas, pixel) * (in.opacity * edge);
}
