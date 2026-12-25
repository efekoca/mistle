// Head mask in draw order, then fabric (0 ruby/gold, 1 sapphire/silver).
@group(0) @binding(17) var<uniform> outfit: vec2u;

struct SnowmanOut {
    @builtin(position) pos: vec4f,
    @location(0) world: vec2f,
    @location(1) @interpolate(flat) ball: vec4f,
    @location(2) @interpolate(flat) foreground: u32,
    @location(3) @interpolate(flat) shape: vec4f,
    @location(4) uv: vec2f,
    @location(5) @interpolate(flat) seams: vec4f,
    @location(6) @interpolate(flat) cover: f32,
}

// Keep the eight accessories immediately after their head. A later ball
// (including a detached head) must cover every part of an earlier stack.
@vertex
fn snowman_vs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> SnowmanOut {
    let index = i / 9u;
    let part = i % 9u;
    if part == 0u {
        let q = ball_quad(v, index);
        return SnowmanOut(q.pos, q.world, q.ball, q.foreground, q.shape, vec2f(0.0), q.seams, q.cover);
    }
    if index == 0u || (outfit.x & (1u << index)) == 0u {
        return SnowmanOut();
    }

    // Intrinsic sprite boxes and anchors from placement.json. The button
    // carrier can need full detail while the head needs the small artwork.
    let button = part <= 3u;
    let carrier_index = select(index, index - 1u, button);
    let carrier = params.balls[carrier_index].xyz;
    let axes = ball_axes(carrier_index);
    let small = carrier.z < 14.0;
    let blue = outfit.y != 0u;
    var tile: vec2f;
    var size = vec2f(5.0);
    var anchor = vec2f(2.5);
    // Move anchors with the snow, keeping the artwork at its nominal scale.
    var scale = vec2f(carrier.z / 20.0);
    var offset: vec2f;
    var angle = 0.0;
    if button {
        let coal = array<f32, 3>(36.0, 4.0, 20.0);
        tile = vec2f(select(coal[part - 1u], 52.0, small), 84.0);
        offset = vec2f(0.0, -0.35 + 0.40 * f32(part - 1u)) * axes;
    } else if part == 4u {
        let chord = params.ball_seams[index].zw;
        offset = vec2f(0.0, chord.x);
        scale.x = chord.y / 8.0;
        size = vec2f(27.5, 29.0);
        anchor = vec2f(10.0, 5.0);
        tile = vec2f(4.0 + select(0.0, 36.0, small) + select(0.0, 72.0, blue), 44.0);
    } else if part <= 6u {
        tile = vec2f(select(select(4.0, 20.0, part == 6u), 52.0, small), 84.0);
        offset = vec2f(select(-0.30, 0.40, part == 6u), -0.10) * axes;
    } else if part == 7u {
        tile = vec2f(select(68.0, 88.0, small), 84.0);
        size = vec2f(12.0, 5.0);
        anchor = vec2f(1.0, 2.5);
        offset = vec2f(0.0, 0.20) * axes;
        angle = radians(16.0);
    } else {
        offset = vec2f(0.0, -0.60) * axes;
        if blue {
            tile = vec2f(select(60.0, 104.0, small), 4.0);
            size = vec2f(36.0, 31.5);
            anchor = vec2f(18.0, 28.0);
            angle = radians(3.0);
        } else {
            tile = vec2f(4.0, 4.0);
            size = vec2f(48.0, 30.0);
            anchor = vec2f(24.0, 27.0);
            angle = radians(-7.0);
        }
    }
    let local = vec2f(f32(v & 1u), f32(v >> 1u)) * size;
    let a = cos(angle);
    let b = sin(angle);
    let world = carrier.xy + offset + mat2x2f(a, b, -b, a) * ((local - anchor) * scale);
    let uv = (tile + local) / vec2f(160.0, 96.0);
    let foreground = params.foreground_balls & (1u << carrier_index);
    return SnowmanOut(ndc(world), world, vec4f(0.0), foreground, vec4f(0.0), uv, vec4f(0.0), 0.0);
}

@fragment
fn snowman_fs(in: SnowmanOut) -> @location(0) vec4f {
    if in.ball.z > 0.0 {
        return shade_ball(in.world, in.ball, in.foreground, in.shape, in.seams)
            * ball_cover(in.world.x, in.world.y, in.cover);
    }
    let pixel = textureSample(tree_atlas, tree_linear, in.uv);
    return pixel * object_visibility(in.world, in.foreground != 0u, fwidth(in.world.y));
}
