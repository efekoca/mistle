// Kiri, drawn from the model. One pose: the key light's shadow, then the picture itself.

// The sleeve over a hind foot: where the foot is under the hock and how far the sleeve is out, how the foot
// is turned, then up and how high the floor is, all as the hock sees them.
struct Cuff {
    foot: vec4f,
    turn: vec4f,
    up: vec4f,
}

struct Frame {
    clip: mat4x4f,
    view: mat4x4f,
    // World to the shadow map: x and y from its corner, z the depth.
    shadow: mat4x4f,
    // Toward the key, the rim, the sky and the bounce light, as the camera sees them.
    lights: array<vec4f, 4>,
    dome: vec4f,
    // In the world: up on screen, and toward the light that wraps around the wrist.
    up: vec4f,
    wrap: vec4f,
    // The round volumes of her body, that darken what lies between them.
    body: array<vec4f, 10>,
    // How black and how white her coat is, how much of the soles shows, and the picture's pixels per point.
    coat: vec4f,
    gaze: vec4f,
    // Curled up: how far, where the thighs' own pigment lies, the way into each thigh, and the tail over the flank.
    fold: vec4f,
    flank: vec4f,
    thighs: array<mat4x4f, 2>,
    tail: array<vec4f, 5>,
    // The tail and the forepaw over the tucked toes, and the tip of the tail against the forepaw: place and weight.
    plume: array<vec4f, 4>,
    fore: vec4f,
    tip: vec4f,
    // The water of the flake she caught: the middle of the wet patch and the bone of that paw, the way it runs
    // and how wet it is, its size and shade, then the bead's half axes and its shine.
    toe: vec4f,
    trail: vec4f,
    damp: vec4f,
    bead: vec4f,
    // The ball in her lap: toward the key light and how dark the shade on it is.
    ball: vec4f,
    cuffs: array<Cuff, 2>,
    // The colours of a hind leg: the flank, its light crest, the heel and the sock.
    dyes: array<vec4f, 4>,
    // The white of the flake as it melts, and the pad of the light around it.
    ice: vec4f,
}

// What stays the same in every pose. The first numbers say where its points begin, how many they are and where the
// shapes it can bend into begin.
struct Part {
    first: u32,
    count: u32,
    shapes: u32,
    kind: u32,
    // How rough it is, and how much of a metal.
    surface: vec4f,
    color: vec4f,
    emissive: vec4f,
    // The middle and the size of an eye, or the leg of a cuff and its length.
    socket: vec4f,
    // Where its pigment lies on the sheet: corner and size.
    map: vec4f,
    // The box that its points are measured in.
    low: vec4f,
    size: vec4f,
}

// One of the shapes that a part bends into, and how far.
struct Blend {
    shape: u32,
    weight: f32,
}

const MAPPED = 1u;
const LIT = 2u;
const SOFT = 4u;
const SLEEVE = 8u;
const CUFF = 16u;
const IRIS = 32u;
const INKED = 64u;
const BOOT = 128u;
const ICE = 256u;
const BALL = 512u;
const DYED = 1024u;
const WHITE = 2048u;

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var<storage, read> parts: array<Part>;
// Seven words for each point, and five for each point of a shape.
@group(0) @binding(2) var<storage, read> points: array<u32>;
@group(0) @binding(3) var<storage, read> shapes: array<u32>;
@group(0) @binding(4) var<storage, read> blends: array<Blend>;
// Three rows for each bone, and as many that turn its normals.
@group(0) @binding(5) var<storage, read> bones: array<vec4f>;
@group(0) @binding(6) var pigment: texture_2d<f32>;
@group(0) @binding(7) var smoothly: sampler;
@group(0) @binding(8) var shade: texture_depth_2d;
// The soft shadows on the floor: the middle of each, then its half width and depth and its strength.
@group(0) @binding(9) var<storage, read> pads: array<array<vec4f, 2>>;
// Where the blends of each part begin, and their number.
@group(0) @binding(10) var<storage, read> moves: array<vec2u>;
@group(0) @binding(11) var<storage, read> turns: array<vec4f>;
@group(0) @binding(12) var face: texture_2d<f32>;

const POINT = 7u;
const SHAPE = 5u;

struct Point {
    pos: vec3f,
    normal: vec3f,
    uv: vec2f,
    part: u32,
    bones: vec4u,
    weights: vec4f,
    ink: vec4f,
}

fn rest_at(index: u32, part: Part) -> vec3f {
    let xy = unpack2x16unorm(points[index * POINT]);
    let z = unpack2x16unorm(points[index * POINT + 1u]).x;
    return part.low.xyz + part.size.xyz * vec3f(xy, z);
}

fn point_at(index: u32) -> Point {
    let at = index * POINT;
    var p: Point;
    p.part = points[at + 1u] >> 16u;
    p.pos = rest_at(index, parts[p.part]);
    let e = unpack2x16snorm(points[at + 2u]);
    let z = 1.0 - abs(e.x) - abs(e.y);
    let fold = max(-z, 0.0);
    p.normal = normalize(vec3f(e.x + select(fold, -fold, e.x >= 0.0), e.y + select(fold, -fold, e.y >= 0.0), z));
    p.uv = unpack2x16unorm(points[at + 3u]);
    let b = points[at + 4u];
    p.bones = vec4u(b & 255u, (b >> 8u) & 255u, (b >> 16u) & 255u, b >> 24u);
    let w = points[at + 5u];
    let three = vec3f(vec3u(w & 1023u, (w >> 10u) & 1023u, (w >> 20u) & 1023u)) / 1023.0;
    p.weights = vec4f(three, max(0.0, 1.0 - three.x - three.y - three.z));
    p.ink = unpack4x8unorm(points[at + 6u]);
    return p;
}

// One surface from the heel to the toes, that rolls around them. A planted paw flattens it on the floor.
fn cuffed(rest: vec3f, length: f32, c: Cuff) -> vec3f {
    let width = 0.65 + 0.35 * smoothstep(0.12, 0.5, c.foot.w);
    var p = rest;
    p.z += (c.foot.z - length) * saturate((rest.z - 0.37) / (length - 0.37));
    let along = p.z;
    p.x *= width;
    p.y *= width;
    if rest.z > length {
        p.z = mix(c.foot.z, p.z, width);
    }
    let arm = p - c.foot.xyz;
    let turned = arm + 2.0 * cross(c.turn.xyz, cross(c.turn.xyz, arm) + c.turn.w * arm) + c.foot.xyz;
    p = mix(p, turned, smoothstep(0.28, 0.525, along));
    return p + c.up.xyz * max(0.0, c.up.w - dot(p, c.up.xyz));
}

const CUFF_COLUMNS = 57u;

// Its normals, from the grid around each vertex. Both ends close in one point.
fn cuff_normal(part: Part, j: u32) -> vec3f {
    let c = frame.cuffs[u32(part.socket.x)];
    let length = part.socket.y;
    let column = j % CUFF_COLUMNS;
    let row = j / CUFF_COLUMNS;
    let last = CUFF_COLUMNS - 1u;
    if row == 0u || row == last {
        let ring = part.first + select(last - 1u, 1u, row == 0u) * CUFF_COLUMNS;
        let quarter = last / 4u;
        let around = cuffed(rest_at(ring + (column + quarter) % last, part), length, c)
            - cuffed(rest_at(ring + (column + 3u * quarter) % last, part), length, c);
        let outward = cuffed(rest_at(ring + column % last, part), length, c)
            - cuffed(rest_at(ring + (column + 2u * quarter) % last, part), length, c);
        return cross(outward, around) * select(-1.0, 1.0, row == 0u);
    }
    let at = part.first + row * CUFF_COLUMNS;
    let before = at + select(column - 1u, last - 1u, column == 0u);
    let after = at + select(column + 1u, 1u, column == last);
    let across = cuffed(rest_at(after, part), length, c) - cuffed(rest_at(before, part), length, c);
    let along = cuffed(rest_at(at + column + CUFF_COLUMNS, part), length, c)
        - cuffed(rest_at(at + column - CUFF_COLUMNS, part), length, c);
    return cross(along, across);
}

struct Placed {
    local: vec3f,
    world: vec3f,
    normal: vec3f,
    ink: vec4f,
}

fn to_world(bone: u32, p: vec3f) -> vec3f {
    let at = vec4f(p, 1.0);
    return vec3f(dot(bones[3u * bone], at), dot(bones[3u * bone + 1u], at), dot(bones[3u * bone + 2u], at));
}

fn turned(bone: u32, n: vec3f) -> vec3f {
    return vec3f(dot(turns[3u * bone].xyz, n), dot(turns[3u * bone + 1u].xyz, n), dot(turns[3u * bone + 2u].xyz, n));
}

fn place(index: u32) -> Placed {
    let v = point_at(index);
    let part = parts[v.part];
    var out: Placed;
    out.local = v.pos;
    out.ink = v.ink;
    var n = v.normal;
    let own = moves[v.part];
    for (var i = 0u; i < own.y; i++) {
        let blend = blends[own.x + i];
        let at = (part.shapes + blend.shape * part.count + index - part.first) * SHAPE;
        let a = unpack2x16float(shapes[at]);
        let b = unpack2x16float(shapes[at + 1u]);
        let c = unpack2x16float(shapes[at + 2u]);
        let d = unpack2x16float(shapes[at + 3u]);
        out.local += blend.weight * vec3f(a, b.x);
        n += blend.weight * vec3f(c, d.x);
        out.ink += blend.weight * vec4f(b.y, d.y, unpack2x16float(shapes[at + 4u]).x, 0.0);
    }
    if (part.kind & CUFF) != 0u {
        out.local = cuffed(out.local, part.socket.y, frame.cuffs[u32(part.socket.x)]);
        n = cuff_normal(part, index - part.first);
    }
    for (var i = 0u; i < 4u; i++) {
        if v.weights[i] > 0.0 {
            out.world += v.weights[i] * to_world(v.bones[i], out.local);
            out.normal += v.weights[i] * turned(v.bones[i], n);
        }
    }
    out.normal = normalize(out.normal);
    return out;
}

@vertex
fn shade_vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let at = frame.shadow * vec4f(place(index).world, 1.0);
    return vec4f(2.0 * at.xy - 1.0, at.z, 1.0);
}

struct Fur {
    @builtin(position) pos: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    @location(3) ink: vec3f,
    // On a cuff: its place on the bare paw.
    @location(4) sole: vec3f,
    @location(5) @interpolate(flat) part: u32,
    // Read here and not per pixel: an old Mesa has nothing for the pixels beside a triangle, and the sheet blurs there.
    @location(6) @interpolate(flat) map: vec4f,
}

@vertex
fn kiri_vs(@builtin(vertex_index) index: u32) -> Fur {
    let v = point_at(index);
    let part = parts[v.part];
    let at = place(index);
    var out: Fur;
    out.world = at.world;
    out.normal = (frame.view * vec4f(at.normal, 0.0)).xyz;
    out.uv = v.uv;
    if (part.kind & IRIS) != 0u {
        // The moving lid clips the iris instead of squeezing the glint flat.
        let gaze = select(frame.gaze.xy, frame.gaze.zw, part.socket.x > 0.0);
        out.uv = mix(v.uv, 0.5 + 0.5 * (at.local.xy - part.socket.xy) / part.socket.zw, 0.48) - gaze;
    }
    if (part.kind & DYED) != 0u {
        let rest = 1.0 - at.ink.x - at.ink.y - at.ink.z;
        out.ink = at.ink.x * frame.dyes[0].rgb + at.ink.y * frame.dyes[1].rgb + at.ink.z * frame.dyes[2].rgb + rest * frame.dyes[3].rgb;
    } else if (part.kind & INKED) != 0u {
        out.ink = mix(decode(at.ink.rgb), part.color.rgb, at.ink.a);
    } else if (part.kind & BALL) != 0u {
        out.ink = at.normal;
    }
    out.sole = v.pos - vec3f(0.0, 0.0, part.socket.y);
    out.part = v.part;
    out.map = part.map;
    out.pos = frame.clip * vec4f(at.world, 1.0);
    return out;
}

const PI = 3.141592653589793;
const KEY = vec3f(1.0, 0.8962693533742664, 0.7156935005005721) * 2.14;
const RIM = vec3f(1.0, 0.8307698768024872, 0.5840784178911641) * 3.18;
const SKY = vec3f(0.47932018067644465, 0.7230551289161951, 1.0) * 0.75;
const BOUNCE = vec3f(1.0, 0.9301108583754237, 0.8631572134541023) * 0.92;
const ABOVE = vec3f(1.0, 0.955973353249286, 1.0) * 1.47;
const BELOW = vec3f(0.7681511472475801, 0.8796223968851662, 1.0) * 1.47;
const SHADE_SIZE = 1536.0;

// How much of the key light arrives: three by three taps, spread between their neighbours.
fn lit(world: vec3f, normal: vec3f) -> f32 {
    let at = (frame.shadow * vec4f(world + 0.014 * normal, 1.0)).xyz;
    let depth = at.z - 0.00024;
    if any(at.xy < vec2f(0.0)) || any(at.xy > vec2f(1.0)) || depth > 1.0 {
        return 1.0;
    }
    let p = vec2f(at.x, 1.0 - at.y) * SHADE_SIZE - 0.5;
    let f = fract(p);
    let corner = vec2i(floor(p)) - 1;
    let across = vec4f(1.0 - f.x, 1.0, 1.0, f.x);
    let down = vec4f(1.0 - f.y, 1.0, 1.0, f.y);
    var sum = 0.0;
    for (var j = 0; j < 4; j++) {
        for (var i = 0; i < 4; i++) {
            let tap = clamp(corner + vec2i(i, j), vec2i(0), vec2i(i32(SHADE_SIZE) - 1));
            sum += across[i] * down[j] * step(depth, textureLoad(shade, tap, 0));
        }
    }
    return sum / 9.0;
}

fn reflection(color: vec3f, alpha: f32, l: vec3f, n: vec3f) -> vec3f {
    let h = normalize(l + vec3f(0.0, 0.0, 1.0));
    let nl = saturate(dot(n, l));
    let nv = saturate(n.z);
    let nh = saturate(dot(n, h));
    let vh = saturate(h.z);
    let fresnel = exp2((-5.55473 * vh - 6.98316) * vh);
    let a2 = alpha * alpha;
    let v = 0.5 / max(nl * sqrt(a2 + (1.0 - a2) * nv * nv) + nv * sqrt(a2 + (1.0 - a2) * nl * nl), 1e-6);
    let d = nh * nh * (a2 - 1.0) + 1.0;
    return (color * (1.0 - fresnel) + fresnel) * (v * a2 / (PI * d * d));
}

// How far into the bare pads of a paw: 1 at their rim.
fn beans(sole: vec3f) -> f32 {
    let p = vec2f(abs(sole.x), sole.z);
    let pad = min(length((p - vec2f(0.033, -0.063)) / vec2f(0.054, 0.059)),
        length((p - vec2f(0.0, -0.022)) / vec2f(0.066, 0.061)));
    let inner = length((p - vec2f(0.036, 0.123)) / vec2f(0.027, 0.046));
    let outer = length((p - vec2f(0.1, 0.075)) / vec2f(0.025, 0.041));
    return min(pad, min(inner, outer));
}

fn decode(c: vec3f) -> vec3f {
    return select(pow((c + 0.055) / 1.055, vec3f(2.4)), c / 12.92, c <= vec3f(0.04045));
}

// The light is worked out in sRGB. The agent draws in Display P3.
fn encode(light: vec3f) -> vec3f {
    let s = saturate(light);
    let c = vec3f(
        0.82246197 * s.r + 0.17753803 * s.g,
        0.0331942 * s.r + 0.9668058 * s.g,
        0.01708263 * s.r + 0.07239744 * s.g + 0.91051993 * s.b,
    );
    return select(1.055 * pow(c, vec3f(1.0 / 2.4)) - 0.055, 12.92 * c, c <= vec3f(0.0031308));
}

fn sheet(map: vec4f, uv: vec2f) -> vec3f {
    return textureSample(pigment, smoothly, map.xy + map.zw * saturate(uv)).rgb;
}

// How far a point is from the line between two joints.
fn to_link(p: vec3f, a: vec3f, b: vec3f) -> f32 {
    let link = b - a;
    return length(p - a - link * saturate(dot(p - a, link) / dot(link, link)));
}

fn glow(in: Fur, part: Part, n: vec3f, bend: vec3f, base: vec3f) -> vec3f {
    let roughness = min(max(part.surface.x, 0.0525) + max(bend.x, max(bend.y, bend.z)), 1.0);
    let alpha = roughness * roughness;
    let diffuse = base * (1.0 - part.surface.y);
    let specular = mix(vec3f(0.04), base, part.surface.y);
    let world_n = normalize((vec4f(n, 0.0) * frame.view).xyz);
    var suns = array<vec3f, 4>(KEY, RIM, SKY, BOUNCE);
    suns[0] *= lit(in.world, world_n);
    var light = vec3f(0.0);
    for (var i = 0; i < 4; i++) {
        let l = frame.lights[i].xyz;
        light += saturate(dot(n, l)) * suns[i] * (reflection(specular, alpha, l, n) + diffuse / PI);
    }
    let sky = mix(BELOW, ABOVE, 0.5 * dot(n, frame.dome.xyz) + 0.5);
    light += sky * diffuse / PI;
    light += part.emissive.rgb;
    if (part.kind & SOFT) == 0u {
        return light;
    }

    // The bodies nearby shut out the light, and so does the ground.
    var hidden = 0.0;
    for (var i = 0; i < 10; i++) {
        let d = frame.body[i].xyz - in.world;
        let far = length(d) + 0.001;
        let size = frame.body[i].w / far;
        hidden += max(0.0, dot(world_n, d) / far) * min(1.0, size * size);
    }
    light *= mix(0.47, 1.0, exp(-0.63 * hidden)) * mix(0.71, 1.0, smoothstep(0.0, 0.205, in.world.y));
    // A little bounce on the pale muzzle keeps the lower lip readable when the head tucks into the chest.
    let bib = smoothstep(0.53, 0.79, base.b) * smoothstep(0.55, 0.83, base.r);
    let top = smoothstep(-0.49, -0.29, in.world.y - frame.body[5].y);
    light += vec3f(0.31, 0.269, 0.188) * bib * top * (1.0 - frame.coat.y) * max(0.0, 1.0 - 0.64 * light.g);
    let velvet = pow(saturate(1.0 - abs(n.z)), 3.0);
    let edge = mix(vec3f(0.19, 0.151, 0.105), vec3f(0.134, 0.206, 0.325), frame.coat.x);
    let above = max(0.0, dot(world_n, frame.up.xyz));
    light += edge * velvet * (0.43 + 0.57 * above);
    if (part.kind & SLEEVE) != 0u {
        // Under the chin, soften the key shadow across the wrist and the pads.
        let gap = length((frame.body[5].xyz - in.world) * vec3f(0.81, 0.754, 0.8));
        let cover = 1.0 - smoothstep(0.51, 0.821, gap);
        let wrap = max(0.0, dot(world_n, frame.wrap.xyz));
        let bounce = (0.472 + 0.876 * wrap + 0.45 * smoothstep(0.40, 0.581, gap))
            * mix(0.71, 1.0, smoothstep(0.0, 0.092, in.world.y));
        light = mix(light, base * vec3f(0.468, 0.475, 0.487) * bounce, cover * 0.991);
    }
    if frame.coat.y > 0.0 {
        // Keep snowy fur below clipping.
        let a = light * vec3f(0.884, 0.924, 0.98);
        let d = max(vec3f(0.0), a - 0.62);
        light = min(a, vec3f(0.62)) + 0.378 * d / (d + 0.378);
    }
    light += frame.coat.x * vec3f(0.022, 0.028, 0.045) * (0.08 + 0.92 * above);
    if (part.kind & BOOT) != 0u && frame.fore.w > 0.0 {
        var gap = 1.0;
        for (var i = 0; i < 3; i++) {
            gap = min(gap, to_link(in.world, frame.plume[i].xyz, frame.plume[i + 1].xyz));
        }
        let cover = 1.0 - smoothstep(0.27, 0.73, gap);
        let close = 1.0 - smoothstep(0.24, 0.68, distance(frame.fore.xyz, in.world));
        light *= 1.0 - frame.fore.w * (0.12 + 0.44 * cover + 0.23 * close) * vec3f(1.0, 0.95, 0.85);
    }
    if (part.kind & SLEEVE) != 0u && frame.tip.w > 0.0 {
        let toward = frame.tip.xyz - in.world;
        let far = length(toward);
        let facing = max(0.0, dot(world_n, toward) / max(far, 0.001));
        let soft = 1.0 - smoothstep(0.12, 0.42, far);
        light *= 1.0 - frame.tip.w * soft * (0.24 + 0.48 * facing) * vec3f(1.0, 0.93, 0.8);
    }
    return light;
}

// The bevels of the flake, in hard light.
fn ice(n: vec3f, base: vec3f) -> vec3f {
    let suns = array<vec3f, 4>(KEY, RIM, SKY, BOUNCE);
    var light = mix(BELOW, ABOVE, 0.5 * dot(n, frame.dome.xyz) + 0.5) * base / PI;
    for (var i = 0; i < 4; i++) {
        let l = frame.lights[i].xyz;
        let h = normalize(l + vec3f(0.0, 0.0, 1.0));
        let fresnel = exp2((-5.55473 * h.z - 6.98316) * h.z);
        let glint = (vec3f(0.09758735, 0.12477182, 0.18116424) * (1.0 - fresnel) + fresnel)
            * 0.25 * 13.0 * pow(saturate(dot(n, h)), 24.0) / PI;
        light += saturate(dot(n, l)) * suns[i] * (glint + base / PI);
    }
    return light;
}

@fragment
fn kiri_fs(in: Fur) -> @location(0) vec4f {
    let part = parts[in.part];
    let n = normalize(in.normal);
    let bend = max(abs(dpdx(n)), abs(dpdy(n)));
    let texel = sheet(in.map, in.uv);
    let d = beans(in.sole);
    let feather = max(0.053, fwidth(d));
    var base = part.color.rgb;
    if (part.kind & MAPPED) != 0u {
        base *= texel;
    }
    if (part.kind & INKED) != 0u {
        base = in.ink;
    }
    if (part.kind & DYED) != 0u {
        base *= in.ink;
    }
    if (part.kind & WHITE) != 0u {
        base = frame.ice.rgb;
    }
    if (part.kind & CUFF) != 0u && frame.coat.z > 0.0 && in.sole.y < -0.04 {
        let pink = mix(vec3f(0.98, 0.37, 0.39), vec3f(0.8, 0.142, 0.2), smoothstep(0.22, 1.0, d))
            * mix(1.0, 0.54, frame.coat.x);
        base = mix(base, pink, frame.coat.z * (1.0 - smoothstep(1.0 - feather, 1.0 + feather, d)));
    }
    if (part.kind & ICE) != 0u {
        return vec4f(encode(ice(n, base) + part.emissive.rgb), 1.0);
    }
    if (part.kind & LIT) == 0u {
        return vec4f(encode(base), 1.0);
    }
    return vec4f(encode(glow(in, part, n, bend, base)), 1.0);
}

// The face has pigment of its own, whose smaller copies go down to the last.
@fragment
fn face_fs(in: Fur) -> @location(0) vec4f {
    let part = parts[in.part];
    let n = normalize(in.normal);
    let bend = max(abs(dpdx(n)), abs(dpdy(n)));
    let base = part.color.rgb * textureSample(face, smoothly, in.uv).rgb;
    return vec4f(encode(glow(in, part, n, bend, base)), 1.0);
}

fn arc(y: f32, x: f32) -> f32 {
    return atan2(y, x) / (2.0 * PI);
}

// The back. Curled up, it takes the thighs' pigment where they lie under it, and the tail shades it.
@fragment
fn pelt_fs(in: Fur) -> @location(0) vec4f {
    let part = parts[in.part];
    let n = normalize(in.normal);
    let bend = max(abs(dpdx(n)), abs(dpdy(n)));
    var base = part.color.rgb * sheet(in.map, in.uv);
    let fold = frame.fold.x;
    if fold > 0.0 {
        let a = 2.0 * abs(in.uv.x - 0.5);
        let t = in.uv.y;
        let back = 1.0 - smoothstep(0.394, 0.547, t);
        let spine = sheet(in.map, vec2f(0.5 + (in.uv.x - 0.5) * (1.0 + 0.42 * back * fold), t));
        base = mix(base, spine, back * (1.0 - smoothstep(0.48, 0.59, a)));
        let hip = smoothstep(0.279, 0.361, a) * (1.0 - smoothstep(0.681, 0.82, a)) * back * smoothstep(0.024, 0.146, t);
        var at = vec2f(0.5 - clamp(0.588 - 0.923 * t, 0.0, 0.499), clamp(0.563 + 1.57 * (0.53 - a) + 0.188 * (t - 0.18), 0.04, 0.98));
        var cover = fold * hip;
        if fold < 1.0 {
            let side = select(1, 0, in.uv.x < 0.5);
            var p = (frame.thighs[side] * vec4f(in.world, 1.0)).xyz / vec3f(0.32, 0.52, 0.517);
            p.z += 0.037 * p.y / 0.517;
            let radius = length(p);
            let leg = vec2f(0.5 - arc(max(abs(p.x), 0.00001), p.z), 0.5 + 0.5 * p.y / max(radius, 0.001));
            let same = 1.0 - smoothstep(0.50, 0.95, fold);
            let near = (1.0 - smoothstep(1.05, 1.42, radius)) * smoothstep(0.16, 0.31, a);
            at = mix(at, leg, same);
            cover = mix(cover, max(hip, near), smoothstep(0.0, 0.21, fold) * same);
        }
        base = mix(base, sheet(frame.flank, at), cover);
        base = mix(base, sheet(frame.flank, vec2f(0.5, 0.578)), fold * (1.0 - smoothstep(0.0, 0.155, t)));
    }
    var light = glow(in, part, n, bend, base);
    if fold > 0.0 {
        var nearest = 1.0;
        for (var i = 0; i < 4; i++) {
            nearest = min(nearest, to_link(in.world, frame.tail[i].xyz, frame.tail[i + 1].xyz));
        }
        let under = 1.0 - smoothstep(0.018, 0.145, nearest * nearest);
        light *= 1.0 - fold * 0.35 * under * smoothstep(0.03, 0.31, distance(in.world, frame.tail[0].xyz));
    }
    return vec4f(encode(light), 1.0);
}

struct Pad {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
    @location(1) @interpolate(flat) opacity: f32,
}

@vertex
fn pad_vs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> Pad {
    let corner = vec2f(f32(v & 1u), f32(v >> 1u));
    let side = (2.0 * corner - 1.0) * pads[i][1].xy;
    var out: Pad;
    out.uv = corner;
    out.opacity = pads[i][1].z;
    out.pos = frame.clip * vec4f(pads[i][0].xyz + vec3f(side.x, 0.0, side.y), 1.0);
    return out;
}

// A disc of soft shadow seen from just above the floor. The rig blurs it as much as its height on screen.
@fragment
fn pad_fs(in: Pad) -> @location(0) vec4f {
    let texel = 64.0 * frame.coat.w * max(length(dpdx(in.uv)), length(dpdy(in.uv)));
    let own = 409.6;
    let wide = own + 0.22 * texel * texel;
    let d = min(abs(128.0 * (in.uv - 0.5)), vec2f(64.0 - 0.5 * texel));
    let a = in.opacity * own / wide * exp(-dot(d, d) / (2.0 * wide));
    return vec4f(0.0, 0.0, 0.0, a);
}

// The light that the flake scatters around itself. Its pad holds its size on screen and its strength.
@vertex
fn bloom_vs(@builtin(vertex_index) v: u32) -> Pad {
    let i = u32(frame.ice.w);
    let corner = vec2f(f32(v & 1u), f32(v >> 1u));
    let side = (2.0 * corner - 1.0) * pads[i][1].xy;
    var out: Pad;
    out.uv = corner;
    out.opacity = pads[i][1].z;
    out.pos = frame.clip * vec4f(pads[i][0].xyz + (vec4f(side, 0.0, 0.0) * frame.view).xyz, 1.0);
    return out;
}

@fragment
fn bloom_fs(in: Pad) -> @location(0) vec4f {
    let r = 2.0 * length(in.uv - 0.5);
    let a = in.opacity * 0.5686 * exp(-6.0 * r * r) * (1.0 - smoothstep(0.8, 1.0, r));
    return vec4f(vec3f(0.08627451, 0.54901961, 0.93333333) * a, a);
}

struct Wet {
    @builtin(position) pos: vec4f,
    @location(0) at: vec3f,
    @location(1) normal: vec3f,
}

@vertex
fn damp_vs(@builtin(vertex_index) index: u32) -> Wet {
    let p = point_at(index).pos;
    var out: Wet;
    out.at = p - frame.toe.xyz;
    out.pos = frame.clip * vec4f(to_world(u32(frame.toe.w), p), 1.0);
    return out;
}

// First the fur under the ice darkens. Then it stays wet from the first touch to the bead.
@fragment
fn damp_fs(in: Wet) -> @location(0) vec4f {
    let trail = frame.trail.xyz;
    let shadow = frame.damp.y * (1.0 - smoothstep(0.014, 0.103, length(in.at)));
    let t = saturate(dot(in.at, trail) / max(dot(trail, trail), 0.000001));
    let p = (in.at - t * trail) / frame.damp.x;
    let r = length(p * vec3f(1.18, 0.97, 0.92));
    let across = in.at.x + 0.16 * in.at.z * p.x;
    let band = fwidth(across);
    if r >= 1.0 && shadow <= 0.0 {
        discard;
    }
    var hair = sin(636.0 * across + 1.75 * sin(179.0 * across)) * sin(321.0 * across + 17.0 * in.at.z);
    hair *= 1.0 - smoothstep(0.0009, 0.0038, band);
    let stain = 1.0 - smoothstep(0.09, 0.97, r + 0.106 * hair);
    let wet = frame.trail.w * stain * (0.83 + 0.15 * t + 0.13 * hair);
    let a = shadow + wet * (1.0 - shadow);
    return vec4f(encode(vec3f(0.009, 0.022, 0.049)) * a, a);
}

// The contact line of the bead bends down around the toe as it spreads.
@vertex
fn bead_vs(@builtin(vertex_index) index: u32) -> Wet {
    let v = point_at(index);
    let radii = frame.bead.xyz;
    var p = v.pos;
    let d = p.xz * radii.xz;
    let slope = vec2f(4.7, 3.1) * d;
    p.y -= 0.5 * dot(d, slope) / radii.y;
    var n = v.normal;
    n += vec3f(slope.x * n.y * radii.x / radii.y, 0.0, slope.y * n.y * radii.z / radii.y);
    var out: Wet;
    out.at = v.pos;
    out.normal = (frame.view * vec4f(turned(v.bones.x, n), 0.0)).xyz;
    out.pos = frame.clip * vec4f(to_world(v.bones.x, p), 1.0);
    return out;
}

@fragment
fn bead_fs(in: Wet) -> @location(0) vec4f {
    let n = normalize(in.normal);
    let r = reflect(vec3f(0.0, 0.0, -1.0), n);
    let up = vec3f(frame.view[0].y, frame.view[1].y, frame.view[2].y);
    let sky = smoothstep(-0.16, 0.48, dot(r, up));
    let edge = pow(1.0 - max(0.0, n.z), 2.0);
    let key = (frame.view * vec4f(normalize(vec3f(-0.71, 1.0, 0.22)), 0.0)).xyz;
    // A sharp glint could cross a whole pixel in one frame, so spread it.
    let dx = dpdx(n);
    let dy = dpdy(n);
    let width = 0.064 + min(0.34, 0.5 * (dot(dx, dx) + dot(dy, dy)));
    let glint = smoothstep(1.0 - width, 1.0, dot(key, r)) * 0.064 / width;
    var water = mix(vec3f(0.86, 0.88, 0.89), vec3f(0.12, 0.24, 0.355), sky);
    water = mix(mix(water, vec3f(0.82, 0.94, 1.0), edge), vec3f(1.0), glint);
    let a = min(0.85, 0.16 + 0.23 * sky + 0.27 * edge + 0.74 * glint) * frame.bead.w * smoothstep(0.0, 0.32, in.at.y);
    return vec4f(encode(water) * a, a);
}

// On the ball itself, which the agent draws: the shade of the paws and the chin.
@fragment
fn lap_fs(in: Fur) -> @location(0) vec4f {
    let n = normalize(in.normal);
    let facing = smoothstep(0.02, 0.5, dot(normalize(in.ink), frame.ball.xyz));
    let limb = smoothstep(0.02, 0.3, n.z);
    let a = frame.ball.w * (1.0 - lit(in.world, normalize(in.ink))) * facing * limb;
    return vec4f(vec3f(0.11372549, 0.18823529, 0.31372549) * a, a);
}
