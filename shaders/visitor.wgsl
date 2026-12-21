struct VisitorSprite {
    origin: vec2f,
    size: vec2f,
    tile: vec2f,
    rotation: vec2f,
    clip: vec2f,
    opacity: f32,
    feather: f32,
}

@group(0) @binding(15) var<uniform> visitor_sprites: array<VisitorSprite, VISITOR_PARTS>;

struct VisitorOut {
    @builtin(position) pos: vec4f,
    @location(0) world: vec2f,
    @location(1) atlas: vec2f,
    @location(2) @interpolate(flat) clip: vec2f,
    @location(3) @interpolate(flat) opacity: f32,
    // Constant on sprites and snow, interpolated across a folding paw.
    @location(4) feather: f32,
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

fn pose_vertex(sprite: VisitorSprite, v: u32, scale: f32) -> VisitorOut {
    let corner = vec2f(f32(v & 1u), f32(v >> 1u));
    // Keep a half screen point of clear gutter for the 1× filter.
    let local = corner * (sprite.size * scale + 1.0) - 0.5;
    let axis = sprite.rotation;
    let turn = mat2x2f(axis, vec2f(-axis.y, axis.x));
    let world = sprite.origin + turn * local;
    let atlas = sprite.tile + local / scale;
    return VisitorOut(ndc(world), world, atlas, sprite.clip, sprite.opacity, sprite.feather);
}

@vertex
fn visitor_vs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> VisitorOut {
    let sprite = visitor_sprites[i];
    var out = pose_vertex(sprite, v, VISITOR_SCALE);
    let stance = params.boots;
    if stance.w > 0.0 {
        let slot = u32(stance.w) - 1u;
        let h = mix(sole_height(slot, stance.x), sole_height(slot, stance.y), stance.z);
        out.world.y -= max(0.0, h - 0.35);
        out.pos = ndc(out.world);
    }
    return out;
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

struct Cat {
    anchor: vec2f,
    slot: u32,
    from_slot: u32,
    land_t: f32,
    from_dock_x0: f32,
    from_dock_width: f32,
    dusting: f32,
    paws: vec4f,
    weights: vec4f,
}

struct CatVertex {
    world: vec2f,
    atlas: vec2f,
    opacity: f32,
    feather: f32,
}

const CAT_QUAD_VERTICES: u32 = 12u;

@group(0) @binding(18) var<uniform> cat: Cat;
@group(0) @binding(19) var<storage, read> cat_vertices: array<CatVertex, CAT_MAX_VERTICES>;
@group(0) @binding(20) var<storage, read> cat_quad_vertices: array<CatVertex, CAT_QUAD_VERTICES>;

fn cat_sole_height(slot: u32, x: f32) -> f32 {
    let surf = params.surface[slot];
    if slot != DOCK || surf.width > 0.0 {
        return sole_height(slot, x);
    }
    // When the Dock vanishes, hold_mask preserves its pile buffer while surface[DOCK] resets.
    if cat.from_dock_width <= 0.0 {
        return 0.0;
    }
    let col_w = max(COL_W, cat.from_dock_width / f32(COLS));
    let inv_col_w = 1.0 / col_w;
    let u = (x - cat.from_dock_x0) * inv_col_w;
    let c = i32(floor(u));
    let offset = fract(u) - 0.5;
    let last = max(0, i32(min(COLS, u32(ceil(cat.from_dock_width * inv_col_w)))) - 1);
    let radius = max(1.0, SOLE_RADIUS * inv_col_w);
    var sum = 0.0;
    var weight = 0.0;
    for (var i = -2; i <= 2; i++) {
        let w = 1.0 - smoothstep(0.0, radius, abs(f32(i) - offset));
        sum += w * column_height(DOCK, c + i, last);
        weight += w;
    }
    let h = sum / weight;
    let edge = x - cat.from_dock_x0;
    let d = min(edge, cat.from_dock_width - edge);
    let curve = params.dock_corner;
    if d <= curve.y {
        return 0.0;
    }
    if d < curve.x {
        let profile = corner_profile(d, curve);
        return max(0.0, h * profile.y - profile.x);
    }
    return h;
}

fn cat_lift(slot: u32) -> f32 {
    if slot >= SLOTS {
        return 0.0;
    }
    var height = 0.0;
    for (var j = 0u; j < 4u; j++) {
        if cat.weights[j] > 0.0 {
            let x = cat.anchor.x + cat.paws[j];
            height += cat.weights[j] * cat_sole_height(slot, x);
        }
    }
    return height - clamp(height * 0.3, 0.0, 6.0);
}

fn cat_vertex(vert: CatVertex) -> VisitorOut {
    var out: VisitorOut;
    out.world = vert.world;
    out.atlas = vert.atlas;
    // SLOTS + 1 is a closed support whose drag fade is still active.
    let skip_fade = (cat.slot > 0u && cat.slot < DOCK) || cat.from_slot == SLOTS + 1u;
    out.clip = vec2f(select(0.0, 1.0, skip_fade), 0.0);
    out.opacity = vert.opacity;
    out.feather = vert.feather;
    if out.feather > 0.0 {
        let amount = cat.dusting * out.opacity;
        if amount <= 0.0 {
            // Collapse an empty patch before sampling the bed or rasterizing.
            out.pos = vec4f(0.0, 0.0, 0.0, 1.0);
            return out;
        }
        // Grow the first grains quickly enough to have a solid core at 2x.
        out.feather = 0.25 * saturate(8.0 * amount) + amount * (0.48 + 0.27 * amount);
        out.opacity = 1.0;
    }
    out.world += cat.anchor;
    var lift = cat_lift(cat.slot);
    if cat.from_slot != cat.slot && cat.land_t < 1.0 {
        lift = mix(cat_lift(cat.from_slot), lift, cat.land_t);
    }
    out.world.y -= lift;
    out.pos = ndc(out.world);
    return out;
}

@vertex
fn cat_vs(@builtin(vertex_index) v: u32) -> VisitorOut {
    return cat_vertex(cat_vertices[v]);
}

@vertex
fn cat_quad_vs(@builtin(vertex_index) v: u32) -> VisitorOut {
    return cat_vertex(cat_quad_vertices[v]);
}

// RG carry the arrival of the grain and its lower facet, weighted by the
// painted silhouette. Only the moving boundary gets one pixel of antialiasing.
fn cat_snow(mask: vec4f, front: f32, pixel: f32) -> vec4f {
    // At 1x tree_sample already integrates four taps.
    let edge = min(0.18, pixel * (0.35 / 3.0));
    let t = front * (1.0 + edge);
    let cover = clamp((t * mask.a - mask.rg) / edge, vec2f(0.0), vec2f(mask.a));
    let a = cover.x;
    let shade = max(a - cover.y, (mask.a - mask.b) * 4.8 * a);
    let rgb = vec3f(a) - vec3f(0.40, 0.22, 0.04) * shade;
    return vec4f(rgb, a);
}

// On the curled back a single texel can span several screen pixels.
// Reconstruct only magnified, translucent edges with a cubic B-spline.
// Pair the four weights on each axis into two hardware linear samples.
fn cat_sample(at: vec2f, pixel: f32) -> vec4f {
    let color = tree_sample(at, pixel);
    let edge = min(color.a, 1.0 - color.a);
    if pixel >= 1.0 || edge <= 0.0 {
        return color;
    }
    let p = 3.0 * at - 0.5;
    let f = fract(p);
    let g = 1.0 - f;
    let w0 = g * g * g / 6.0;
    let w1 = (4.0 + f * f * (3.0 * f - 6.0)) / 6.0;
    let w2 = (4.0 + g * g * (3.0 * g - 6.0)) / 6.0;
    let w3 = f * f * f / 6.0;
    let size = vec2f(textureDimensions(tree_atlas));
    let lo = (floor(p) - 0.5 + w1 / (w0 + w1)) / size;
    let hi = (floor(p) + 1.5 + w3 / (w2 + w3)) / size;
    let w = w2 + w3;
    let top = mix(tree_tap(lo), tree_tap(vec2f(hi.x, lo.y)), w.x);
    let bottom = mix(tree_tap(vec2f(lo.x, hi.y)), tree_tap(hi), w.x);
    let filtered = mix(top, bottom, w.y);
    // Recover the edge contrast without changing premultiplied fur hues.
    let crisp = filtered * (filtered.a * (3.0 - 2.0 * filtered.a));
    let weight = smoothstep(0.0, 0.08, edge) * (1.0 - smoothstep(0.6, 1.0, pixel));
    return mix(color, crisp, weight);
}

@fragment
fn cat_fs(in: VisitorOut) -> @location(0) vec4f {
    // Cap filter width to 3 atlas texels so narrowed silhouette meshes never sample across gutters.
    let pixel = min(3.0 * max(length(dpdx(in.atlas)), length(dpdy(in.atlas))), 3.0);
    let edge_width = max(0.001, fwidth(in.feather));
    let front = (params.foreground_balls & FRONT_LAYER) != 0u;
    var shown: f32;
    if !front && in.clip.x > 0.0 {
        // The supporting window's fade never replaces real occluders.
        shown = uncovered(in.world, params.rects, 0.0, 0.0);
    } else {
        shown = object_visibility(in.world, front);
    }
    if shown == 0.0 || in.opacity <= 0.0 {
        return vec4f(0.0);
    }
    if in.feather > 0.0 {
        return cat_snow(tree_sample(in.atlas, pixel), in.feather, pixel) * shown;
    }
    let color = cat_sample(in.atlas, pixel);
    if in.feather < 0.0 {
        // The paw is occluded by the haunch. Antialias the cut over one
        // screen pixel and shade only the narrow strip under the fur.
        let d = -in.feather;
        let coverage = smoothstep(0.0, edge_width, d);
        let light = mix(vec3f(0.81, 0.85, 0.91), vec3f(1.0), smoothstep(0.0, 1.2, d));
        return color * vec4f(light, 1.0) * (coverage * in.opacity * shown);
    }
    return color * (in.opacity * shown);
}
