// Offsets from the lighthouse, heights and half-lengths along the broken
// gold column. Catch the darker edges between the painted wave crests.
const FJORD_FLECKS = array(
    vec3f(14, 1499, 25), vec3f(-13, 1509, 34), vec3f(-11, 1519, 29), vec3f(13, 1535, 19),
    vec3f(-22, 1546, 28), vec3f(10, 1553, 41), vec3f(-12, 1563, 40), vec3f(9, 1575, 32),
    vec3f(14, 1586, 26), vec3f(22, 1598, 20), vec3f(-6, 1608, 42), vec3f(-18, 1615, 26),
    vec3f(4, 1628, 34), vec3f(-8, 1642, 23), vec3f(15, 1658, 31), vec3f(-6, 1672, 33),
);

// Centre and radii. Only x is relative to the open channel between ice floes.
const PINE_MIST = array(
    vec4f(-0.12, 1452, 0.83, 30), vec4f(0.06, 1474, 0.94, 51),
    vec4f(-0.04, 1491, 0.89, 28), vec4f(0.15, 1516, 0.76, 31),
);

struct WaterDetailOut {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) flow: vec2f,
    @location(2) @interpolate(flat) opacity: f32,
}

@vertex
fn water_detail_vs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> WaterDetailOut {
    var out: WaterDetailOut;
    out.position = vec4f(0, 0, 0, 1);
    let fjord = aurora.motion.z == 0.0;
    let mist = aurora.motion.z == 2.0 && i < 4u;
    if aurora.strength == 0.0 || !(fjord || mist) {
        return out;
    }

    let wide = aurora.size.x == 5120.0;
    let phase = curtain_phase();
    let motion = curtain_motion();
    let wind = aurora.motion.w;
    let seed = 2.4 * f32(i);
    out.uv = 2.0 * vec2f(f32(v % 2u), f32(v / 2u)) - 1.0;
    var point: vec2f;
    if fjord {
        let mark = FJORD_FLECKS[i];
        let wave = 0.078 * (mark.y - 1480.0) - 3.0 * phase;
        let ripple = sin(phase + seed);
        let shine = 0.5 + 0.35 * cos(wave) + 0.15 * ripple;
        let sway = vec2f(6.0 * sin(wave) + 4.0 * ripple, 1.9 * cos(wave));
        let centre = vec2f(select(1012.0, 1504.0, wide), 0) + mark.xy;
        point = centre + sway * (0.32 + 0.56 * motion + 0.12 * wind)
              + out.uv * vec2f(mark.z * (0.72 + 0.38 * shine), 10);
        out.flow = vec2f(0.42 * ripple, 0.24 + 0.06 * shine);

        // Separate the seven-second lamp envelope from the speed of the water.
        let pulse = 0.64 + 0.36 * cos(TAU * fract(aurora.seconds / 7.0));
        let fade = 1.0 - 0.60 * smoothstep(1610.0, 1690.0, mark.y);
        out.opacity = (0.34 + 0.38 * motion) * pulse * (0.4 + 0.6 * shine) * fade;
    } else {
        let layer = PINE_MIST[i];
        let channel = select(vec2f(1975, 310), vec2f(2490, 460), wide);
        point = layer.xy + out.uv * layer.zw;
        point.x = channel.x + channel.y * point.x;

        // Carry two scales of vapour across fixed, feathered banks. Wind
        // stretches the waves without changing either clock's wrap point.
        let u = out.uv.x * (7.2 - 1.6 * wind - 0.65 * motion);
        out.flow = vec2f(u - phase + seed, 2.4 * u - 2.0 * phase + 1.35 * seed);
        out.opacity = (0.15 + 0.22 * motion) * select(1.0, 0.58, i == 1u);
    }
    out.opacity *= aurora.strength;
    point.y += select(0.0, 144.0, aurora.size.y == 2400.0);
    let screen = (point - aurora.crop.xy) / aurora.crop.zw;
    out.position = vec4f(screen * vec2f(2, -2) + vec2f(-1, 1), 0, 1);
    return out;
}

@fragment
fn water_detail_fs(in: WaterDetailOut) -> @location(0) vec4f {
    let uv = in.uv;
    let pixel = fwidth(uv.y);
    var tint: vec3f;
    var mask: f32;
    if aurora.motion.z == 0.0 {
        // A moving gap splits each tapered glint. Conserve its brightness
        // as the highlight narrows to a single row in the small preview.
        let height = clamp(0.72 * pixel, 0.38, 0.94);
        let edge = abs(uv.y + 0.05 * uv.x) / height + 0.75 * uv.x * uv.x;
        let split = smoothstep(0.015, in.flow.y, abs(uv.x - in.flow.x));
        mask = (1.0 - smoothstep(0.09, 1.0, edge)) * split * (0.38 / height)
             * (1.0 - smoothstep(0.7, 1.0, abs(uv.x)));
        tint = vec3f(1.0, 0.88, 0.54);
    } else {
        let roll = sin(in.flow.x);
        let curl = sin(in.flow.y + 0.7 * roll);
        let y = uv.y + 0.18 * roll + 0.09 * curl;
        let density = 0.54 + 0.32 * roll + 0.14 * curl;
        mask = density * (1.0 - smoothstep(0.32, 1.0, abs(uv.x)))
             * (1.0 - smoothstep(0.0, 0.64 + 0.09 * roll, abs(y)));
        tint = vec3f(0.70, 0.89, 1.0);
    }
    let a = in.opacity * mask;
    return vec4f(tint * a, a);
}
