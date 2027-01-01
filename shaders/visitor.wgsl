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
    let h = sum / weight * floor_end(slot, x).x;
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
    let px = max(fwidth(in.world.y), 1e-3);
    let shown = object_visibility(in.world, true, px);
    if in.opacity <= 0.0 || in.world.x < in.clip.x || in.world.x >= in.clip.y || shown == 0.0 {
        return vec4f(0.0);
    }
    var edge = 1.0;
    let walks = params.boots.w > 0.0;
    let slot = select(DOCK, u32(params.boots.w) - 1u, walks);
    if in.feather < 0.0 {
        let cut = gate_cut(in.world.y - params.surface[slot].y);
        let d = min(in.world.x - in.clip.x, in.clip.y - in.world.x);
        edge = saturate(0.5 + (d - cut) * (3.0 / VISITOR_SCALE) / pixel);
    } else if in.feather > 0.0 {
        edge = dock_edge(in.world.x, in.clip, in.feather);
    }
    // The boots sink into a pile that is already drawn.
    if walks {
        let buried = bank(slot, in.world, px).cover;
        edge *= 1.0 - buried * uncovered(in.world, params.surface[slot].order, params.window_corner.x, px);
    }
    return tree_sample(in.atlas, pixel) * (in.opacity * edge * shown);
}

// A fading visitor is first drawn by itself, then laid on the screen as one picture.
@vertex
fn visitor_layer_vs(@builtin(vertex_index) v: u32) -> VisitorOut {
    let layer = visitor_sprites[0];
    let world = layer.origin + vec2f(f32(v & 1u), f32(v >> 1u)) * layer.size;
    return VisitorOut(ndc(world), world, layer.tile, layer.clip, layer.opacity, layer.feather);
}

// Pixel for pixel, `atlas` being the first one on the screen. What the cat is drawn over lies
// `feather` further right. It must not show through what comes over both as that fades.
@fragment
fn visitor_layer_fs(in: VisitorOut) -> @location(0) vec4f {
    let at = vec2i(in.pos.xy - in.atlas);
    let front = textureLoad(tree_atlas, at, 0);
    if in.feather == 0.0 {
        return front * in.opacity;
    }
    let behind = textureLoad(tree_atlas, at + vec2i(i32(in.feather), 0), 0);
    return behind * (in.opacity * (1.0 - front.a) / (1.0 - in.opacity * front.a));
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

// No corner of a turned frame lies further from the anchor.
const CAT_REACH: f32 = 128.0;

@group(0) @binding(18) var<uniform> cat: Cat;
@group(0) @binding(19) var<storage, read> cat_vertices: array<CatVertex, CAT_MAX_VERTICES>;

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
    out.clip = vec2f(select(0.0, 1.0, skip_fade), f32(piles_near_cat()));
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

// The cat stands in front of the tree and the snowmen, which stand on the piles. So lay the snow
// before her over her again, inside her own outline: her paws still sink into it.
fn in_snow(color: vec4f, world: vec2f, px: f32, piles: u32) -> vec4f {
    var out = color;
    if color.a <= 0.0 {
        return out;
    }
    var slot = 0u;
    for (var left = piles; left != 0u; left >>= 1u) {
        let surf = params.surface[slot];
        let span = pile_span(slot);
        let x = world.x - surf.x0;
        if (left & 1u) != 0u && x >= 0.0 && x < surf.width && world.y >= span.x && world.y <= span.y {
            let snow = shade_pile(slot, world, px);
            out = snow * color.a + out * (1.0 - snow.a);
        }
        slot++;
    }
    return out;
}

// One bit for each pile that can reach her, so that a pixel doesn't have to test them all.
fn piles_near_cat() -> u32 {
    // SLOTS + 2 is the Cozy Box. She sinks into the snow with it.
    if cat.slot == SLOTS + 2u {
        return 1u << box_ground();
    }
    let front = (params.foreground_balls & FRONT_LAYER) != 0u;
    let at = cat.anchor;
    var piles = 0u;
    for (var slot = 0u; slot < SLOTS; slot++) {
        let surf = params.surface[slot];
        let span = pile_span(slot);
        let level = at.y + CAT_REACH > span.x && at.y - CAT_REACH < span.y;
        let beside = at.x + CAT_REACH > surf.x0 && at.x - CAT_REACH < surf.x0 + surf.width;
        // In front of the windows, only the snow she stands in is before her.
        if level && beside && (!front || slot == cat.slot || slot == cat.from_slot) {
            piles |= 1u << slot;
        }
    }
    return piles;
}

// On the floor she is in front of the end of the Dock.
fn over_dock(pt: vec2f, front: bool) -> bool {
    if cat.slot != 0u || !at_dock(pt) {
        return false;
    }
    for (var r = 1u; r < params.rects && !front; r++) {
        if inside(pt, params.rect[r]) {
            return false;
        }
    }
    return true;
}

@fragment
fn cat_fs(in: VisitorOut) -> @location(0) vec4f {
    let px = max(fwidth(in.world.y), 1e-3);
    let pixel = min(3.0 * max(length(dpdx(in.atlas)), length(dpdy(in.atlas))), 3.0);
    let front = (params.foreground_balls & FRONT_LAYER) != 0u;
    var shown: f32;
    if over_dock(in.world, front) {
        shown = 1.0;
    } else if !front && in.clip.x > 0.0 {
        // The supporting window's fade never replaces real occluders.
        shown = uncovered(in.world, params.rects, 0.0, px);
    } else {
        shown = object_visibility(in.world, front, px);
    }
    if shown == 0.0 || in.opacity <= 0.0 {
        return vec4f(0.0);
    }
    if in.feather > 0.0 {
        let snow = cat_snow(tree_sample(in.atlas, pixel), in.feather, pixel);
        return in_snow(snow * shown, in.world, px, u32(in.clip.y));
    }
    let color = cat_sample(in.atlas, pixel);
    return in_snow(color * (in.opacity * shown), in.world, px, u32(in.clip.y));
}

// The ball in her paws lies in the same snow.
@fragment
fn cat_ball_fs(in: BallOut) -> @location(0) vec4f {
    let px = max(fwidth(in.world.y), 1e-3);
    let ball = shade_ball(in.world, in.ball, in.foreground, in.shape, in.seams);
    return in_snow(ball, in.world, px, piles_near_cat());
}
