precision highp float;

uniform vec2 canvasSize;
uniform float angle;
uniform float growth;

float hash(vec3 p) {
  p = fract(p * 0.1031);
  p += dot(p, p.zyx + 31.32);
  return fract((p.x + p.y) * p.z);
}

float noise(vec3 p) {
  vec3 i = floor(p);
  vec3 f = fract(p);
  f = f * f * (3.0 - 2.0 * f);
  float nearSide = mix(
    mix(hash(i), hash(i + vec3(1, 0, 0)), f.x),
    mix(hash(i + vec3(0, 1, 0)), hash(i + vec3(1, 1, 0)), f.x),
    f.y
  );
  float farSide = mix(
    mix(hash(i + vec3(0, 0, 1)), hash(i + vec3(1, 0, 1)), f.x),
    mix(hash(i + vec3(0, 1, 1)), hash(i + vec3(1, 1, 1)), f.x),
    f.y
  );
  return mix(nearSide, farSide, f.z);
}

float bumps(vec3 p) {
  return 0.55 * noise(p) + 0.27 * noise(p * 2.1 + 7.0) + 0.14 * noise(p * 4.3 + 3.0) +
         0.09 * noise(p * 9.7 + 1.0);
}

vec4 groundShadow(vec2 at, float radius) {
  vec2 off = (at - vec2(0.5 + 0.05 * growth, 0.037)) / vec2(radius * 1.05, 0.030 * (0.4 + growth));
  float shadow = 0.42 * exp(-2.2 * dot(off, off)) * (1.0 - smoothstep(0.80, 1.0, at.x)) *
                 smoothstep(0.0, 0.12, at.x) * smoothstep(0.0, 0.022, at.y);
  return vec4(vec3(0.05, 0.10, 0.22) * shadow, shadow);
}

vec3 litSnow(vec3 normal, mat2 turn, float detail) {
  vec3 at = vec3(turn * normal.xy, normal.z) * detail + 9.0;
  float reach = 0.035;
  float height = bumps(at);
  vec3 slope = vec3(
    bumps(at + vec3(reach, 0, 0)) - height,
    bumps(at + vec3(0, reach, 0)) - height,
    bumps(at + vec3(0, 0, reach)) - height
  ) / reach;
  slope.xy = slope.xy * turn;
  vec3 tilt = slope - normal * dot(slope, normal);
  vec3 bumpy = normalize(normal - tilt * (0.34 + 0.14 * growth));

  vec3 sun = normalize(vec3(-0.55, 0.70, 0.50));
  float sunlight = clamp((dot(bumpy, sun) + 0.16) / 1.16, 0.0, 1.0);
  float skylight = 0.5 + 0.5 * bumpy.y;
  float open = smoothstep(-1.02, -0.35, normal.y);
  float light = 0.36 * skylight +
                0.80 * sunlight * mix(0.75, 1.0, smoothstep(-0.4, 0.5, dot(normal, sun)));
  light = light * mix(0.62, 1.0, open) + 0.05 * (height - 0.5);
  light = clamp(light, 0.0, 1.0);
  light = light * light * (3.0 - 2.0 * light);
  vec3 snow = mix(vec3(0.545, 0.635, 0.80), vec3(1.0, 0.998, 0.99), light);
  return snow + 0.05 * pow(1.0 - normal.z, 3.0) * vec3(0.6, 0.8, 1.0);
}

void main() {
  vec2 at = gl_FragCoord.xy / canvasSize;
  float radius = 0.455 * growth;
  vec2 off = (at - vec2(0.5, 0.035 + radius)) / radius;
  mat2 turn = mat2(cos(angle), sin(angle), -sin(angle), cos(angle));
  float detail = 2.2 + 4.6 * growth;
  float rim = 1.0 + 0.050 * (bumps(vec3(turn * normalize(off + 1e-5), 0.0) * detail + 9.0) - 0.5);
  float fromCenter = length(off) / rim;
  float pixel = 1.4 / (radius * canvasSize.x);
  float cover = 1.0 - smoothstep(1.0 - pixel, 1.0 + pixel, fromCenter);

  gl_FragColor = groundShadow(at, radius);
  if (cover <= 0.0) return;
  float inside = min(fromCenter, 0.999);
  vec3 normal = vec3(off / rim * (inside / max(fromCenter, 1e-4)), sqrt(1.0 - inside * inside));
  gl_FragColor = mix(gl_FragColor, vec4(litSnow(normal, turn, detail), 1.0), cover);
}
