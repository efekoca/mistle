/**
 * Live WebGL2 GPU Shader Preview matching AuroraPreview.swift and the 5 WGSL shaders:
 * shaders/{aurora,cozy,air,water-details,snow-details}.wgsl.
 */

import { SCENE_BY_ID } from "./constants.js";

const COMMON_HEADER = `#version 300 es
precision highp float;
precision highp int;

const float TAU = 6.2831853;

// Uniform block matching Aurora { crop: vec4, size_sec_str: vec4(w, h, seconds, strength), motion: vec4(level, clock, scene, wind),
// air: vec4(daylight, starlight, laps of the slow clock, opacity of the air) }
uniform vec4 u_crop;
uniform vec4 u_view;
uniform vec4 u_motion;
uniform vec4 u_air;

float curtain_phase() {
  return TAU * fract(u_motion.y / 20.0);
}

float curtain_motion() {
  return smoothstep(0.0, 2.0, u_motion.x);
}

uint pcg(uint v) {
  uint s = v * 747796405u + 2891336453u;
  uint w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
  return (w >> 22u) ^ w;
}

float rand(inout uint s) {
  s = pcg(s);
  return float(s) / 4294967295.0;
}
`;

// --- 1. Aurora Shader (aurora.wgsl) ---
const AURORA_VS = `${COMMON_HEADER}
out vec2 v_uv;
out vec2 v_point;
out float v_weight;
flat out uint v_strip;

const vec4 HEM[10] = vec4[10](
  vec4(565.0, 826.0, 255.0, 0.13), vec4(965.0, 742.0, 380.0, 0.39),
  vec4(1730.0, 754.0, 645.0, 1.0), vec4(1850.0, 480.0, 561.0, 0.89),
  vec4(1920.0, 320.0, 510.0, 0.65), vec4(1110.0, 486.0, 355.0, 0.38),
  vec4(1220.0, 343.0, 395.0, 0.36), vec4(1350.0, 154.0, 475.0, 0.69),
  vec4(2120.0, 318.0, 395.0, 0.89), vec4(2440.0, 249.0, 290.0, 0.54)
);

void main() {
  uint v = uint(gl_VertexID);
  uint strip = uint(gl_InstanceID);
  float t = float(v / 2u) / 64.0;
  float h = float(v % 2u);
  float wide = u_view.x == 5120.0 ? 1.0 : 0.0;
  v_strip = strip;
  v_weight = 0.0;

  if (strip == 0u) {
    float flash = clamp(u_view.z, 0.0, 1.0);
    v_uv = 2.0 * vec2(t, h) - 1.0;
    vec2 extent = vec2(196.0, 166.0) * (0.55 + 0.45 * flash);
    v_point = vec2(1012.0 - 148.0 * wide, 1029.0) + extent * v_uv;
    v_weight = flash;
  } else if (strip == 5u) {
    float flash = clamp(u_view.z, 0.0, 1.0);
    v_uv = 2.0 * vec2(t, h) - 1.0;
    float width = 75.0 + 14.0 * flash;
    v_point = vec2(1012.0 - 148.0 * wide, 1586.0) + vec2(width, 96.0) * v_uv;
    v_weight = flash;
  } else {
    uint i = ((strip - 1u) % 3u) * 3u;
    float s = 1.0 - t;
    vec4 ray = s*s*s * HEM[int(i)] + 3.0*s*s*t * HEM[int(i + 1u)]
             + 3.0*s*t*t * HEM[int(i + 2u)] + t*t*t * HEM[int(i + 3u)];
    float x = ray.x * (1.0 + 0.075 * wide) - 100.0 * wide;
    float dx = (x - 2440.0) * 0.00022 * ray.z - 58.0;

    float along = strip == 2u ? (3700.0 - ray.x) : ray.x;
    float u = strip == 3u ? (1260.0 + ray.x) : along;
    float motion = curtain_motion();
    float endT = strip == 2u ? (0.95 - 0.045 * motion) : 0.95;
    float ends = smoothstep(0.05, 0.21, t) * (1.0 - smoothstep(0.82, endT, t));
    bool lower = (strip == 1u || strip == 4u);

    float phase = curtain_phase();
    float swell = 0.0095 * u - 2.0 * phase;
    float tide = sin(0.014 * u - phase);
    float reach = lower ? 1.0 : 0.45;
    float sway = 42.0 * motion * sin(0.5 * swell) * (1.0 - smoothstep(1670.0, 1850.0, ray.x));
    float wave = 0.080 * sin(swell) + 0.020 * tide;
    float rise = 0.115 * smoothstep(630.0, 765.0, ray.y);
    float lift = (wave + motion * (1.35 * wave + rise)) * reach;
    float y = ray.y - mix(lift, 1.0, h) * ray.z;
    v_point = vec2(
      x + dx * h + sway * reach * (1.0 - h),
      strip == 4u ? (1872.72 - 0.53 * y) : y
    );

    float flow = smoothstep(-1.0, 1.0, cos(swell - 0.8 + 0.36 * tide));
    float crest = 0.14 + 0.86 * flow + 0.38 * motion * flow * flow;
    v_weight = ray.w * ends * (lower ? 1.0 : 0.42) * crest;
    float drift = u + (24.0 + 14.0 * motion) * sin(swell) + (10.0 + 6.0 * motion) * tide;
    v_uv = vec2(drift, h);
  }

  vec2 origin = vec2(640.0 * wide, u_view.y == 2400.0 ? 144.0 : 0.0);
  vec2 screen = (v_point + origin - u_crop.xy) / u_crop.zw;
  gl_Position = vec4(screen * vec2(2.0, -2.0) + vec2(-1.0, 1.0), 0.0, 1.0);
}
`;

const AURORA_FS = `${COMMON_HEADER}
const vec3 BEACON_HALO = vec3(1.0, 0.81124943, 0.4432804);
const vec3 BEACON_WARM = vec3(1.0, 0.9478201, 0.70184636);
const vec3 BEACON_CORE = vec3(1.0, 0.9895765, 0.8902711);

in vec2 v_uv;
in vec2 v_point;
in float v_weight;
flat in uint v_strip;
out vec4 fragColor;

void main() {
  if (v_strip == 0u) {
    float flash = v_weight;
    float dim = min(1.2833333 * u_view.w, 0.85 + 0.15 * u_view.w);
    float r = length(v_uv);
    float outer = 1.0 - smoothstep(0.0, 1.0, r);
    float inner = 1.0 - smoothstep(0.0, 0.50, r);
    float core = 1.0 - smoothstep(0.0, 0.22, r);
    float haloA = (0.020 + 0.22 * flash) * outer * outer
                + (0.025 + 0.22 * flash) * inner * inner;
    float coreA = (0.015 + 0.18 * flash) * core * core;
    float a = clamp((haloA + coreA) * dim, 0.0, 0.72);
    vec3 warm = mix(BEACON_HALO, BEACON_WARM, inner);
    vec3 tint = mix(warm, BEACON_CORE, core * (0.35 + 0.50 * flash));
    fragColor = vec4(tint * a, a);
    return;
  }
  if (v_strip == 5u) {
    float flash = v_weight;
    if (flash <= 0.001 || u_view.w <= 0.0) {
      fragColor = vec4(0.0);
      return;
    }
    vec2 p = v_point;
    float phase = curtain_phase();
    float ripple = 0.5 + 0.5 * cos(0.24 * (p.y - 1490.0) - 3.0 * phase + 2.2 * sin(0.06 * p.y + phase));
    float shimmer = 0.42 + 0.58 * ripple;
    float v = 0.5 + 0.5 * v_uv.y;
    float halfW = mix(0.62, 0.95, v);
    float horiz = 1.0 - smoothstep(0.08, halfW, abs(v_uv.x));
    float vert = smoothstep(0.0, 0.14, v) * (1.0 - smoothstep(0.55, 1.0, v));
    float a = (0.20 * flash) * u_view.w * horiz * vert * shimmer;
    vec3 tint = mix(BEACON_HALO, BEACON_WARM, ripple * flash);
    fragColor = vec4(tint * a, a);
    return;
  }

  vec2 p = v_point;
  float phase = curtain_phase();
  float motion = curtain_motion();
  float weight = v_weight * u_view.w;
  float u = v_uv.x;
  if (v_strip == 4u) {
    weight *= (0.09 - 0.03 * motion) * smoothstep(1430.0, 1550.0, p.x)
            * (1.0 - smoothstep(1670.0, 1720.0, p.y));
    u += 11.0 * sin(0.16 * p.y - 2.0 * phase) + 5.0 * sin(0.38 * p.y + phase);
  } else {
    weight *= smoothstep(735.0, 970.0, p.x) * (1.0 - smoothstep(750.0, 810.0, p.y));
    weight *= smoothstep(30.0, 220.0, p.y);
  }

  float rays = 0.5 + 0.5 * cos(0.068 * u - 3.0 * phase + 0.7 * sin(0.095 * u - 4.0 * phase));
  float v = v_uv.y;
  float veil = smoothstep(0.0, 0.11 + 0.035 * motion, v)
             * (1.0 - smoothstep(0.19, 0.84 + 0.11 * rays, v));
  float a = 0.43 * weight * veil * (0.64 + 0.36 * rays + 0.16 * motion * (rays - 0.5));
  vec3 green = mix(vec3(0.5115783, 1.0, 0.8290456), vec3(0.0, 1.0, 0.65000767), motion);
  vec3 colour = mix(green, vec3(0.14184627, 0.79146254, 1.0), smoothstep(0.12, 0.65, v));
  fragColor = vec4(colour * a, a);
}
`;

// --- Shared Patch helpers for cozy & snow-details ---
const COZY_PATCH_LIB = `
const uint FLUE = 1u;
const uint WINDOW = 2u;
const uint LANTERN = 3u;
const uint GLINT = 4u;

struct Patch {
  vec2 centre;
  vec2 radius;
  uint kind;
};

Patch emptyPatch() {
  return Patch(vec2(0.0), vec2(0.0), 0u);
}

Patch flue(vec3 house, vec2 mouth) {
  return Patch(house.xy + (mouth + vec2(50.0, -84.0)) * house.z, vec2(100.0, 84.0) * house.z, FLUE);
}

Patch window_light(vec3 house, vec4 pane) {
  return Patch(house.xy + pane.xy * house.z, pane.zw * house.z * 1.45, WINDOW);
}

Patch alpine(uint i, bool wide) {
  vec3 mainH = wide ? vec3(1614.0, 1488.0, 1.07) : vec3(1269.0, 1480.0, 1.03);
  vec3 leftH = wide ? vec3(1184.0, 1458.0, 0.78) : vec3(828.0, 1449.0, 0.76);
  vec3 rearH = wide ? vec3(2086.0, 1394.0, 0.65) : vec3(1641.0, 1393.0, 0.61);
  if (i == 0u) return flue(mainH, vec2(87.0, -235.0));
  if (i == 1u) return Patch(vec2(wide ? 2278.0 : 1794.0, 1483.5), vec2(104.0), LANTERN);
  if (i == 2u) return Patch(vec2(wide ? 2888.0 : 2261.0, 1401.13), vec2(76.0), LANTERN);
  if (i == 3u) return window_light(mainH, vec4(-54.5, -47.0, 47.0, 46.0));
  if (i == 4u) return window_light(mainH, vec4(12.5, -47.0, 39.0, 44.0));
  if (i == 5u) return window_light(mainH, vec4(-18.5, -128.5, 27.0, 33.0));
  if (i == 6u) return window_light(mainH, vec4(141.0, -57.3, 30.0, 35.0));
  if (i == 7u) return window_light(leftH, vec4(57.0, -51.5, 36.0, 41.0));
  if (i == 8u) return window_light(leftH, vec4(20.5, -130.0, 25.0, 26.0));
  if (i == 9u) return window_light(rearH, vec4(-50.0, -48.5, 32.0, 39.0));
  if (i == 10u) return window_light(rearH, vec4(12.5, -46.5, 31.0, 37.0));
  return emptyPatch();
}

const vec3 LAKE[12] = vec3[12](
  vec3(-3.0, 3.0, 21.0), vec3(5.0, 12.0, 16.0), vec3(-3.0, 21.0, 26.0),
  vec3(6.0, 28.0, 15.0), vec3(-7.0, 38.0, 23.0), vec3(-4.0, 52.0, 22.0),
  vec3(-3.0, 64.0, 28.0), vec3(9.0, 77.0, 24.0), vec3(0.0, 83.0, 34.0),
  vec3(-12.0, 92.0, 30.0), vec3(7.0, 104.0, 28.0), vec3(11.0, 112.0, 23.0)
);

Patch pine(uint i, bool wide) {
  vec3 cabin = wide ? vec3(1460.0, 1542.0, 1.24) : vec3(1138.0, 1542.0, 1.22);
  vec2 pier = cabin.xy + vec2(348.0, -39.0) * cabin.z;
  if (i == 0u) return flue(cabin, vec2(-12.0, -154.0));
  if (i == 1u) return Patch(pier, vec2(96.0), LANTERN);
  if (i == 2u) return window_light(cabin, vec4(28.5, -31.5, 31.0, 24.0));
  if (i == 3u) return window_light(cabin, vec4(-37.0, -79.5, 10.4, 11.4));
  if (i < 16u) {
    vec3 mark = LAKE[int(i - 4u)];
    vec2 water = vec2(pier.x, cabin.y + 54.0 * cabin.z);
    return Patch(water + mark.xy, vec2(mark.z, 12.0), GLINT);
  }
  return emptyPatch();
}

const vec3 STREAM[6] = vec3[6](
  vec3(0.05, 2.0, 22.0), vec3(0.13, -4.0, 34.0), vec3(0.22, 5.0, 44.0),
  vec3(0.33, -7.0, 52.0), vec3(0.45, 6.0, 58.0), vec3(0.58, -5.0, 48.0)
);

Patch bridge(uint i, bool wide) {
  float x = wide ? 2420.0 : 1780.0;
  bool right = (i % 2u) == 1u;
  if (i < 2u) {
    return Patch(vec2(x + (right ? 340.0 : -340.0), 1163.7), vec2(126.0), LANTERN);
  }
  if (i < 4u) {
    vec2 head = right ? vec2(780.9, 1367.4) : vec2(-740.9, 1377.4);
    return Patch(vec2(x, 0.0) + head, vec2(103.0), LANTERN);
  }
  if (i >= 16u) {
    vec2 head = right ? vec2(4667.2, 1403.6) : vec2(392.8, 1411.6);
    return Patch(head, vec2(93.0), LANTERN);
  }
  vec3 mark = STREAM[int((i - 4u) / 2u)];
  float top = x + (right ? 152.0 : -168.0);
  float drift = right ? -105.0 : -115.0;
  vec2 p = vec2(top + drift * mark.x + mark.y, 1556.0 + 190.0 * mark.x);
  return Patch(p, vec2(mark.z, 12.0), GLINT);
}
`;

// --- Shared chimney smoke for cozy & air ---
const WOODSMOKE_LIB = `
// By day the smoke has to show against pale mist, so it is whiter and thicker.
vec3 woodsmoke_tint() {
  return mix(vec3(0.8657403, 0.9424137, 1.0), vec3(1.0), u_air.x);
}

float woodsmoke(vec2 uv, bool village, float seed) {
  float u = 0.5 - 0.5 * uv.y;
  float h = 168.0 * u;
  float tip = smoothstep(120.0, 170.0, h);
  float bend = -11.0 * smoothstep(10.0, 50.0, h) + 60.0 * smoothstep(54.0, 99.0, h) + 35.0 * tip * tip;
  float path = village ? bend : u * (18.0 + 66.0 * u);

  float motion = curtain_motion();
  float phase = curtain_phase();
  float roll = 11.0 * u - 3.0 * phase + 0.5 * sin(4.0 * u - phase) + seed;
  float eddy = sin(18.0 * u - 5.0 * phase + 0.9 + 2.0 * seed);
  float curl = sin(roll) + 0.31 * eddy;
  float wind = 24.0 * u * u * u_motion.w;
  float drift = wind + (3.5 + 9.0 * motion) * smoothstep(0.0, 0.42, u) * curl;
  float dx = 100.0 * uv.x + 50.0 - path - drift;
  float elbow = village ? (1.0 - smoothstep(0.0, 23.0, abs(h - 77.0))) : 0.0;
  float width = (8.0 + 6.0 * smoothstep(0.0, 0.36, u) + 11.0 * elbow)
              * (1.0 - 0.72 * smoothstep(0.52, 1.0, u)) * (1.0 + 0.15 * eddy);
  float wisp = 1.0 - smoothstep(0.08, 1.0, abs(dx) / width);
  float fade = smoothstep(0.0, 9.0, h) * (1.0 - smoothstep(0.43, 0.99, u));
  float density = 0.66 + 0.26 * cos(roll) + 0.08 * eddy;
  return (0.19 + 0.24 * motion) * wisp * fade * density;
}
`;

// --- 2. Cozy Shader (cozy.wgsl) ---
const COZY_VS = `${COMMON_HEADER}
${COZY_PATCH_LIB}
out vec2 v_uv;
flat out uint v_kind;
flat out float v_light;
out float v_clearance;

void main() {
  uint v = uint(gl_VertexID);
  uint i = uint(gl_InstanceID);
  bool wide = u_view.x == 5120.0;
  Patch spot = emptyPatch();
  uint sc = uint(u_motion.z + 0.5);
  if (sc == 1u) spot = alpine(i, wide);
  else if (sc == 2u) spot = pine(i, wide);
  else if (sc == 3u) spot = bridge(i, wide);
  // By day only the chimneys are at work.
  if (u_view.w == 0.0 && (spot.kind != FLUE || u_air.x * u_air.w == 0.0)) spot = emptyPatch();
  v_uv = 2.0 * vec2(float(v % 2u), float(v / 2u)) - 1.0;
  v_kind = spot.kind;
  v_light = 0.0;
  v_clearance = 100.0;

  float phase = curtain_phase();
  float motion = curtain_motion();
  float seed = float(i) * 2.4;

  if (spot.kind == GLINT) {
    bool lake = u_motion.z == 2.0;
    float depth = (spot.centre.y - (lake ? 1608.0 : 1556.0)) / 120.0;
    float swell = 10.0 * depth - 3.0 * phase + ((!lake && (i % 2u) == 1u) ? 1.8 : 0.0);
    float ripple = sin(phase * 2.0 + seed);
    float shine = 0.5 + 0.38 * cos(swell) + 0.12 * ripple;
    vec2 sway = vec2(8.0 * sin(swell) + 4.0 * ripple, 2.8 * sin(swell + 0.7));
    spot.centre += sway * (0.32 + 0.86 * motion) * (lake ? 0.65 : 1.0);
    spot.radius.x *= 0.68 + 0.48 * shine;
    v_light = (0.16 + 0.27 * motion) * (1.0 - 0.52 * depth) * (0.12 + 0.88 * shine);
    vec2 p = spot.centre + v_uv * spot.radius;
    if (lake) {
      float piling = wide ? 1860.0 : 1531.0;
      v_clearance = p.x - piling + max(0.0, p.y - 1634.0);
    } else {
      float ice = wide ? 2225.0 : 1585.0;
      v_clearance = p.x - ice + 1.4 * (p.y - 1568.0);
    }
  } else if (spot.kind == WINDOW || spot.kind == LANTERN) {
    float rate = (i % 2u) == 1u ? 3.0 : 2.0;
    float pulse = 0.5 + 0.36 * cos(rate * phase + seed) + 0.14 * sin(phase + seed * 1.7);
    v_light = 0.08 + (0.18 + 0.32 * motion) * pulse;
    spot.radius *= 1.0 - (1.0 - pulse) * (0.12 + 0.20 * motion);
  }

  float top = u_view.y == 2400.0 ? 144.0 : 0.0;
  vec2 point = spot.centre + v_uv * spot.radius + vec2(0.0, top);
  vec2 screen = (point - u_crop.xy) / u_crop.zw;
  gl_Position = vec4(screen * vec2(2.0, -2.0) + vec2(-1.0, 1.0), 0.0, 1.0);
}
`;

const COZY_FS = `${COMMON_HEADER}
const uint FLUE = 1u;
const uint WINDOW = 2u;
const uint LANTERN = 3u;
const uint GLINT = 4u;

in vec2 v_uv;
flat in uint v_kind;
flat in float v_light;
in float v_clearance;
out vec4 fragColor;

${WOODSMOKE_LIB}
void main() {
  if (v_kind == 0u) discard;
  float pixel = fwidth(v_uv.y);
  vec2 p = abs(v_uv);
  vec3 tint;
  float a;
  if (v_kind == FLUE) {
    tint = woodsmoke_tint();
    a = woodsmoke(v_uv, u_motion.z == 1.0, 0.0);
  } else if (v_kind == GLINT) {
    float height = min(0.95, max(0.41, 0.62 * pixel));
    float edge = abs(v_uv.y + 0.05 * v_uv.x) / height + 0.75 * p.x * p.x;
    float mask = (1.0 - smoothstep(0.12, 1.0, edge)) * (1.0 - smoothstep(0.65, 1.0, p.x));
    tint = mix(vec3(1.0, 0.65110326, 0.20405707), vec3(1.0, 0.91643095, 0.600065), mask);
    a = v_light * mask * (0.41 / height) * smoothstep(0.0, 7.0, v_clearance);
  } else {
    bool isWin = v_kind == WINDOW;
    float r = length(p);
    float halo = 1.0 - smoothstep(0.12, 1.0, r);
    float glass = isWin ? max(p.x, p.y) : r * 1.65;
    float core = 1.0 - smoothstep(0.15, 0.41, glass);
    tint = mix(vec3(1.0, 0.7262925, 0.26595044), vec3(1.0, 0.9478201, 0.70184636), core);
    a = v_light * (0.72 * halo + 0.28 * core);
  }
  float smoke = max(u_view.w, 1.5 * u_air.x * u_air.w);
  a *= v_kind == FLUE ? smoke : u_view.w;
  fragColor = vec4(tint * a, a);
}
`;

// --- 3. Air Shader (air.wgsl) ---
const AIR_LIB = `
const uint MIST = 0u;
const uint CLOUD = 1u;
const uint GLEAM = 2u;
const uint PLUME = 3u;
const uint GOOSE = 4u;
const uint STAR = 5u;

const vec4 RIDGES[33] = vec4[33](
  vec4(740.0, 680.0, 760.0, 670.0), vec4(710.0, 730.0, 720.0, 560.0), vec4(640.0, 670.0, 690.0, 490.0),
  vec4(640.0, 670.0, 640.0, 510.0), vec4(680.0, 680.0, 600.0, 640.0), vec4(800.0, 770.0, 600.0, 690.0),
  vec4(820.0, 790.0, 660.0, 740.0), vec4(850.0, 810.0, 750.0, 790.0), vec4(860.0, 880.0, 740.0, 830.0),
  vec4(910.0, 890.0, 770.0, 810.0), vec4(930.0, 900.0, 840.0, 810.0), vec4(950.0, 800.0, 860.0, 880.0),
  vec4(970.0, 770.0, 900.0, 900.0), vec4(920.0, 760.0, 950.0, 920.0), vec4(890.0, 760.0, 970.0, 960.0),
  vec4(880.0, 790.0, 990.0, 960.0), vec4(840.0, 740.0, 990.0, 920.0), vec4(770.0, 640.0, 910.0, 890.0),
  vec4(720.0, 580.0, 890.0, 890.0), vec4(700.0, 570.0, 820.0, 800.0), vec4(560.0, 530.0, 650.0, 740.0),
  vec4(460.0, 530.0, 550.0, 660.0), vec4(370.0, 560.0, 490.0, 570.0), vec4(410.0, 680.0, 490.0, 450.0),
  vec4(610.0, 680.0, 610.0, 400.0), vec4(580.0, 680.0, 710.0, 440.0), vec4(610.0, 680.0, 710.0, 550.0),
  vec4(650.0, 710.0, 680.0, 690.0), vec4(640.0, 800.0, 680.0, 730.0), vec4(640.0, 750.0, 740.0, 680.0),
  vec4(620.0, 730.0, 740.0, 610.0), vec4(560.0, 730.0, 740.0, 610.0), vec4(560.0, 770.0, 740.0, 680.0)
);
const vec4 WIDE_RIDGES[33] = vec4[33](
  vec4(600.0, 670.0, 730.0, 650.0), vec4(600.0, 670.0, 740.0, 550.0), vec4(610.0, 760.0, 770.0, 520.0),
  vec4(710.0, 740.0, 750.0, 610.0), vec4(670.0, 710.0, 690.0, 600.0), vec4(640.0, 710.0, 620.0, 500.0),
  vec4(670.0, 770.0, 620.0, 500.0), vec4(780.0, 780.0, 700.0, 620.0), vec4(830.0, 850.0, 750.0, 720.0),
  vec4(860.0, 860.0, 780.0, 760.0), vec4(880.0, 840.0, 850.0, 820.0), vec4(940.0, 810.0, 890.0, 810.0),
  vec4(940.0, 790.0, 930.0, 850.0), vec4(950.0, 720.0, 960.0, 900.0), vec4(910.0, 720.0, 1010.0, 930.0),
  vec4(880.0, 720.0, 960.0, 960.0), vec4(870.0, 680.0, 960.0, 950.0), vec4(870.0, 620.0, 990.0, 900.0),
  vec4(790.0, 570.0, 930.0, 840.0), vec4(720.0, 520.0, 900.0, 740.0), vec4(620.0, 520.0, 690.0, 650.0),
  vec4(460.0, 560.0, 530.0, 490.0), vec4(380.0, 680.0, 500.0, 400.0), vec4(440.0, 740.0, 570.0, 480.0),
  vec4(580.0, 720.0, 720.0, 610.0), vec4(580.0, 720.0, 690.0, 720.0), vec4(650.0, 720.0, 690.0, 630.0),
  vec4(600.0, 760.0, 710.0, 610.0), vec4(600.0, 760.0, 740.0, 670.0), vec4(560.0, 660.0, 730.0, 600.0),
  vec4(580.0, 660.0, 710.0, 550.0), vec4(600.0, 730.0, 730.0, 560.0), vec4(610.0, 770.0, 810.0, 640.0)
);

float skyline(float x) {
  float at = clamp(x / u_view.x, 0.0, 0.9999) * 32.0;
  int i = int(at);
  bool wide = u_view.x == 5120.0;
  vec4 here = wide ? WIDE_RIDGES[i] : RIDGES[i];
  vec4 next = wide ? WIDE_RIDGES[i + 1] : RIDGES[i + 1];
  return mix(here, next, fract(at))[int(u_motion.z + 0.5)];
}
`;

const AIR_VS = `${COMMON_HEADER}
${AIR_LIB}
const uint AIR_SLOTS[7] = uint[7](0u, 3u, 8u, 40u, 45u, 54u, 126u);

out vec2 v_uv;
out vec2 v_point;
flat out uint v_kind;
flat out float v_light;
flat out vec3 v_shape;

vec4 mist_bank(uint scene, bool wide) {
  if (scene == 0u) return vec4(wide ? 2290.0 : 1720.0, 1196.0, 640.0, 44.0);
  if (scene == 1u) return vec4(wide ? 2130.0 : 1600.0, 1090.0, 1080.0, 105.0);
  if (scene == 2u) return vec4(wide ? 2560.0 : 1960.0, 1318.0, 820.0, 46.0);
  return vec4(wide ? 2440.0 : 1800.0, 1120.0, 980.0, 120.0);
}

vec3 chimney(uint scene, uint i, bool wide) {
  if (scene == 0u && i == 0u) return vec3(wide ? 1387.0 : 895.0, 1164.0, 0.55);
  if (scene != 1u) return vec3(0.0);
  vec3 foot;
  vec2 mouth = vec2(87.0, -235.0);
  if (i == 0u) foot = wide ? vec3(2086.0, 1394.0, 0.65) : vec3(1641.0, 1393.0, 0.61);
  else if (i == 1u) foot = wide ? vec3(2324.0, 1350.0, 0.48) : vec3(1918.0, 1357.0, 0.51);
  else if (i == 2u) foot = wide ? vec3(2612.0, 1327.0, 0.40) : vec3(2055.0, 1332.0, 0.37);
  else if (i == 3u) {
    foot = wide ? vec3(1184.0, 1458.0, 0.78) : vec3(828.0, 1449.0, 0.76);
    mouth = vec2(-115.0, -241.0);
  } else if (wide) foot = vec3(986.0, 1348.0, 0.51);
  else return vec3(0.0);
  return vec3(foot.xy + mouth * foot.z, foot.z);
}

vec3 moon(uint scene, bool wide) {
  if (scene == 0u) return vec3(wide ? 1132.0 : 640.0, 524.0, 90.0);
  if (scene == 1u) return wide ? vec3(1426.0, 759.0, 200.0) : vec3(1036.0, 736.0, 200.0);
  if (scene == 2u) return wide ? vec3(1038.0, 361.0, 150.0) : vec3(700.0, 384.0, 150.0);
  return vec3(wide ? 1321.0 : 840.0, 356.0, 150.0);
}

void main() {
  uint v = uint(gl_VertexID);
  uint i = uint(gl_InstanceID);
  uint scene = uint(u_motion.z + 0.5);
  bool wide = u_view.x == 5120.0;
  float daylight = u_air.x;
  float lap = u_air.z;
  float phase = curtain_phase();
  float motion = curtain_motion();
  vec2 corner = 2.0 * vec2(float(v % 2u), float(v / 2u)) - 1.0;
  uint kind = MIST;
  for (uint k = 1u; k <= STAR; k++) {
    if (i >= AIR_SLOTS[k]) kind = k;
  }
  uint n = i - AIR_SLOTS[kind];
  float fn = float(n);
  uint seed = 977u * scene + 31u * i + 5u;
  vec4 r;
  r.x = rand(seed);
  r.y = rand(seed);
  r.z = rand(seed);
  r.w = rand(seed);

  vec2 centre = vec2(0.0);
  vec2 size = vec2(0.0);
  float lean = 0.0;
  float light = 0.0;
  float extra = r.x;
  if (kind == MIST) {
    vec4 bank = mist_bank(scene, wide);
    centre = bank.xy + (fn - 1.0) * vec2(0.24, 0.42) * bank.zw;
    size = bank.zw * vec2(wide ? 1.2 : 1.0, 1.0);
    extra = fn;
    light = mix(0.20, 0.26, daylight) * (0.8 + 0.2 * motion);
  } else if (kind == CLOUD) {
    size = vec2(560.0 + 380.0 * r.y, 52.0 + 40.0 * r.z);
    float crossing = fract((fn + 0.5 * r.x) / 5.0 + lap * float(2u + n % 2u));
    centre = vec2(mix(-size.x, u_view.x + size.x, crossing), 120.0 + 400.0 * fract(0.618 * fn + 0.25 * r.w));
    lean = scene == 3u ? -0.012 : -0.085;
    extra = fn + r.x;
    light = mix(0.20, 0.50, daylight) * (0.75 + 0.25 * r.w);
  } else if (kind == GLEAM) {
    if (scene != 1u) {
      // Open water: rows, then the left and right shore of each.
      vec2 rows = scene == 0u ? vec2(1262.0, 1724.0) : scene == 2u ? vec2(1372.0, 1712.0) : vec2(1545.0, 1742.0);
      vec2 top = wide ? vec2(2190.0, 3560.0) : vec2(1720.0, 2790.0);
      vec2 bottom = top + vec2(130.0, -330.0);
      if (scene == 0u) {
        top = vec2(1330.0, 2240.0) + (wide ? 570.0 : 0.0);
        bottom = vec2(1200.0, 2440.0) + (wide ? 570.0 : 0.0);
      } else if (scene == 3u) {
        top = vec2(1590.0, 1980.0) + (wide ? 640.0 : 0.0);
        bottom = vec2(1600.0, 1840.0) + (wide ? 640.0 : 0.0);
      }
      bool river = scene == 3u;
      float life = fract(r.w + phase / TAU * (river ? 1.0 : float(2u + n % 2u)));
      float row = river ? life : (fn + r.x) / 32.0;
      float depth = row * row * 0.45 + row * 0.55;
      vec2 shore = mix(top, bottom, depth);
      vec2 sway = (0.5 + 0.5 * motion) * vec2(16.0 * sin(phase + 6.0 * r.z), 2.0 * sin(2.0 * phase + 6.0 * r.x));
      float across = 0.5 + (r.y - 0.5) * (river ? 1.0 : 0.30 + 0.70 * r.x * r.x);
      size = vec2((14.0 + 46.0 * r.z * r.z) * (0.45 + 0.95 * depth), 12.0);
      centre = vec2(mix(shore.x, shore.y, across), mix(rows.x, rows.y, depth)) + sway;
      float glint = 4.0 * life * (1.0 - life);
      light = mix(0.42, 0.72, daylight) * (river ? min(1.0, 2.2 * glint) : glint * glint) * (0.8 + 0.2 * motion);
    }
  } else if (kind == PLUME) {
    vec3 mouth = chimney(scene, n, wide);
    size = vec2(100.0, 84.0) * mouth.z * 1.25;
    centre = mouth.xy + vec2(0.5, -1.0) * size;
    extra = 1.7 * fn;
    light = mouth.z > 0.0 ? 1.0 + 0.5 * daylight : 0.0;
  } else if (kind == GOOSE) {
    float flight = fract(3.0 * lap + 0.31 * float(scene));
    float rank = float((n + 1u) / 2u);
    float side = n % 2u == 1u ? 0.8 : -1.0;
    float lead = mix(-300.0, u_view.x + 500.0, flight / 0.2);
    vec2 bob = vec2(6.0 * sin(phase + 2.1 * fn), 4.0 * sin(2.0 * phase + 1.7 * fn));
    centre = vec2(lead - 48.0 * rank - 16.0 * r.x, 330.0 - 0.03 * lead + side * 21.0 * rank + 9.0 * r.y) + bob;
    size = vec2(20.0, 14.0);
    float effort = smoothstep(-0.6, 0.0, sin(2.0 * phase - 0.4 * rank));
    extra = mix(0.30, sin(26.0 * phase - 0.9 * rank + 2.0 * r.z), effort);
    light = flight < 0.2 ? 0.62 * smoothstep(0.1, 0.4, daylight) : 0.0;
  } else {
    float y = 24.0 + 880.0 * pow(r.y, 1.35);
    centre = vec2(u_view.x * (fn + r.x) / 72.0, y);
    vec3 orb = moon(scene, wide);
    bool clear = y < skyline(centre.x) - 40.0 && distance(centre, orb.xy) > orb.z;
    float bright = r.z * r.z * r.z;
    size = vec2(11.0 + 5.0 * bright);
    extra = bright;
    float twinkle = sin(float(3u + n % 4u) * phase + 6.3 * r.w) * sin(float(5u + n % 3u) * phase + 6.3 * r.z);
    light = clear ? u_air.y * (0.34 + 0.62 * bright) * (0.68 + (0.22 + 0.10 * motion) * twinkle) : 0.0;
    light *= mix(1.0 - smoothstep(160.0, 620.0, y), 1.0, smoothstep(0.5, 1.0, u_air.y));
  }

  v_uv = corner;
  v_kind = kind;
  v_light = light * u_air.w;
  v_shape = vec3(size, extra);
  v_point = vec2(0.0);
  gl_Position = vec4(0.0, 0.0, 0.0, 1.0);
  if (v_light <= 0.0) return;
  vec2 offset = corner * size;
  v_point = centre + offset + vec2(0.0, lean * offset.x);
  vec2 screen = (v_point + vec2(0.0, u_view.y == 2400.0 ? 144.0 : 0.0) - u_crop.xy) / u_crop.zw;
  gl_Position = vec4(screen * vec2(2.0, -2.0) + vec2(-1.0, 1.0), 0.0, 1.0);
}
`;

const AIR_FS = `${COMMON_HEADER}
${AIR_LIB}
${WOODSMOKE_LIB}
in vec2 v_uv;
in vec2 v_point;
flat in uint v_kind;
flat in float v_light;
flat in vec3 v_shape;
out vec4 fragColor;

float cell(float x, float y, float period) {
  float column = x - period * floor(x / period);
  return float(pcg(uint(column) + 4096u * uint(y + 16.0))) / 4294967295.0;
}

float drift_noise(vec2 p, float period) {
  vec2 i = floor(p);
  vec2 f = p - i;
  vec2 s = f * f * (3.0 - 2.0 * f);
  return mix(mix(cell(i.x, i.y, period), cell(i.x + 1.0, i.y, period), s.x),
             mix(cell(i.x, i.y + 1.0, period), cell(i.x + 1.0, i.y + 1.0, period), s.x), s.y);
}

float cirrus(vec2 uv, float seed) {
  float slip = 32.0 * u_air.z;
  float y = uv.y + 0.20 * sin(2.2 * uv.x + 3.0 * seed);
  float strand = drift_noise(vec2(1.7 * uv.x + slip + 9.0 * seed, 2.6 * y + 5.0 * seed), 32.0);
  float fine = drift_noise(vec2(4.4 * uv.x + 2.0 * slip + 4.0 * seed, 8.0 * y + 3.0 * seed), 64.0);
  float bank = pow(max(0.0, 1.0 - uv.x * uv.x), 1.4) * (1.0 - smoothstep(0.25, 1.0, abs(uv.y)));
  return bank * smoothstep(0.34, 0.92, 0.68 * strand + 0.32 * fine + 0.12 * bank);
}

float goose(vec2 p, float pixel, float beat) {
  float s = abs(p.x);
  float wing = -0.52 * beat * s + (0.10 + 0.34 * beat) * s * s - 0.05;
  float halfWidth = 0.03 + 0.10 * (1.0 - s);
  float edge = max(0.0, 1.0 - max(0.0, abs(p.y - wing) - halfWidth) / (0.9 * pixel));
  float wings = edge * (1.0 - smoothstep(0.80, 1.0, s)) * min(1.0, 2.4 * halfWidth / pixel);
  float body = 1.0 - smoothstep(0.6, 1.5, length((p - vec2(0.10, 0.0)) / vec2(0.34, 0.10)));
  return max(wings, body);
}

void main() {
  vec2 uv = v_uv;
  vec2 pixel = fwidth(uv);
  float daylight = u_air.x;
  float seed = v_shape.z;
  vec3 tint = mix(vec3(0.60969, 0.84650093, 1.0), vec3(0.9542565, 0.9860331, 1.0), daylight);
  float mask = 0.0;
  if (v_kind == MIST) {
    vec2 flow = v_point / vec2(420.0, 95.0) + vec2(-24.0 * (2.0 + seed) * u_air.z, 3.0 * seed);
    float low = drift_noise(flow, 24.0);
    float fine = drift_noise(2.0 * flow + 5.0, 48.0);
    float bank = (1.0 - smoothstep(0.35, 1.0, abs(uv.x))) * (1.0 - smoothstep(0.1, 1.0, abs(uv.y)));
    mask = bank * smoothstep(0.28, 0.82, 0.66 * low + 0.34 * fine);
  } else if (v_kind == CLOUD) {
    mask = cirrus(uv, seed) * smoothstep(6.0, 110.0, skyline(v_point.x) - v_point.y);
    tint = mix(vec3(0.7203827, 0.82314396, 1.0), vec3(1.0), daylight);
  } else if (v_kind == GLEAM) {
    float height = min(0.95, max(0.30, 0.55 * pixel.y));
    float edge = abs(uv.y + 0.05 * uv.x) / height + 0.75 * uv.x * uv.x;
    mask = (1.0 - smoothstep(0.12, 1.0, edge)) * (1.0 - smoothstep(0.65, 1.0, abs(uv.x))) * (0.30 / height);
  } else if (v_kind == PLUME) {
    mask = woodsmoke(uv, false, seed);
    tint = woodsmoke_tint();
  } else if (v_kind == GOOSE) {
    mask = goose(uv * v_shape.xy / 20.0, pixel.x * v_shape.x / 20.0, seed);
    tint = vec3(0.14548117, 0.25275195, 0.40141836);
  } else {
    float r = length(uv) * v_shape.x;
    float core = max(2.0, 0.60 * pixel.x * v_shape.x);
    mask = exp(-r * r / (core * core)) + 0.16 * seed * exp(-r * r / 30.0);
    tint = mix(vec3(0.8205712, 0.9231663, 1.0), vec3(1.0, 0.9687112, 0.89205444), fract(7.0 * seed));
  }
  float a = clamp(v_light * mask, 0.0, 1.0);
  fragColor = vec4(tint * a, a);
}
`;

// --- 4. Water Details Shader (water-details.wgsl) ---
const WATER_DETAIL_VS = `${COMMON_HEADER}
const vec3 FJORD_FLECKS[16] = vec3[16](
  vec3(14.0, 1499.0, 25.0), vec3(-13.0, 1509.0, 34.0), vec3(-11.0, 1519.0, 29.0), vec3(13.0, 1535.0, 19.0),
  vec3(-22.0, 1546.0, 28.0), vec3(10.0, 1553.0, 41.0), vec3(-12.0, 1563.0, 40.0), vec3(9.0, 1575.0, 32.0),
  vec3(14.0, 1586.0, 26.0), vec3(22.0, 1598.0, 20.0), vec3(-6.0, 1608.0, 42.0), vec3(-18.0, 1615.0, 26.0),
  vec3(4.0, 1628.0, 34.0), vec3(-8.0, 1642.0, 23.0), vec3(15.0, 1658.0, 31.0), vec3(-6.0, 1672.0, 33.0)
);

const vec4 PINE_MIST[4] = vec4[4](
  vec4(-0.12, 1452.0, 0.83, 30.0), vec4(0.06, 1474.0, 0.94, 51.0),
  vec4(-0.04, 1491.0, 0.89, 28.0), vec4(0.15, 1516.0, 0.76, 31.0)
);

out vec2 v_uv;
out vec2 v_flow;
flat out float v_opacity;

void main() {
  uint v = uint(gl_VertexID);
  uint i = uint(gl_InstanceID);
  gl_Position = vec4(0.0, 0.0, 0.0, 1.0);
  v_uv = vec2(0.0);
  v_flow = vec2(0.0);
  v_opacity = 0.0;

  bool fjord = u_motion.z == 0.0;
  bool mist = u_motion.z == 2.0 && i < 4u;
  if (u_view.w == 0.0 || !(fjord || mist)) return;

  bool wide = u_view.x == 5120.0;
  float phase = curtain_phase();
  float motion = curtain_motion();
  float wind = u_motion.w;
  float seed = 2.4 * float(i);
  v_uv = 2.0 * vec2(float(v % 2u), float(v / 2u)) - 1.0;

  vec2 point;
  if (fjord) {
    vec3 mark = FJORD_FLECKS[int(i)];
    float wave = 0.078 * (mark.y - 1480.0) - 3.0 * phase;
    float ripple = sin(phase + seed);
    float shine = 0.5 + 0.35 * cos(wave) + 0.15 * ripple;
    vec2 sway = vec2(6.0 * sin(wave) + 4.0 * ripple, 1.9 * cos(wave));
    vec2 centre = vec2(wide ? 1504.0 : 1012.0, 0.0) + mark.xy;
    point = centre + sway * (0.32 + 0.56 * motion + 0.12 * wind)
          + v_uv * vec2(mark.z * (0.72 + 0.38 * shine), 10.0);
    v_flow = vec2(0.42 * ripple, 0.24 + 0.06 * shine);
    float pulse = 0.32 + 0.62 * clamp(u_view.z, 0.0, 1.0);
    float fade = 1.0 - 0.60 * smoothstep(1610.0, 1690.0, mark.y);
    v_opacity = (0.34 + 0.38 * motion) * pulse * (0.4 + 0.6 * shine) * fade;
  } else {
    vec4 layer = PINE_MIST[int(i)];
    vec2 channel = wide ? vec2(2490.0, 460.0) : vec2(1975.0, 310.0);
    point = layer.xy + v_uv * layer.zw;
    point.x = channel.x + channel.y * point.x;
    float u = v_uv.x * (7.2 - 1.6 * wind - 0.65 * motion);
    v_flow = vec2(u - phase + seed, 2.4 * u - 2.0 * phase + 1.35 * seed);
    v_opacity = (0.15 + 0.22 * motion) * (i == 1u ? 0.58 : 1.0);
  }
  v_opacity *= u_view.w;
  point.y += u_view.y == 2400.0 ? 144.0 : 0.0;
  vec2 screen = (point - u_crop.xy) / u_crop.zw;
  gl_Position = vec4(screen * vec2(2.0, -2.0) + vec2(-1.0, 1.0), 0.0, 1.0);
}
`;

const WATER_DETAIL_FS = `${COMMON_HEADER}
in vec2 v_uv;
in vec2 v_flow;
flat in float v_opacity;
out vec4 fragColor;

void main() {
  if (v_opacity <= 0.0) discard;
  vec2 uv = v_uv;
  float pixel = fwidth(uv.y);
  vec3 tint;
  float mask;
  if (u_motion.z == 0.0) {
    float height = clamp(0.72 * pixel, 0.38, 0.94);
    float edge = abs(uv.y + 0.05 * uv.x) / height + 0.75 * uv.x * uv.x;
    float split = smoothstep(0.015, v_flow.y, abs(uv.x - v_flow.x));
    mask = (1.0 - smoothstep(0.09, 1.0, edge)) * split * (0.38 / height)
         * (1.0 - smoothstep(0.7, 1.0, abs(uv.x)));
    tint = vec3(1.0, 0.8744693, 0.48376244);
  } else {
    float roll = sin(v_flow.x);
    float curl = sin(v_flow.y + 0.7 * roll);
    float y = uv.y + 0.18 * roll + 0.09 * curl;
    float density = 0.54 + 0.32 * roll + 0.14 * curl;
    mask = density * (1.0 - smoothstep(0.32, 1.0, abs(uv.x)))
         * (1.0 - smoothstep(0.0, 0.64 + 0.09 * roll, abs(y)));
    tint = vec3(0.6468993, 0.8968624, 1.0);
  }
  float a = v_opacity * mask;
  fragColor = vec4(tint * a, a);
}
`;

// --- 5. Snow Details Shader (snow-details.wgsl) ---
const SNOW_DETAIL_VS = `${COMMON_HEADER}
${COZY_PATCH_LIB}

float powder_rim(float x) {
  float d = x - 888.0;
  float lee = max(0.0, d - 400.0);
  return 1631.0 + 0.0002 * (d * d - lee * lee);
}

out vec2 v_uv;
flat out float v_opacity;
flat out float v_radius;
flat out float v_fold;

void main() {
  uint v = uint(gl_VertexID);
  uint i = uint(gl_InstanceID);
  gl_Position = vec4(0.0, 0.0, 0.0, 1.0);
  v_uv = vec2(0.0);
  v_opacity = 0.0;
  v_radius = 0.0;
  v_fold = 0.0;

  bool wide = u_view.x == 5120.0;
  bool village = u_motion.z == 1.0;
  uint lamp = i / 8u;
  bool crossing = u_motion.z == 3.0 && (wide || lamp < 4u);
  if (u_view.w == 0.0 || !(village || crossing)) return;

  vec2 corner = 2.0 * vec2(float(v % 2u), float(v / 2u)) - 1.0;
  float phase = curtain_phase();
  float motion = curtain_motion();
  float wind = u_motion.w;
  uint seed = i + 37u;
  vec2 point;

  if (crossing) {
    Patch light = bridge(lamp >= 4u ? (lamp + 12u) : lamp, wide);
    float row = float(i % 8u);
    float start = (row + 0.65 * rand(seed)) / 8.0 + 0.37 * float(lamp);
    float fall = 2.0 * fract(2.0 * phase / TAU + start) - 1.0;
    float lane = fract(0.618 * row + 0.28 * float(lamp) + 0.13 * rand(seed));
    vec2 offset = vec2(1.36 * (lane - 0.5) + (0.03 + 0.18 * wind) * fall, fall);
    float lightness = 1.0 - smoothstep(0.42, 0.95, length(offset));
    v_opacity = (0.46 + 0.54 * motion) * lightness;
    v_radius = 1.85 + 0.62 * rand(seed);
    point = light.centre + offset * light.radius;
  } else {
    uint gust = i / 16u;
    uint part = i % 16u;
    float gustPhase = gust == 0u ? 0.04 : (gust == 1u ? 0.36 : 0.73);
    float age = fract(phase / TAU + gustPhase);
    float fade = smoothstep(0.0, 0.22, age) * (1.0 - smoothstep(0.64, 1.0, age));
    float roll = 2.0 * phase + 2.4 * float(gust);
    float centre = 775.0 + (710.0 + 90.0 * wind) * age + 18.0 * sin(roll);
    float lift = (0.62 + 0.48 * motion + 0.24 * wind) * (1.0 + 0.14 * cos(roll));
    if (part < 2u) {
      bool torn = part == 1u;
      float curl = sin(3.0 * phase + 4.1 * float(gust));
      float reach = (91.0 + 46.0 * age + 24.0 * wind) * (torn ? 0.63 : 1.0);
      float x = centre + (torn ? (-64.0 + 35.0 * curl) : 0.0) + corner.x * reach;
      float height = (torn ? 27.0 : 44.0) * lift;
      v_uv = vec2(corner.x, 0.5 - 0.5 * corner.y);
      v_fold = torn ? (-0.25 - 0.31 * curl) : (0.04 + 0.26 * curl);
      v_opacity = (0.16 + 0.28 * motion) * fade * (torn ? 0.66 : 1.0);
      point = vec2(x, powder_rim(x) + (torn ? 0.0 : 4.0) - height * v_uv.y);
    } else {
      float hop = fract(age * (2.0 + float(part % 3u)) + rand(seed));
      float arc = 4.0 * hop * (1.0 - hop);
      float x = centre + 194.0 * (rand(seed) - 0.5) + (hop - 0.5) * (58.0 + 60.0 * wind);
      float height = (10.0 + 29.0 * rand(seed)) * lift * arc;
      v_opacity = (0.25 + 0.40 * motion) * fade * arc * arc;
      v_radius = 1.14 + 0.67 * rand(seed);
      point = vec2(x, powder_rim(x) - height);
    }
    point.x *= u_view.x / 3840.0;
  }

  if (v_radius > 0.0) {
    v_uv = corner * 5.0;
    point += v_uv;
  }
  v_opacity *= u_view.w;
  point.y += u_view.y == 2400.0 ? 144.0 : 0.0;
  vec2 screen = (point - u_crop.xy) / u_crop.zw;
  gl_Position = vec4(screen * vec2(2.0, -2.0) + vec2(-1.0, 1.0), 0.0, 1.0);
}
`;

const SNOW_DETAIL_FS = `${COMMON_HEADER}
in vec2 v_uv;
flat in float v_opacity;
flat in float v_radius;
flat in float v_fold;
out vec4 fragColor;

void main() {
  if (v_opacity <= 0.0) discard;
  float pixel = fwidth(v_uv.y);
  vec3 tint;
  float mask;
  if (v_radius == 0.0) {
    float y = v_uv.y;
    float x = v_uv.x - 0.48 * y;
    float fan = max(0.0, 1.0 - 1.42 * abs(x - v_fold));
    float lip = max(0.0, 1.0 - 2.0 * abs(x + 0.39));
    float height = 0.15 + max(0.78 * fan, 0.39 * lip);
    float edge = 0.14 + max(0.48 * fan, 0.22 * lip);
    float facet = 1.0 - smoothstep(0.0, 0.15 + 0.5 * pixel, abs(y - edge));
    float veil = 1.0 - smoothstep(0.26 * height, height, y);
    float taper = (1.0 - smoothstep(0.41, 1.0, abs(v_uv.x))) * smoothstep(0.0, 0.24, y);
    mask = taper * (0.66 * veil + 0.39 * facet);
    tint = mix(vec3(0.5618632, 0.8270681, 1.0), vec3(0.87322176, 0.96279776, 1.0), facet);
  } else {
    vec2 p = abs(v_uv);
    float d = max(p.x, p.y) + 0.43 * min(p.x, p.y);
    bool lit = u_motion.z == 3.0;
    float r = max(v_radius, (lit ? 0.54 : 0.47) * pixel);
    mask = 1.0 - smoothstep(r - 0.55 * pixel, r + 0.55 * pixel, d);
    vec3 gold = mix(vec3(1.0, 0.8006754, 0.0), vec3(1.0, 0.9687112, 0.48015767), mask);
    tint = lit ? gold : vec3(0.8832329, 0.9727992, 1.0);
  }
  float a = v_opacity * mask;
  fragColor = vec4(tint * a, a);
}
`;

/**
 * Mirrors AuroraClock in AuroraPreview.swift (phase-continuous tempo & level blending).
 */
export class MotionClock {
  constructor() {
    this.prev = null;
  }

  reset() {
    this.prev = null;
  }

  step(nowSeconds, level, drift = 0, details = false) {
    const profile =
      level === "gentle"
        ? { height: 0, period: 20 }
        : level === "vivid"
          ? { height: 2, period: 10 }
          : { height: 1, period: 14 };
    const targetRate = 20 / profile.period;

    let next;
    if (this.prev) {
      const dt = Math.max(0, Math.min(0.5, nowSeconds - this.prev.timestamp));
      const blend = 1 - Math.exp(-dt / 0.2);
      const seconds = (this.prev.seconds + dt * this.prev.rate) % 20;
      const amount = this.prev.amount + blend * (profile.height - this.prev.amount);
      const rate = this.prev.rate + blend * (targetRate - this.prev.rate);
      const nextDrift = this.prev.drift + (1 - Math.exp(-dt / 0.8)) * (drift - this.prev.drift);
      const fade = dt / 0.35;
      const detailMix = details
        ? Math.min(1, this.prev.detailMix + fade)
        : Math.max(0, this.prev.detailMix - fade);
      const pace = (0.8 + 0.2 * this.prev.amount) * (1 + 1.8 * this.prev.drift);
      const lap = (this.prev.lap + (dt * pace) / LAP) % 1;
      const arrival = Math.min(1, this.prev.arrival + dt / ARRIVAL);
      next = { timestamp: nowSeconds, seconds, amount, rate, drift: nextDrift, detailMix, lap, arrival };
    } else {
      next = {
        timestamp: nowSeconds,
        seconds: (nowSeconds % profile.period) * targetRate,
        amount: profile.height,
        rate: targetRate,
        drift,
        detailMix: details ? 1 : 0,
        lap: (nowSeconds / LAP) % 1,
        arrival: 0,
      };
    }
    this.prev = next;
    return next;
  }
}

/** Seconds in one lap of the slow clock, and in which a scene comes to life (motion.rs). */
const LAP = 900;
const ARRIVAL = 1.5;

export const LIGHTHOUSE_PERIOD = 6.0;
export const LIGHTHOUSE_REDUCED_LEVEL = 0.22;

export function lighthouseFlash(seconds, reduceMotion = false) {
  if (reduceMotion) return LIGHTHOUSE_REDUCED_LEVEL;
  const wrapped = ((seconds % LIGHTHOUSE_PERIOD) + LIGHTHOUSE_PERIOD) % LIGHTHOUSE_PERIOD;
  const phase = wrapped / LIGHTHOUSE_PERIOD;
  const c = 0.5 + 0.5 * Math.cos(Math.PI * 2 * phase);
  return c * c * c;
}

export function windDrift(windName) {
  switch (windName) {
    case "Calm":
      return 0;
    case "Windy":
      return 2 / 3;
    case "Blizzard":
      return 1;
    default:
      return 1 / 3;
  }
}

function compileProgram(gl, vsSrc, fsSrc) {
  const vs = gl.createShader(gl.VERTEX_SHADER);
  gl.shaderSource(vs, vsSrc);
  gl.compileShader(vs);
  if (!gl.getShaderParameter(vs, gl.COMPILE_STATUS)) {
    const info = gl.getShaderInfoLog(vs);
    gl.deleteShader(vs);
    throw new Error(`VS compile failed: ${info}`);
  }

  const fs = gl.createShader(gl.FRAGMENT_SHADER);
  gl.shaderSource(fs, fsSrc);
  gl.compileShader(fs);
  if (!gl.getShaderParameter(fs, gl.COMPILE_STATUS)) {
    const info = gl.getShaderInfoLog(fs);
    gl.deleteShader(vs);
    gl.deleteShader(fs);
    throw new Error(`FS compile failed: ${info}`);
  }

  const prog = gl.createProgram();
  gl.attachShader(prog, vs);
  gl.attachShader(prog, fs);
  gl.linkProgram(prog);
  gl.deleteShader(vs);
  gl.deleteShader(fs);
  if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) {
    const info = gl.getProgramInfoLog(prog);
    gl.deleteProgram(prog);
    throw new Error(`Program link failed: ${info}`);
  }

  return {
    prog,
    uCrop: gl.getUniformLocation(prog, "u_crop"),
    uView: gl.getUniformLocation(prog, "u_view"),
    uMotion: gl.getUniformLocation(prog, "u_motion"),
    uAir: gl.getUniformLocation(prog, "u_air"),
  };
}

let webgl2Supported = null;
export function isWebGL2Available() {
  if (webgl2Supported !== null) return webgl2Supported;
  try {
    const c = document.createElement("canvas");
    const gl = c.getContext("webgl2");
    webgl2Supported = Boolean(gl);
    if (gl) {
      const lose = gl.getExtension("WEBGL_lose_context");
      if (lose) lose.loseContext();
    }
  } catch {
    webgl2Supported = false;
  }
  return webgl2Supported;
}

export class AuroraWebGLPreview {
  constructor(canvas) {
    this.canvas = canvas;
    this.gl = canvas.getContext("webgl2", {
      alpha: true,
      premultipliedAlpha: true,
      antialias: false,
      depth: false,
      stencil: false,
      preserveDrawingBuffer: false,
    });
    if (!this.gl) {
      throw new Error("WebGL2 unavailable");
    }
    this.vao = null;
    this.programs = null;
    this.clock = new MotionClock();
    this.rafId = null;
    this.lastRenderMs = 0;
    this.params = null;
    this.disposed = false;
    this.contextLost = false;

    this.initResources();

    this.onContextLost = (e) => {
      e.preventDefault();
      this.contextLost = true;
      this.stop();
      this.vao = null;
      this.programs = null;
    };
    this.onContextRestored = () => {
      if (this.disposed) return;
      this.contextLost = false;
      try {
        if (this.initResources() && this.params && this.params.active) {
          this.start();
        }
      } catch {
        this.vao = null;
        this.programs = null;
      }
    };
    this.canvas.addEventListener("webglcontextlost", this.onContextLost);
    this.canvas.addEventListener("webglcontextrestored", this.onContextRestored);
  }

  initResources() {
    const gl = this.gl;
    if (!gl || gl.isContextLost()) return false;
    this.vao = gl.createVertexArray();
    this.programs = {
      aurora: compileProgram(gl, AURORA_VS, AURORA_FS),
      cozy: compileProgram(gl, COZY_VS, COZY_FS),
      air: compileProgram(gl, AIR_VS, AIR_FS),
      waterDetail: compileProgram(gl, WATER_DETAIL_VS, WATER_DETAIL_FS),
      snowDetail: compileProgram(gl, SNOW_DETAIL_VS, SNOW_DETAIL_FS),
    };
    return true;
  }

  setParams(params) {
    const sceneChanged =
      this.params && (this.params.sceneId !== params.sceneId || this.params.day !== params.day);
    this.params = params;
    if (sceneChanged) {
      this.clock.reset();
    }
    if (params.active) {
      this.start();
    } else {
      this.stop();
      this.clearSurface();
    }
  }

  start() {
    if (this.disposed || this.contextLost || this.rafId !== null) return;
    const tick = (nowMs) => {
      this.rafId = null;
      if (this.disposed || this.contextLost || !this.params || !this.params.active) return;
      // Target ~15 fps matching Mac Home's CADisplayLink (10..15 fps).
      if (nowMs - this.lastRenderMs >= 66) {
        this.lastRenderMs = nowMs;
        this.renderFrame(nowMs / 1000);
      }
      this.rafId = requestAnimationFrame(tick);
    };
    this.rafId = requestAnimationFrame(tick);
  }

  stop() {
    if (this.rafId !== null) {
      cancelAnimationFrame(this.rafId);
      this.rafId = null;
    }
  }

  clearSurface() {
    const gl = this.gl;
    if (!gl || this.disposed || this.contextLost || gl.isContextLost()) return;
    gl.clearColor(0, 0, 0, 0);
    gl.clear(gl.COLOR_BUFFER_BIT);
  }

  renderFrame(nowSeconds) {
    const gl = this.gl;
    const p = this.params;
    if (
      !gl ||
      !p ||
      this.disposed ||
      this.contextLost ||
      gl.isContextLost() ||
      !this.vao ||
      !this.programs
    ) {
      return;
    }

    const scene = SCENE_BY_ID[p.sceneId];
    if (!scene) return;

    // Logical shader coordinate space from artwork aspect ratio (16:9 -> 3840x2160, 16:10 -> 3840x2400, 21:9 -> 5120x2160).
    const aspect = p.imageWidth > 0 && p.imageHeight > 0 ? p.imageWidth / p.imageHeight : 16 / 9;
    let shaderW = 3840;
    let shaderH = 2160;
    if (aspect > 2.05) {
      shaderW = 5120;
      shaderH = 2160;
    } else if (aspect < 1.69) {
      shaderW = 3840;
      shaderH = 2400;
    }

    const dpr = Math.min(3, window.devicePixelRatio || 1);
    const rectW = this.canvas.getBoundingClientRect().width || this.canvas.clientWidth || 1152;
    const desiredW = Math.ceil((rectW * dpr) / 128) * 128;
    const surfaceW = Math.min(2304, Math.max(1152, desiredW));
    const surfaceH = Math.round((surfaceW * shaderH) / shaderW);
    if (this.canvas.width !== surfaceW || this.canvas.height !== surfaceH) {
      this.canvas.width = surfaceW;
      this.canvas.height = surfaceH;
    }

    const step = this.clock.step(nowSeconds, p.level, windDrift(p.wind), Boolean(p.details));
    const beacon = lighthouseFlash(step.timestamp);
    const daylight = p.day ? 1 : 0;

    gl.viewport(0, 0, surfaceW, surfaceH);
    gl.disable(gl.DEPTH_TEST);
    gl.disable(gl.CULL_FACE);
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    gl.clearColor(0, 0, 0, 0);
    gl.clear(gl.COLOR_BUFFER_BIT);
    gl.bindVertexArray(this.vao);

    const drawPass = (program, strength, vertices, instances) => {
      gl.useProgram(program.prog);
      gl.uniform4f(program.uCrop, 0, 0, shaderW, shaderH);
      gl.uniform4f(program.uView, shaderW, shaderH, beacon, strength);
      gl.uniform4f(program.uMotion, step.amount, step.seconds, scene.motionCode, step.drift);
      gl.uniform4f(program.uAir, daylight, 1 - daylight, step.lap, step.arrival);
      gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, vertices, instances);
    };

    const lamps = 1 - daylight;
    drawPass(this.programs.air, lamps, 4, 126);

    // Main light pass. By day the fjord has none and the others keep only their chimneys.
    if (scene.id !== "aurora-fjord") {
      const instances = scene.id === "lantern-bridge" && shaderW === 5120 ? 18 : 16;
      drawPass(this.programs.cozy, lamps, 4, instances);
    } else if (!p.day) {
      drawPass(this.programs.aurora, lamps, 130, 6);
    }

    // Extra details pass
    if (step.detailMix > 0.001 && !p.day) {
      const isWater = scene.id === "aurora-fjord" || scene.id === "pine-valley";
      drawPass(
        isWater ? this.programs.waterDetail : this.programs.snowDetail,
        step.detailMix,
        4,
        isWater ? 16 : 48
      );
    }
  }

  dispose() {
    this.stop();
    this.disposed = true;
    if (this.canvas) {
      if (this.onContextLost) {
        this.canvas.removeEventListener("webglcontextlost", this.onContextLost);
      }
      if (this.onContextRestored) {
        this.canvas.removeEventListener("webglcontextrestored", this.onContextRestored);
      }
    }
    const gl = this.gl;
    if (!gl) return;
    if (!gl.isContextLost()) {
      if (this.vao) gl.deleteVertexArray(this.vao);
      if (this.programs) {
        for (const p of Object.values(this.programs)) {
          gl.deleteProgram(p.prog);
        }
      }
      const lose = gl.getExtension("WEBGL_lose_context");
      if (lose) lose.loseContext();
    }
    this.vao = null;
    this.programs = null;
    this.gl = null;
  }
}
