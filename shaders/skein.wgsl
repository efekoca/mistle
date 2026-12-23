// A skein of geese in metres and seconds, seen from the ground over the horizon of the drawing.
struct Skein {
    crop: vec4f,    // The strip of sky on this surface, in units of the drawing.
    view: vec4f,    // Focal length, middle column and horizon row in units, then the daylight.
    leader: vec4f,  // Right of, above and beyond the viewer, then the seconds since take-off.
    heading: vec4f, // Unit vector, then the number of birds.
}
@group(0) @binding(7) var<uniform> skein: Skein;

// Wingbeats and metres a second in cruising flight.
const BEAT = 4.2;
const CRUISE = 14.5;

struct SkeinOut {
    @builtin(position) position: vec4f,
    @location(0) point: vec2f,
    // Leading edge at the shoulder, wrist and tip, then the trailing edge below each.
    @location(1) @interpolate(flat) far_a: vec4f,
    @location(2) @interpolate(flat) far_b: vec4f,
    @location(3) @interpolate(flat) far_c: vec4f,
    @location(4) @interpolate(flat) near_a: vec4f,
    @location(5) @interpolate(flat) near_b: vec4f,
    @location(6) @interpolate(flat) near_c: vec4f,
    // Bill, head, throat, breast, belly, rump and tail, then units per metre.
    @location(7) @interpolate(flat) spine_a: vec4f,
    @location(8) @interpolate(flat) spine_b: vec4f,
    @location(9) @interpolate(flat) spine_c: vec4f,
    @location(10) @interpolate(flat) spine_d: vec4f,
    @location(11) @interpolate(flat) shade: vec4f, // Arm and hand of the far wing, then of the near one.
}

fn sight(p: vec3f) -> vec2f {
    return vec2f(skein.view.y, skein.view.z) + skein.view.x * vec2f(p.x, -p.y) / p.z;
}

struct Wing {
    shoulder: vec3f,
    wrist: vec3f,
    tip: vec3f,
    // The trailing edge below each.
    root: vec3f,
    middle: vec3f,
    end: vec3f,
}

struct Frame {
    ahead: vec3f,
    right: vec3f,
    up: vec3f,
}

fn wing(root: vec3f, side: f32, stroke: f32, f: Frame) -> Wing {
    // The hand follows the arm with a lag. It folds back on the way up.
    let arm = 0.14 + 0.56 * cos(stroke);
    let hand = 0.08 + 0.82 * cos(stroke - 0.75);
    let fold = max(0.0, -sin(stroke));
    let out = side * f.right;
    let reach = cos(0.14 - 0.10 * fold) * (cos(arm) * out + sin(arm) * f.up) + sin(0.14 - 0.10 * fold) * f.ahead;
    let sweep = 0.24 + 0.55 * fold;
    let span = cos(sweep) * (cos(hand) * out + sin(hand) * f.up) - sin(sweep) * f.ahead;
    // Leading edge down on the power stroke, up on the return.
    let twist = 0.16 * sin(stroke);
    let chord = -cos(twist) * f.ahead + sin(twist) * f.up;
    let shoulder = root + 0.07 * out + 0.05 * f.up + 0.13 * f.ahead;
    let wrist = shoulder + 0.38 * reach;
    let tip = wrist + 0.44 * span;
    return Wing(shoulder, wrist, tip,
                shoulder + 0.31 * chord, wrist + 0.29 * chord, mix(wrist, tip, 0.76) + 0.15 * chord);
}

// Light on the side of a wing we see: sun from the upper left and a glow from the snow below.
fn feathers(a: vec3f, b: vec3f, c: vec3f, up: vec3f) -> f32 {
    var n = normalize(cross(b - a, c - a));
    n *= select(-1.0, 1.0, dot(n, up) > 0.0);
    let above = dot(n, a) < 0.0;
    n *= select(-1.0, 1.0, above);
    let light = 0.45 + 0.60 * max(0.0, dot(n, vec3f(-0.45, 0.74, -0.50))) + 0.40 * max(0.0, -n.y);
    return light * select(0.42, 0.30, above);
}

@vertex
fn skein_vs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> SkeinOut {
    let age = skein.leader.w;
    let birds = u32(skein.heading.w);
    var f: Frame;
    f.ahead = skein.heading.xyz;
    f.right = normalize(vec3f(f.ahead.z, 0.0, -f.ahead.x));
    f.up = cross(f.ahead, f.right);
    var seed = 97u * birds + 31u * i + 7u;
    let r = vec4f(rand(&seed), rand(&seed), rand(&seed), rand(&seed));

    // One arm of the V is longer. Each bird holds its station loosely, and a weave of the
    // leader runs down the line.
    let short = (birds - 1u) * 2u / 5u;
    let paired = i <= 2u * short;
    let rank = f32(select(i - short, (i + 1u) / 2u, paired));
    let arm = select(1.0, select(1.0, -1.0, i % 2u == 1u), paired);
    let behind = 2.45 * rank + 0.7 * (r.x - 0.5) * min(rank, 1.0) + 0.22 * sin(0.61 * age + TAU * r.y);
    let aside = arm * (1.65 * rank - 0.035 * rank * rank) + 0.20 * sin(0.83 * age + TAU * r.z)
              + 0.30 * sin(0.70 * age - 0.55 * rank);
    // A bird beats its wings where the one ahead beat them, to ride the same rising air.
    let beat = TAU * BEAT * (age - behind / CRUISE) + 1.4 * (r.w - 0.5) + 0.4 * sin(0.37 * age + TAU * r.z);
    let stroke = beat + 0.2 * cos(beat);
    let rise = 0.16 * sin(0.53 * age + TAU * r.x) - 0.025 * sin(stroke - 0.4);
    let at = skein.leader.xyz - behind * f.ahead + aside * f.right + rise * f.up;

    let near = select(1.0, -1.0, dot(f.right, at) > 0.0);
    let a = wing(at, -near, stroke, f);
    let b = wing(at, near, stroke, f);
    let bill = at + 0.60 * f.ahead + 0.030 * f.up;
    let head = at + 0.49 * f.ahead + 0.045 * f.up;
    let throat = at + 0.36 * f.ahead + 0.020 * f.up;
    let breast = at + 0.15 * f.ahead - 0.015 * f.up;
    let belly = at - 0.08 * f.ahead - 0.020 * f.up;
    let rump = at - 0.26 * f.ahead + 0.010 * f.up;
    let tail = at - 0.43 * f.ahead + 0.020 * f.up;

    var out: SkeinOut;
    let scale = skein.view.x / at.z;
    out.far_a = vec4f(sight(a.shoulder), sight(a.wrist));
    out.far_b = vec4f(sight(a.tip), sight(a.root));
    out.far_c = vec4f(sight(a.middle), sight(a.end));
    out.near_a = vec4f(sight(b.shoulder), sight(b.wrist));
    out.near_b = vec4f(sight(b.tip), sight(b.root));
    out.near_c = vec4f(sight(b.middle), sight(b.end));
    out.spine_a = vec4f(sight(bill), sight(head));
    out.spine_b = vec4f(sight(throat), sight(breast));
    out.spine_c = vec4f(sight(belly), sight(rump));
    out.spine_d = vec4f(sight(tail), scale, 0.0);
    out.shade = vec4f(feathers(a.shoulder, a.wrist, a.root, f.up), feathers(a.wrist, a.tip, a.middle, f.up),
                      feathers(b.shoulder, b.wrist, b.root, f.up), feathers(b.wrist, b.tip, b.middle, f.up));

    var low = min(out.spine_a.xy, out.spine_d.xy);
    var high = max(out.spine_a.xy, out.spine_d.xy);
    low = min(low, min(min(out.far_a.zw, out.far_b.xy), min(out.near_a.zw, out.near_b.xy)));
    high = max(high, max(max(out.far_a.zw, out.far_b.xy), max(out.near_a.zw, out.near_b.xy)));
    low = min(low, min(min(out.far_c.xy, out.far_c.zw), min(out.near_c.xy, out.near_c.zw)));
    high = max(high, max(max(out.far_c.xy, out.far_c.zw), max(out.near_c.xy, out.near_c.zw)));
    let corner = vec2f(f32(v % 2u), f32(v / 2u));
    out.point = mix(low - 0.2 * scale, high + 0.2 * scale, corner);
    let screen = (out.point - skein.crop.xy) / skein.crop.zw;
    out.position = vec4f(screen * vec2f(2, -2) + vec2f(-1, 1), 0, 1);
    return out;
}

// Squared distance to one side of a panel, then -1 if a ray to the right of `p` crosses it.
fn side(p: vec2f, q: vec2f, s: vec2f) -> vec2f {
    let along = s - q;
    let off = p - q;
    let gap = off - along * clamp(dot(off, along) / max(dot(along, along), 1e-6), 0.0, 1.0);
    let level = (q.y > p.y) != (s.y > p.y);
    let left = (along.x * off.y - along.y * off.x > 0.0) == (along.y > 0.0);
    return vec2f(dot(gap, gap), select(1.0, -1.0, level && left));
}

// Signed distance to a four-sided panel, whichever way round it is seen.
fn panel(p: vec2f, a: vec2f, b: vec2f, c: vec2f, d: vec2f) -> f32 {
    let e = side(p, a, b);
    let f = side(p, b, c);
    let g = side(p, c, d);
    let h = side(p, d, a);
    return e.y * f.y * g.y * h.y * sqrt(min(min(e.x, f.x), min(g.x, h.x)));
}

// Distance to a tapered limb, then the place along it and across it.
fn limb(p: vec2f, a: vec2f, b: vec2f, ra: f32, rb: f32) -> vec3f {
    let along = b - a;
    let t = clamp(dot(p - a, along) / max(dot(along, along), 1e-6), 0.0, 1.0);
    let gap = p - a - along * t;
    let r = mix(ra, rb, t);
    return vec3f(length(gap) - r, t, gap.y / r);
}

fn plumage(light: f32) -> vec3f {
    // Towards dusk only the dark shape is left against the sky.
    let sunlit = light * mix(0.25, 1.0, smoothstep(0.2, 0.9, skein.view.w));
    return mix(vec3f(0.06, 0.09, 0.16), vec3f(0.86, 0.91, 0.97), clamp(sunlit, 0.0, 1.0));
}

fn over(under: vec4f, tint: vec3f, cover: f32) -> vec4f {
    return under * (1.0 - cover) + vec4f(tint, 1.0) * cover;
}

fn spread(under: vec4f, p: vec2f, pixel: f32, scale: f32, a: vec4f, b: vec4f, c: vec4f, shade: vec2f) -> vec4f {
    let arm = panel(p, a.xy, a.zw, c.xy, b.zw);
    let hand = panel(p, a.zw, b.xy, c.zw, c.xy) - 0.012 * scale;
    // Flight feathers are darker than the arm.
    let blend = smoothstep(-0.05 * scale, 0.05 * scale, arm - hand);
    let light = mix(shade.x, 0.78 * shade.y, blend);
    // Half and half along the shared edge, so the wrist shows no seam.
    let cover = clamp(0.5 - arm / pixel, 0.0, 1.0) + clamp(0.5 - hand / pixel, 0.0, 1.0);
    return over(under, plumage(light), min(cover, 1.0));
}

@fragment
fn skein_fs(in: SkeinOut) -> @location(0) vec4f {
    let p = in.point;
    let pixel = max(fwidth(p.x), 1e-4);
    let scale = in.spine_d.z;
    var color = spread(vec4f(0.0), p, pixel, scale, in.far_a, in.far_b, in.far_c, in.shade.xy);

    var part = limb(p, in.spine_a.zw, in.spine_a.xy, 0.050 * scale, 0.014 * scale);
    var light = 0.05;
    let neck = limb(p, in.spine_a.zw, in.spine_b.xy, 0.048 * scale, 0.040 * scale);
    if neck.x < part.x {
        part = neck;
        light = 0.05 + 0.10 * smoothstep(0.0, 0.8, neck.z);
    }
    let root = limb(p, in.spine_b.xy, in.spine_b.zw, 0.040 * scale, 0.106 * scale);
    if root.x < part.x {
        part = root;
        light = mix(0.08, 0.40, root.y) + 0.16 * root.z;
    }
    let trunk = limb(p, in.spine_b.zw, in.spine_c.xy, 0.106 * scale, 0.110 * scale);
    if trunk.x < part.x {
        part = trunk;
        light = 0.38 + 0.20 * trunk.z;
    }
    let rear = limb(p, in.spine_c.xy, in.spine_c.zw, 0.110 * scale, 0.062 * scale);
    if rear.x < part.x {
        part = rear;
        light = mix(0.38, 0.72, rear.y) + 0.20 * rear.z;
    }
    let fan = limb(p, in.spine_c.zw, in.spine_d.xy, 0.060 * scale, 0.045 * scale);
    if fan.x < part.x {
        part = fan;
        light = mix(0.72, 0.10, smoothstep(0.1, 0.5, fan.y));
    }
    color = over(color, plumage(light), clamp(0.5 - part.x / pixel, 0.0, 1.0));
    color = spread(color, p, pixel, scale, in.near_a, in.near_b, in.near_c, in.shade.zw);
    return color * 0.94 * min(1.0, skein.view.w / 0.3); // Premultiplied, encoded Display P3.
}
