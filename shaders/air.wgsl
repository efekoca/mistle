// The slow life of each scene at any hour: valley mist, high cloud, stars, glints on open
// water, chimneys and, while it is light, a far skein of geese. Positions follow cozy.wgsl.
const MIST = 0u;
const CLOUD = 1u;
const GLEAM = 2u;
const PLUME = 3u;
const GOOSE = 4u;
const STAR = 5u;

// The first slot of each kind above, then the end of the stars.
const AIR_SLOTS = array(0u, 3u, 8u, 40u, 45u, 54u, 126u);

// A lap of the slow clock lasts a quarter of an hour in calm air.
const LAP = 900.0;

// Just above the painted ridges of the Fjord, Alpine Village, Pine Valley and Lantern Bridge,
// at 33 even steps across the 16:9 and the 21:9 drawings.
const RIDGES = array(
    vec4f(740, 680, 760, 670), vec4f(710, 730, 720, 560), vec4f(640, 670, 690, 490),
    vec4f(640, 670, 640, 510), vec4f(680, 680, 600, 640), vec4f(800, 770, 600, 690),
    vec4f(820, 790, 660, 740), vec4f(850, 810, 750, 790), vec4f(860, 880, 740, 830),
    vec4f(910, 890, 770, 810), vec4f(930, 900, 840, 810), vec4f(950, 800, 860, 880),
    vec4f(970, 770, 900, 900), vec4f(920, 760, 950, 920), vec4f(890, 760, 970, 960),
    vec4f(880, 790, 990, 960), vec4f(840, 740, 990, 920), vec4f(770, 640, 910, 890),
    vec4f(720, 580, 890, 890), vec4f(700, 570, 820, 800), vec4f(560, 530, 650, 740),
    vec4f(460, 530, 550, 660), vec4f(370, 560, 490, 570), vec4f(410, 680, 490, 450),
    vec4f(610, 680, 610, 400), vec4f(580, 680, 710, 440), vec4f(610, 680, 710, 550),
    vec4f(650, 710, 680, 690), vec4f(640, 800, 680, 730), vec4f(640, 750, 740, 680),
    vec4f(620, 730, 740, 610), vec4f(560, 730, 740, 610), vec4f(560, 770, 740, 680),
);
const WIDE_RIDGES = array(
    vec4f(600, 670, 730, 650), vec4f(600, 670, 740, 550), vec4f(610, 760, 770, 520),
    vec4f(710, 740, 750, 610), vec4f(670, 710, 690, 600), vec4f(640, 710, 620, 500),
    vec4f(670, 770, 620, 500), vec4f(780, 780, 700, 620), vec4f(830, 850, 750, 720),
    vec4f(860, 860, 780, 760), vec4f(880, 840, 850, 820), vec4f(940, 810, 890, 810),
    vec4f(940, 790, 930, 850), vec4f(950, 720, 960, 900), vec4f(910, 720, 1010, 930),
    vec4f(880, 720, 960, 960), vec4f(870, 680, 960, 950), vec4f(870, 620, 990, 900),
    vec4f(790, 570, 930, 840), vec4f(720, 520, 900, 740), vec4f(620, 520, 690, 650),
    vec4f(460, 560, 530, 490), vec4f(380, 680, 500, 400), vec4f(440, 740, 570, 480),
    vec4f(580, 720, 720, 610), vec4f(580, 720, 690, 720), vec4f(650, 720, 690, 630),
    vec4f(600, 760, 710, 610), vec4f(600, 760, 740, 670), vec4f(560, 660, 730, 600),
    vec4f(580, 660, 710, 550), vec4f(600, 730, 730, 560), vec4f(610, 770, 810, 640),
);

fn skyline(x: f32) -> f32 {
    let step = clamp(x / aurora.size.x, 0.0, 0.9999) * 32.0;
    let i = u32(step);
    let wide = aurora.size.x == 5120.0;
    let ridges = mix(select(RIDGES[i], WIDE_RIDGES[i], wide),
                     select(RIDGES[i + 1u], WIDE_RIDGES[i + 1u], wide), fract(step));
    return ridges[u32(aurora.motion.z)];
}

// Value noise that repeats after `period` cells sideways, so a lap closes without a jump.
fn cell(x: f32, y: f32, period: f32) -> f32 {
    let column = x - period * floor(x / period);
    return f32(pcg(u32(column) + 4096u * u32(y + 16.0))) / 4294967295.0;
}

fn drift_noise(p: vec2f, period: f32) -> f32 {
    let i = floor(p);
    let f = p - i;
    let s = f * f * (3.0 - 2.0 * f);
    return mix(mix(cell(i.x, i.y, period), cell(i.x + 1.0, i.y, period), s.x),
               mix(cell(i.x, i.y + 1.0, period), cell(i.x + 1.0, i.y + 1.0, period), s.x), s.y);
}

// Centre and radii of the bank of mist below the far ridges.
fn mist_bank(wide: bool) -> vec4f {
    switch u32(aurora.motion.z) {
        case 0u: { return vec4f(select(1720.0, 2290.0, wide), 1196, 640, 44); }
        case 1u: { return vec4f(select(1600.0, 2130.0, wide), 1090, 1080, 105); }
        case 2u: { return vec4f(select(1960.0, 2560.0, wide), 1318, 820, 46); }
        default: { return vec4f(select(1800.0, 2440.0, wide), 1120, 980, 120); }
    }
}

// Open water: top and bottom rows, then the left and right shore of each.
struct Water {
    rows: vec2f,
    top: vec2f,
    bottom: vec2f,
}

fn open_water(wide: bool) -> Water {
    switch u32(aurora.motion.z) {
        case 0u: {
            let x = select(0.0, 570.0, wide);
            return Water(vec2f(1262, 1724), x + vec2f(1330, 2240), x + vec2f(1200, 2440));
        }
        case 2u: {
            let x = select(vec2f(1720, 2790), vec2f(2190, 3560), wide);
            return Water(vec2f(1372, 1712), x, x + vec2f(130, -330));
        }
        case 3u: {
            let x = select(0.0, 640.0, wide);
            return Water(vec2f(1545, 1742), x + vec2f(1590, 1980), x + vec2f(1600, 1840));
        }
        default: { return Water(); }
    }
}

// Mouth of a flue and the scale of its house. The hero chimneys are in cozy.wgsl.
fn chimney(i: u32, wide: bool) -> vec3f {
    var foot: vec3f;
    if aurora.motion.z == 0.0 && i == 0u {
        return vec3f(select(895.0, 1387.0, wide), 1164, 0.55);
    }
    if aurora.motion.z != 1.0 {
        return vec3f();
    }
    switch i {
        case 0u: { foot = select(vec3f(1641, 1393, 0.61), vec3f(2086, 1394, 0.65), wide); }
        case 1u: { foot = select(vec3f(1918, 1357, 0.51), vec3f(2324, 1350, 0.48), wide); }
        case 2u: { foot = select(vec3f(2055, 1332, 0.37), vec3f(2612, 1327, 0.40), wide); }
        case 3u: {
            // This gable faces the other way.
            foot = select(vec3f(828, 1449, 0.76), vec3f(1184, 1458, 0.78), wide);
            return vec3f(foot.xy + vec2f(-115, -241) * foot.z, foot.z);
        }
        default: {
            if !wide {
                return vec3f();
            }
            foot = vec3f(986, 1348, 0.51);
        }
    }
    return vec3f(foot.xy + vec2f(87, -235) * foot.z, foot.z);
}

fn moon(wide: bool) -> vec3f {
    switch u32(aurora.motion.z) {
        case 0u: { return vec3f(select(640.0, 1132.0, wide), 524, 90); }
        case 1u: { return vec3f(select(1036.0, 1426.0, wide), select(736.0, 759.0, wide), 200); }
        case 2u: { return vec3f(select(700.0, 1038.0, wide), select(384.0, 361.0, wide), 150); }
        default: { return vec3f(select(840.0, 1321.0, wide), 356, 150); }
    }
}

struct AirOut {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) point: vec2f,
    @location(2) @interpolate(flat) kind: u32,
    @location(3) @interpolate(flat) light: f32,
    @location(4) @interpolate(flat) shape: vec3f, // Half size, then a seed or a wing beat.
}

@vertex
fn air_vs(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> AirOut {
    let wide = aurora.size.x == 5120.0;
    let daylight = aurora.air.x;
    let lap = aurora.air.z;
    let phase = curtain_phase();
    let motion = curtain_motion();
    let corner = 2.0 * vec2f(f32(v % 2u), f32(v / 2u)) - 1.0;
    var kind = MIST;
    for (var k = 1u; k <= STAR; k += 1u) {
        kind += u32(i >= AIR_SLOTS[k]);
    }
    let n = i - AIR_SLOTS[kind];
    var seed = 977u * u32(aurora.motion.z) + 31u * i + 5u;
    let r = vec4f(rand(&seed), rand(&seed), rand(&seed), rand(&seed));

    var centre: vec2f;
    var size: vec2f;
    var lean = 0.0;
    var light = 0.0;
    var extra = r.x;
    switch kind {
        case MIST: {
            let bank = mist_bank(wide);
            let layer = f32(n) - 1.0;
            centre = bank.xy + layer * vec2f(0.24, 0.42) * bank.zw;
            size = bank.zw * vec2f(select(1.0, 1.2, wide), 1.0);
            extra = f32(n);
            light = mix(0.20, 0.26, daylight) * (0.8 + 0.2 * motion);
        }
        case CLOUD: {
            // Whole crossings per lap, so every cloud is back at its start when the lap closes.
            size = vec2f(560.0 + 380.0 * r.y, 52.0 + 40.0 * r.z);
            let crossing = fract((f32(n) + 0.5 * r.x) / 5.0 + lap * f32(2u + n % 2u));
            centre = vec2f(mix(-size.x, aurora.size.x + size.x, crossing), 120.0 + 400.0 * fract(0.618 * f32(n) + 0.25 * r.w));
            lean = select(-0.085, -0.012, aurora.motion.z == 3.0);
            extra = f32(n) + r.x;
            light = mix(0.20, 0.50, daylight) * (0.75 + 0.25 * r.w);
        }
        case GLEAM: {
            let water = open_water(wide);
            if water.rows.y > 0.0 {
                let river = aurora.motion.z == 3.0;
                // The river carries its glints downstream. On the lakes they rise and fade in place.
                let life = fract(r.w + phase / TAU * select(f32(2u + n % 2u), 1.0, river));
                let row = select((f32(n) + r.x) / 32.0, life, river);
                let depth = row * row * 0.45 + row * 0.55;
                let shore = mix(water.top, water.bottom, depth);
                let sway = (0.5 + 0.5 * motion) * vec2f(16.0 * sin(phase + 6.0 * r.z), 2.0 * sin(2.0 * phase + 6.0 * r.x));
                // Most of the light gathers in a column under the brightest part of the sky.
                let across = 0.5 + (r.y - 0.5) * select(0.30 + 0.70 * r.x * r.x, 1.0, river);
                size = vec2f((14.0 + 46.0 * r.z * r.z) * (0.45 + 0.95 * depth), 12);
                centre = vec2f(mix(shore.x, shore.y, across), mix(water.rows.x, water.rows.y, depth)) + sway;
                let glint = 4.0 * life * (1.0 - life);
                light = mix(0.42, 0.72, daylight) * select(glint * glint, min(1.0, 2.2 * glint), river) * (0.8 + 0.2 * motion);
            }
        }
        case PLUME: {
            let mouth = chimney(n, wide);
            size = vec2f(100, 84) * mouth.z * 1.25;
            centre = mouth.xy + vec2f(0.5, -1.0) * size;
            extra = 1.7 * f32(n);
            light = f32(mouth.z > 0.0) * (1.0 + 0.5 * daylight);
        }
        case GOOSE: {
            // A loose V crosses in about a minute, then the sky stays empty for four.
            let flight = fract(3.0 * lap + 0.31 * aurora.motion.z);
            let rank = f32((n + 1u) / 2u);
            let side = select(-1.0, 0.8, n % 2u == 1u);
            let lead = mix(-300.0, aurora.size.x + 500.0, flight / 0.2);
            let bob = vec2f(6.0 * sin(phase + 2.1 * f32(n)), 4.0 * sin(2.0 * phase + 1.7 * f32(n)));
            centre = vec2f(lead - 48.0 * rank - 16.0 * r.x, 330.0 - 0.03 * lead + side * 21.0 * rank + 9.0 * r.y) + bob;
            size = vec2f(20.0, 14.0);
            // Beat for a while, then glide.
            let effort = smoothstep(-0.6, 0.0, sin(2.0 * phase - 0.4 * rank));
            extra = mix(0.30, sin(26.0 * phase - 0.9 * rank + 2.0 * r.z), effort);
            light = 0.62 * smoothstep(0.1, 0.4, daylight) * f32(flight < 0.2);
        }
        default: {
            let y = 24.0 + 880.0 * pow(r.y, 1.35);
            centre = vec2f(aurora.size.x * (f32(n) + r.x) / 72.0, y);
            let orb = moon(wide);
            let clear = y < skyline(centre.x) - 40.0 && distance(centre, orb.xy) > orb.z;
            // A few bright stars among many faint ones.
            let bright = r.z * r.z * r.z;
            size = vec2f(11.0 + 5.0 * bright);
            extra = bright;
            let twinkle = sin(f32(3u + n % 4u) * phase + 6.3 * r.w) * sin(f32(5u + n % 3u) * phase + 6.3 * r.z);
            light = f32(clear) * aurora.air.y * (0.34 + 0.62 * bright) * (0.68 + (0.22 + 0.10 * motion) * twinkle);
            // Dusk shows only the stars overhead.
            light *= mix(1.0 - smoothstep(160.0, 620.0, y), 1.0, smoothstep(0.5, 1.0, aurora.air.y));
        }
    }

    var out: AirOut;
    out.uv = corner;
    out.kind = kind;
    out.light = light * aurora.air.w;
    out.shape = vec3f(size, extra);
    out.position = vec4f(0, 0, 0, 1);
    if out.light <= 0.0 {
        return out;
    }
    let offset = corner * size;
    out.point = centre + offset + vec2f(0.0, lean * offset.x);
    let top = select(0.0, 144.0, aurora.size.y == 2400.0);
    let screen = (out.point + vec2f(0.0, top) - aurora.crop.xy) / aurora.crop.zw;
    out.position = vec4f(screen * vec2f(2, -2) + vec2f(-1, 1), 0, 1);
    return out;
}

fn cirrus(uv: vec2f, seed: f32) -> f32 {
    // Ice combed into long strands by the wind. The strands slip slowly through the bank.
    let slip = 32.0 * aurora.air.z;
    let y = uv.y + 0.20 * sin(2.2 * uv.x + 3.0 * seed);
    let long = drift_noise(vec2f(1.7 * uv.x + slip + 9.0 * seed, 2.6 * y + 5.0 * seed), 32.0);
    let fine = drift_noise(vec2f(4.4 * uv.x + 2.0 * slip + 4.0 * seed, 8.0 * y + 3.0 * seed), 64.0);
    let bank = pow(max(0.0, 1.0 - uv.x * uv.x), 1.4) * (1.0 - smoothstep(0.25, 1.0, abs(uv.y)));
    return bank * smoothstep(0.34, 0.92, 0.68 * long + 0.32 * fine + 0.12 * bank);
}

fn goose(p: vec2f, pixel: f32, beat: f32) -> f32 {
    // One stroke bends each wing at the wrist: the tip lags behind the shoulder.
    let s = abs(p.x);
    let wing = -0.52 * beat * s + (0.10 + 0.34 * beat) * s * s - 0.05;
    let half = 0.03 + 0.10 * (1.0 - s);
    let edge = max(0.0, 1.0 - max(0.0, abs(p.y - wing) - half) / (0.9 * pixel));
    // Wings foreshorten in flight from the side.
    let wings = edge * (1.0 - smoothstep(0.80, 1.0, s)) * min(1.0, 2.4 * half / pixel);
    let body = 1.0 - smoothstep(0.6, 1.5, length((p - vec2f(0.10, 0.0)) / vec2f(0.34, 0.10)));
    return max(wings, body);
}

@fragment
fn air_fs(in: AirOut) -> @location(0) vec4f {
    let uv = in.uv;
    let pixel = fwidth(uv);
    let daylight = aurora.air.x;
    let seed = in.shape.z;
    var tint = mix(vec3f(0.66, 0.84, 1.0), vec3f(0.96, 0.985, 1.0), daylight);
    var mask = 0.0;
    switch in.kind {
        case MIST: {
            let flow = in.point / vec2f(420.0, 95.0) + vec2f(-24.0 * (2.0 + seed) * aurora.air.z, 3.0 * seed);
            let low = drift_noise(flow, 24.0);
            let fine = drift_noise(2.0 * flow + 5.0, 48.0);
            let bank = (1.0 - smoothstep(0.35, 1.0, abs(uv.x))) * (1.0 - smoothstep(0.1, 1.0, abs(uv.y)));
            mask = bank * smoothstep(0.28, 0.82, 0.66 * low + 0.34 * fine);
        }
        case CLOUD: {
            mask = cirrus(uv, seed) * smoothstep(6.0, 110.0, skyline(in.point.x) - in.point.y);
            tint = mix(vec3f(0.74, 0.82, 1.0), vec3f(1.0), daylight);
        }
        case GLEAM: {
            // The same tapered fleck as the lamps' reflections.
            let height = min(0.95, max(0.30, 0.55 * pixel.y));
            let edge = abs(uv.y + 0.05 * uv.x) / height + 0.75 * uv.x * uv.x;
            mask = (1.0 - smoothstep(0.12, 1.0, edge)) * (1.0 - smoothstep(0.65, 1.0, abs(uv.x))) * (0.30 / height);
        }
        case PLUME: {
            mask = woodsmoke(uv, false, seed);
            tint = woodsmoke_tint();
        }
        case GOOSE: {
            mask = goose(uv * in.shape.xy / 20.0, pixel.x * in.shape.x / 20.0, seed);
            tint = vec3f(0.17, 0.25, 0.39);
        }
        default: {
            let r = length(uv) * in.shape.x;
            let core = max(2.0, 0.60 * pixel.x * in.shape.x);
            mask = exp(-r * r / (core * core)) + 0.16 * seed * exp(-r * r / 30.0);
            tint = mix(vec3f(0.84, 0.92, 1.0), vec3f(1.0, 0.97, 0.90), fract(7.0 * seed));
        }
    }
    let a = clamp(in.light * mask, 0.0, 1.0);
    return vec4f(tint * a, a); // Premultiplied, encoded Display P3.
}
