// Extra light only. The HEIC already contains the sky, the bright edges of the
// curtains and the lighthouse. Colours here are encoded Display P3.
struct Aurora {
    crop: vec4f,
    size: vec2f,
    beacon: f32,
    strength: f32,
    motion: vec4f, // level (0..2), clock (0..20 s), scene (0 Fjord, 1 Alpine, 2 Pine, 3 Bridge), wind (0..1)
}

const BEACON_HALO = vec3f(1.0, 0.82, 0.50);
const BEACON_WARM = vec3f(1.0, 0.95, 0.73);
const BEACON_CORE = vec3f(1.0, 0.99, 0.90);

@group(0) @binding(7) var<uniform> aurora: Aurora;

fn curtain_phase() -> f32 {
    return TAU * fract(aurora.motion.y / 20.0);
}

fn curtain_motion() -> f32 {
    return smoothstep(0.0, 2.0, aurora.motion.x);
}

// The three central cubics in sky.py: hem x/y, ray height and relative brightness.
const HEM = array(
    vec4f(565, 826, 255, 0.13), vec4f(965, 742, 380, 0.39),
    vec4f(1730, 754, 645, 1.0), vec4f(1850, 480, 561, 0.89),
    vec4f(1920, 320, 510, 0.65), vec4f(1110, 486, 355, 0.38),
    vec4f(1220, 343, 395, 0.36), vec4f(1350, 154, 475, 0.69),
    vec4f(2120, 318, 395, 0.89), vec4f(2440, 249, 290, 0.54),
);

struct AuroraOut {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) point: vec2f,
    @location(2) weight: f32,
    @location(3) @interpolate(flat) strip: u32,
}

@vertex
fn aurora_vs(@builtin(vertex_index) v: u32, @builtin(instance_index) strip: u32) -> AuroraOut {
    // Two vertices per ray, from the hem up. Only the vertical extent of the
    // painted folds is rasterised, even when the visible rectangle is cropped.
    let t = f32(v / 2u) / 64.0;
    let h = f32(v % 2u);
    let wide = select(0.0, 1.0, aurora.size.x == 5120.0);
    var out: AuroraOut;
    out.strip = strip;
    if strip == 0u {
        let flash = clamp(aurora.beacon, 0.0, 1.0);
        out.uv = 2.0 * vec2f(t, h) - 1.0;
        let extent = vec2f(240.0, 200.0) * (0.42 + 0.58 * flash);
        out.point = vec2f(1012.0 - 148.0 * wide, 1029.0) + extent * out.uv;
        out.weight = flash;
    } else if strip == 5u {
        let flash = clamp(aurora.beacon, 0.0, 1.0);
        out.uv = 2.0 * vec2f(t, h) - 1.0;
        let width = 78.0 + 18.0 * flash;
        out.point = vec2f(1012.0 - 148.0 * wide, 1586.0) + vec2f(width, 96.0) * out.uv;
        out.weight = flash;
    } else {
        // Strip 4 mirrors the lowest fold into the inlet, just as in water.py.
        let i = ((strip - 1u) % 3u) * 3u;
        let s = 1.0 - t;
        let ray = s*s*s * HEM[i] + 3.0*s*s*t * HEM[i+1u]
                + 3.0*s*t*t * HEM[i+2u] + t*t*t * HEM[i+3u];
        let x = ray.x * (1.0 + 0.075 * wide) - 100.0 * wide;
        let dx = (x - 2440.0) * 0.00022 * ray.z - 58.0;

        // Unroll the two turns so light travels along the S, reversing on the
        // middle run. Fade before the rays converge at either tight bend.
        let along = select(ray.x, 3700.0 - ray.x, strip == 2u);
        let u = select(along, 1260.0 + ray.x, strip == 3u);
        let motion = curtain_motion();
        let end = select(0.95, 0.95 - 0.045 * motion, strip == 2u);
        let ends = smoothstep(0.05, 0.21, t) * (1.0 - smoothstep(0.82, end, t));
        let lower = strip == 1u || strip == 4u;

        // Swing the hem below fixed, diffuse tips. The long lateral wave
        // subsides at the hairpin so the rays can't cross at the turn.
        let phase = curtain_phase();
        let swell = 0.0095 * u - 2.0 * phase;
        let tide = sin(0.014 * u - phase);
        let reach = select(0.45, 1.0, lower);
        let sway = 42.0 * motion * sin(0.5 * swell) * (1.0 - smoothstep(1670.0, 1850.0, ray.x));
        // Give the larger waves headroom over the western ridge. Mirror the
        // same displaced hem in the inlet, including its lateral movement.
        let wave = 0.080 * sin(swell) + 0.020 * tide;
        let rise = 0.115 * smoothstep(630.0, 765.0, ray.y);
        let lift = (wave + motion * (1.35 * wave + rise)) * reach;
        let y = ray.y - mix(lift, 1.0, h) * ray.z;
        out.point = vec2f(x + dx * h + sway * reach * (1.0 - h),
                          select(y, 1872.72 - 0.53 * y, strip == 4u));

        // A broad crest carries the finer rays up the face of each fold.
        let flow = smoothstep(-1.0, 1.0, cos(swell - 0.8 + 0.36 * tide));
        let crest = 0.14 + 0.86 * flow + 0.38 * motion * flow * flow;
        out.weight = ray.w * ends * select(0.42, 1.0, lower) * crest;
        let drift = u + (24.0 + 14.0 * motion) * sin(swell) + (10.0 + 6.0 * motion) * tide;
        out.uv = vec2f(drift, h);
    }
    // The wide SVG translates the entire group after its local transforms.
    // The 16:10 HEIC adds 144 pixels above the landscape drawing.
    let origin = vec2f(640.0 * wide, select(0.0, 144.0, aurora.size.y == 2400.0));
    let screen = (out.point + origin - aurora.crop.xy) / aurora.crop.zw;
    out.position = vec4f(screen * vec2f(2, -2) + vec2f(-1, 1), 0, 1);
    return out;
}

@fragment
fn aurora_fs(in: AuroraOut) -> @location(0) vec4f {
    if in.strip == 0u {
        let flash = in.weight;
        let dim = select(1.0, 0.85 + 0.15 * aurora.strength, aurora.strength > 0.0);
        let r = length(in.uv);
        let outer = 1.0 - smoothstep(0.0, 1.0, r);
        let inner = 1.0 - smoothstep(0.0, 0.48, r);
        let core = 1.0 - smoothstep(0.0, 0.19, r);
        let beam_x = 1.0 - smoothstep(0.0, 0.96, abs(in.uv.x));
        let beam_y = 1.0 - smoothstep(0.0, 0.13, abs(in.uv.y));
        let beam = beam_x * beam_x * beam_y * flash * flash;
        let halo_a = (0.035 + 0.34 * flash) * outer * outer + (0.045 + 0.36 * flash) * inner * inner;
        let core_a = (0.03 + 0.56 * flash) * core * core;
        let a = clamp((halo_a + core_a + 0.24 * beam) * dim, 0.0, 0.92);
        let warm = mix(BEACON_HALO, BEACON_WARM, clamp(inner + 0.6 * beam, 0.0, 1.0));
        let tint = mix(warm, BEACON_CORE, clamp(core * (0.45 + 0.55 * flash), 0.0, 1.0));
        return vec4f(tint * a, a);
    }
    if in.strip == 5u {
        let flash = in.weight;
        if flash <= 0.001 || aurora.strength <= 0.0 {
            return vec4f(0.0);
        }
        let p = in.point;
        let phase = curtain_phase();
        let ripple = 0.5 + 0.5 * cos(0.24 * (p.y - 1490.0) - 3.0 * phase + 2.2 * sin(0.06 * p.y + phase));
        let shimmer = 0.42 + 0.58 * ripple;
        let v = 0.5 + 0.5 * in.uv.y;
        let half_w = mix(0.62, 0.95, v);
        let horiz = 1.0 - smoothstep(0.08, half_w, abs(in.uv.x));
        let vert = smoothstep(0.0, 0.14, v) * (1.0 - smoothstep(0.55, 1.0, v));
        let a = (0.28 * flash) * aurora.strength * horiz * vert * shimmer;
        let tint = mix(BEACON_HALO, BEACON_WARM, ripple * flash);
        return vec4f(tint * a, a);
    }

    let p = in.point;
    let phase = curtain_phase();
    let motion = curtain_motion();
    var weight = in.weight * aurora.strength;
    var u = in.uv.x;
    if in.strip == 4u {
        // Keep the much fainter reflection between the headland and the ice.
        weight *= (0.09 - 0.03 * motion) * smoothstep(1430.0, 1550.0, p.x)
                * (1.0 - smoothstep(1670.0, 1720.0, p.y));
        u += 11.0 * sin(0.16 * p.y - 2.0 * phase) + 5.0 * sin(0.38 * p.y + phase);
    } else {
        // Leave the moon and western ridge clear. The upper folds end well
        // above the eastern peaks, and die away into the dark zenith.
        weight *= smoothstep(735.0, 970.0, p.x) * (1.0 - smoothstep(750.0, 810.0, p.y));
        weight *= smoothstep(30.0, 220.0, p.y);
    }

    let rays = 0.5 + 0.5 * cos(0.068 * u - 3.0 * phase + 0.7 * sin(0.095 * u - 4.0 * phase));
    let v = in.uv.y;
    // Soften the leading edge as its travel per frame increases.
    let veil = smoothstep(0.0, 0.11 + 0.035 * motion, v)
             * (1.0 - smoothstep(0.19, 0.84 + 0.11 * rays, v));
    // The moving crest must remain visible against the bright painted dusk sky.
    let a = 0.43 * weight * veil * (0.64 + 0.36 * rays + 0.16 * motion * (rays - 0.5));
    let green = mix(vec3f(0.64, 1.0, 0.84), vec3f(0.40, 1.0, 0.68), motion);
    let colour = mix(green, vec3f(0.38, 0.78, 1.0), smoothstep(0.12, 0.65, v));
    return vec4f(colour * a, a);
}
