import { fur as furMap, cheekFlow } from './fluff.js';
import * as T from 'three';
import { pi, tau, mix, curve, mesh, matte, surface, paint, shade, v } from './shape.js';

// Sections follow the original front and side drawings in cat.svg. Each
// row is [height, half width, forehead/muzzle, nape, widest point in Z].
// The crown and the bottom of the chin are offset in opposite directions.
// Eye, lip and nose placement use the same sections as the skin.
const H = 0.462,
  chin = -0.451;
const sectionKeys = [
  [chin, 0, 0.185, 0.185, 0.185],
  [-0.447, 0.171, 0.338, -0.07, 0.148],
  [-0.421, 0.376, 0.461, -0.27, 0.088],
  [-0.336, 0.569, 0.547, -0.387, 0.06],
  [-0.228, 0.688, 0.562, -0.515, 0.02],
  [-0.123, 0.703, 0.535, -0.539, 0.01],
  [-0.05, 0.683, 0.518, -0.536, 0.008],
  [0.073, 0.651, 0.515, -0.537, 0.004],
  [0.164, 0.621, 0.491, -0.514, 0],
  [0.315, 0.519, 0.438, -0.415, 0.008],
  [0.391, 0.419, 0.394, -0.31, 0.012],
  [0.45, 0.231, 0.262, -0.169, 0.031],
  [H, 0, 0.063, 0.063, 0.063],
];
const eyeX = 0.334,
  eyeY = -0.011;
const eyeW = 0.138,
  eyeH = 0.148;
const E = (x, y) => Math.exp(-x * x - y * y);

// Round the transitions without bulging beyond the control polygon.
function section(y) {
  let i = 1;
  while (i < sectionKeys.length - 1 && y > sectionKeys[i][0]) i++;
  const a = sectionKeys[i - 1],
    b = sectionKeys[i];
  const t = (y - a[0]) / (b[0] - a[0]);
  const near = t < 0.5 ? i - 1 : i;
  const lo = sectionKeys[near - 1],
    mid = sectionKeys[near],
    hi = sectionKeys[near + 1];
  if (!lo || !hi) return [1, 2, 3, 4].map((j) => mix(a[j], b[j], t));
  const radius = 0.49 * Math.min(mid[0] - lo[0], hi[0] - mid[0]);
  const f = Math.max(0, radius - Math.abs(y - mid[0])) ** 2 / (4 * radius);
  return [1, 2, 3, 4].map(
    (j) =>
      mix(a[j], b[j], t) + f * ((hi[j] - mid[j]) / (hi[0] - mid[0]) - (mid[j] - lo[j]) / (mid[0] - lo[0])),
  );
}
export function faceZ(x, y, front = 1, parts = section(y)) {
  const [w, brow, nape, center] = parts;
  const a = Math.abs(x);
  const u = Math.min(1, a / Math.max(1e-6, w));
  if (front < 0) return center + (nape - center) * Math.sqrt(1 - u * u);
  const z = center + (brow - center) * Math.sqrt(Math.max(0, 1 - u ** 2.29));
  const nose = 0.093 * E(x / 0.13, (y + 0.136) / 0.118);
  const pads = 0.054 * E((a - 0.09) / 0.137, (y + 0.205) / 0.095);
  const chinPad = 0.036 * E(x / 0.22, (y + 0.254) / 0.109);
  const cheek = 0.019 * E((a - 0.418) / 0.196, (y + 0.221) / 0.123);
  const orbit = 0.014 * E((a - eyeX) / eyeW, (y - eyeY) / eyeH);
  return z + (nose + pads + chinPad + cheek - orbit) * curve(1, 0.73, u) * curve(0.0, 0.05, w);
}
function skull(u, t, parts = section(mix(chin, H, t)), ruffScale = 1) {
  const a = tau * (u - 0.5),
    y = mix(chin, H, t);
  const x = parts[0] * Math.sin(a);
  const z = faceZ(x, y, Math.cos(a), parts);
  // Only the sides of the cheeks carry the two tufts. They taper away
  // well before reaching the face so the eyelids stay on their sockets.
  const side = curve(0.525, 0.697, Math.abs(x)) * curve(0.46, -0.04, z) * curve(-0.308, -0.013, z);
  const ruff =
    ruffScale *
    (0.086 * E((y + 0.071) / 0.08, 0) +
      0.061 * E((y + 0.215) / 0.063, 0) -
      0.046 * E((y + 0.151) / 0.039, 0));
  // Broaden into the base of the neck below the occiput. This is
  // confined to the rear midline and never shifts the face or ear tips.
  return [
    x + Math.sign(x) * ruff * side,
    y,
    z - 0.107 * E((y + 0.279) / 0.165, x / 0.413) * curve(-0.15, -0.471, z),
  ];
}

const furHeight = 768;
const rings = Array.from({ length: furHeight }, (_, j) => section(mix(chin, H, (j + 0.5) / furHeight)));
function furUV(u, t, colors) {
  const [base, crown, light, glow, highlight, shadow, cheekLight] = colors.face;
  const [xx, y, z] = skull(u, t, rings[Math.floor(t * furHeight)]);
  const x = Math.abs(xx);
  const az = Math.abs((u - 0.5) * tau);
  let c = shade(base, crown, curve(-0.37, 0.484, y));
  c = shade(c, light, curve(0.469, 0.156, x) * curve(-0.17, 0.4, y) * curve(0.1, 0.4, z) * 0.83);
  c = shade(c, glow, 0.56 * E((az - 0.67) / 0.37, (y - 0.215) / 0.169));
  // Light and dark planes echo the warm brow and cream cheek markings of the drawing.
  const ridge = y - 0.219 - 0.33 * (0.531 - x);
  c = shade(
    c,
    highlight,
    0.52 * curve(-0.014, 0.04, ridge) * curve(0.68, 0.234, az) * curve(0.47, 0.305, y),
  );
  c = shade(c, shadow, 0.46 * curve(0.14, 0.43, xx - 0.33 * y) * curve(0.53, 0.22, y));
  c = shade(
    c,
    cheekLight,
    0.48 *
      curve(-0.045, 0.012, y - 0.109 + 0.32 * (x - 0.465)) *
      curve(0.62, 0.133, x) *
      curve(0.34, 0.12, y),
  );
  const cinnamon = shade(colors.temple[0], colors.temple[1], curve(-0.04, 0.48, y));
  // Pigment follows the brow and continues around the crown. Curved
  // tapers use physical arc depth, keeping three distinct roots.
  const h = y + 0.106 * (0.535 - z);
  if (h > 0.2 && z > -0.189) {
    const w = curve(0.201, 0.475, h);
    const center = x - 0.094 * w ** 0.78;
    const side = Math.abs(x - (0.193 + 0.117 * w)) - 0.095 * w ** 0.73;
    const edge = curve(0.02, -0.004, Math.min(center, side));
    const m = x < 0.145 ? h - 0.203 : h - 0.242 - (x - 0.236) * 0.62;
    c = shade(c, cinnamon, colors.markings * edge * curve(-0.008, 0.013, m) * curve(-0.189, 0.044, z));
  }
  if (z < 0) {
    const w = curve(0.51, -0.018, y);
    const ridge = Math.abs(az - (2.46 + 0.306 * w));
    const end = curve(-0.045, 0.254, y);
    c = shade(
      c,
      cinnamon,
      colors.markings *
        curve(0.16 * end + 0.052, 0.135 * end - 0.016, ridge) *
        end *
        curve(-0.055, -0.262, z) *
        0.86,
    );
  }
  const k = curve(0.78, 1.78, az);
  for (let j = 0; j < 2; j++) {
    const center = (j ? -0.155 : -0.012) + k * (j ? -0.031 : 0.043);
    const end = curve(j ? 2.54 : 2.5, 1.856, az);
    const width = 0.078 * k ** 0.76 * end ** 0.628;
    const edge = curve(width + 0.012, width - 0.014, Math.abs(y - center + 0.053 * (1 - end)));
    c = shade(c, cinnamon, colors.markings * edge * curve(0.793, 0.888, az) * curve(0.0, 0.469, end));
  }
  const cover =
    -0.011 -
    0.137 * Math.min(1, (Math.sqrt(x * x + 0.0018) - 0.042) / 0.196) +
    0.042 * curve(0.207, 0.413, x) -
    0.085 * curve(0.41, 0.649, x);
  const wing = 0.652 + 1.21 * Math.min(0, y + 0.215);
  const bib =
    curve(cover + 0.018, cover - 0.018, y) * curve(wing + 0.016, wing - 0.016, x) * curve(-0.07, 0.154, z);
  const jawLine = y + 0.305 + 0.23 * x;
  let milk = shade(colors.muzzle[0], colors.muzzle[1], curve(0.254, 0.12, x));
  milk = shade(milk, colors.muzzle[2], 0.62 * curve(0.024, -0.115, jawLine));
  c = shade(c, milk, bib);
  if (z > 0) {
    const cheek = curve(1.42, 0.52, Math.abs(x - 0.454) / 0.1 + Math.abs(y + 0.167) / 0.048);
    c = shade(c, [255, 118, 122], Math.min(colors.cheek, colors.cheek * (0.802 / 0.71) * cheek));
    const warm = E((x - eyeX) / (eyeW * 1.24), (y - eyeY) / 0.204);
    c = shade(c, colors.eyeShade, 0.172 * warm);
    const arch = E((x - 0.353) / 0.096, (y - 0.226 + 0.32 * (x - 0.353)) / 0.025);
    c = shade(c, colors.brow, 0.12 * arch);
  }
  return c;
}

// Reproject the distinctive five-sided catchlight and blue lower crescent
// of cat-puppet-eye from cat.svg onto each separately animated eye.
const glint = [
  [-1.8, -1.5],
  [-0.8, -2.2],
  [0.4, -1.3],
  [-0.3, -0.1],
  [-1.6, -0.3],
];
function irisMap(u, v, sign, colors) {
  const [base, bottom, shine, lit, dim] = colors.iris;
  const x = 2 * u - 1,
    y = 2 * v - 1;
  const r = Math.hypot(x, y);
  let c = shade(base, bottom, curve(0.44, -1.17, y));
  const rim = curve(0.56, 1.09, (-x + y) * 0.71);
  c = shade(c, shine, rim * 0.85);
  const dist = Math.hypot(x + 0.065 * sign, y - 0.226);
  const iris = colors.amber
    ? curve(0.702, 0.778, dist) * curve(0.989, 0.895, r)
    : curve(0.846, 0.893, dist) * curve(0.909, 0.812, r);
  if (colors.amber) {
    const ring = shade([99, 48, 33], [238, 159, 87], curve(0.615, 0.8, r) * curve(0.99, 0.82, r));
    c = shade(c, ring, curve(0.59, 0.688, r) * curve(0.998, 0.934, r));
  }
  c = shade(c, shade(lit, dim, u), iris * 0.83);
  c = shade(c, [7, 17, 35], curve(0.8, 0.68, Math.hypot(x + 0.076 * sign, y - 0.116)) * 0.77);
  c = shade(c, [194, 222, 241], 0.16 * E((x + 0.287) / 0.55, (y - 0.388) / 0.43));
  let cut = 5;
  for (let i = 0; i < 5; i++) {
    const [x0, y0] = glint[i],
      [x1, y1] = glint[(i + 1) % 5];
    cut = Math.min(
      cut,
      ((x1 - x0) * (-2.95 * y - y0) - (y1 - y0) * (2.79 * x - x0)) / Math.hypot(x1 - x0, y1 - y0),
    );
  }
  const glow = Math.hypot(x + 0.273, y - 0.36);
  c = shade(c, [191, 218, 236], 0.32 * E((x + 0.294) / 0.412, (y - 0.39) / 0.36));
  cut = 0.69 * cut + 0.31 * (1.01 - 2.78 * glow);
  c = shade(c, [237, 249, 255], curve(0.095, 0.054, Math.hypot(x - 0.115, y - 0.536)) * 0.51);
  c = shade(c, [241, 251, 255], curve(0.075, 0.04, Math.hypot(x - 0.44, y + 0.45)) * 0.35);
  return shade(c, [250, 253, 255], curve(-0.088, 0.094, cut));
}

function eye(head, sign, iris, colors) {
  const base = eyeX * sign;
  // The gaze can lead the head by a few frames, independently of the lids.
  const gaze = new T.Vector2();
  // Clip the iris with the moving lid instead of squeezing the glint flat.
  iris.onBeforeCompile = (shader) => {
    shader.uniforms.socket = { value: new T.Vector4(base, eyeY, eyeW, eyeH) };
    shader.uniforms.gaze = { value: gaze };
    shader.vertexShader =
      'uniform vec4 socket; uniform vec2 gaze;\n' +
      shader.vertexShader.replace(
        '#include <project_vertex>',
        'vMapUv=mix(vMapUv,vec2(.5)+.5*(transformed.xy-socket.xy)/socket.zw,.48)-gaze;\n#include <project_vertex>',
      );
  };
  const lid = colors.amber
    ? paint(
        'Lid sheen',
        64,
        64,
        (u, t) =>
          shade(
            [11, 12, 24],
            [133, 155, 194],
            0.85 * curve(0.69, 0.97, Math.cos(t * tau)) * Math.sin(pi * u) ** 0.55,
          ),
        true,
      )
    : matte(colors.lid);
  function eyeCap(u, t, key) {
    const a = 2 * u - 1,
      b = Math.pow(Math.max(0, 1 - Math.abs(a) ** 2.34), 1 / 2.34);
    const x = base + eyeW * a * (key === 2 ? 0.92 : 1);
    const k = 0.005 * sign * a;
    const lower = key === 0 ? -eyeH * b : key === 1 ? -0.095 * b : 0.016 - 0.078 * (1 - a * a);
    const upper =
      key === 0
        ? eyeH * b
        : key === 1
          ? 0.09 * b - 0.023 * b * b - 0.002 * sign * a * b
          : lower + 0.002 * b;
    const y = eyeY + mix(lower, upper, t) + k;
    const depth = [0.034, 0.02, 0][key] * 4 * t * (1 - t) * b * b;
    return [x, y, faceZ(x, y) + (key === 2 ? 0.003 : 0.009) + depth];
  }
  function rim(u, t, key) {
    const [x, y, z] = eyeCap(u, 1, key);
    const r = [0.003, 0.009, 0.04][key] * Math.sin(u * pi) ** 0.72;
    const edgeY = y + r * Math.cos(t * tau);
    const edgeZ = r * Math.sin(t * tau);
    // A closed lid is a thin fold along the socket. Its broad front
    // silhouette should not extend past the bridge in a side view.
    if (key === 2) return [x, edgeY, faceZ(x, edgeY) + 0.005 + 0.161 * edgeZ];
    return [x, edgeY, z + 0.004 + edgeZ];
  }
  const targets = [];
  for (const [name, fn, m, h] of [
    ['Eye', eyeCap, iris, 38],
    ['Eyelid', rim, lid, 10],
  ]) {
    const g = surface(56, h, (u, t) => fn(u, t, 0), name === 'Eyelid');
    if (name === 'Eye') {
      // A round pupil on the domed iris, independent of the edge profile.
      const uv = g.attributes.uv;
      for (let j = 0; j < uv.count; j++) {
        const x = uv.getX(j) * 2 - 1;
        uv.setY(j, 0.5 + (uv.getY(j) - 0.5) * Math.sqrt(Math.max(0, 1 - x * x)));
      }
    }
    for (const i of [1, 2]) {
      const pos = [];
      for (let j = 0; j <= h; j++) for (let k = 0; k <= 56; k++) pos.push(...fn(k / 56, j / h, i));
      const a = new T.Float32BufferAttribute(pos, 3);
      a.name = i === 1 ? 'Drowsy' : 'Closed';
      g.morphAttributes.position ??= [];
      g.morphAttributes.position.push(a);
    }
    const obj = mesh(head, name + (sign < 0 ? 'R' : 'L'), g, m);
    obj.castShadow = false;
    targets.push(obj);
  }
  return { targets, gaze };
}

function earShell(ear, side, colors) {
  const section = (u, t, back = false) => {
    const a = 2 * u - 1;
    const center = -0.193 + 0.333 * t ** 0.79;
    const width = 0.376 * (1 - 0.546 * t) * Math.sqrt(1 - t ** 2.84) * (0.43 + 0.57 * curve(0, 0.56, t));
    const height = 0.534 * t - 0.193;
    const depth = Math.sqrt((1 - a * a) * (1 - t * t));
    const notch = 0.067 * E((a - 0.017) / 0.517, (t - 0.547) / 0.291);
    return [
      side * center + a * width,
      height,
      -0.044 * t + (back ? -0.138 - 0.079 * curve(0.81, 0.21, t) : 0.177 - notch) * depth,
    ];
  };
  const earFur = (t) => shade(colors.ear[0], colors.ear[1], curve(0.17, 0.919, t));
  const m = paint('Peony', 256, 256, (u, t) => {
    const a = Math.abs(2 * u - 1);
    const hollow =
      curve(0.26, 0.37, t) * curve(0.912, 0.823, t) * curve(0.793 - 0.228 * t, 0.657 - 0.214 * t, a);
    const blush = shade([124, 45, 30], [255, 145, 145], curve(0.207, 0.8, t + 0.077 * a));
    return shade(earFur(t), blush, hollow);
  });
  // Concentrate samples near the rim and tip. Keep the painted markings
  // in the original coordinates, and soften the fold at the temple.
  const shell = (back) => {
    const across = (u) => 0.5 - 0.5 * Math.cos(pi * u),
      along = (t) => Math.sin(0.5 * pi * t);
    const shape = surface(52, 44, (u, t) => section(across(u), along(t), back), back);
    const { uv, normal } = shape.attributes;
    const dir = v();
    for (let i = 0; i < uv.count; i++) {
      const t = along(uv.getY(i));
      uv.setXY(i, across(uv.getX(i)), t);
      dir.fromBufferAttribute(normal, i);
      dir.y = mix(dir.y, 0.51, 0.62 * curve(0.64, 0.277, t));
      normal.setXYZ(i, ...dir.normalize());
    }
    return shape;
  };
  mesh(ear, 'Inner', shell(false), m);
  mesh(
    ear,
    'Outer',
    shell(true),
    furMap(
      'Ear coat',
      256,
      256,
      (u, t) => earFur(t),
      () => -pi / 2,
    ),
  );
}

// Sections shrink along a curved centre line, not a cone stuck on the head.
function makeWhisker(parent, name, p0, p1, p2, r, m) {
  const path = new T.QuadraticBezierCurve3(v(...p0), v(...p1), v(...p2));
  const point = (u, t) => {
    const pos = path.getPoint(t);
    const dir = path.getTangent(t);
    const x = dir
        .clone()
        .cross(v(0, 0, 1))
        .normalize(),
      z = x.clone().cross(dir);
    const w = r * (1 - t) ** 0.79 * (1 + 0.45 * t);
    return [
      ...pos.addScaledVector(x, Math.cos(tau * u) * w).addScaledVector(z, Math.sin(tau * u) * w * 0.86),
    ];
  };
  const g = surface(14, 12, point, true, true);
  // Rotate about the follicle, including in a standalone GLB player.
  g.translate(-p0[0], -p0[1], -p0[2]);
  const obj = mesh(parent, name, g, m, ...p0);
  obj.castShadow = false;
  return obj;
}

function headSurface() {
  // Keep the outer tufts distinct in silhouette but light them as a
  // continuous coat. Deep folds in the normals read like dark seams.
  const skin = surface(176, 120, skull, false, true);
  const smooth = surface(176, 120, (u, t) => skull(u, t, undefined, 0.19), false, true);
  skin.setAttribute('normal', smooth.attributes.normal);
  return skin;
}
export function makeFace(head, ears, colors) {
  mesh(
    head,
    'Ginger',
    headSurface(),
    furMap(colors.name, 1536, furHeight, (u, t) => furUV(u, t, colors), cheekFlow),
  );
  const pair = [-1, 1].map((s) =>
    eye(
      head,
      s,
      paint('Iris', 256, 256, (u, t) => irisMap(u, t, s, colors), true),
      colors,
    ),
  );
  const whiskers = [[], []];
  const whisker = matte(colors.whiskers);
  const lips = matte(colors.mouth);
  // The original lip line has a round double arc under its little stem.
  // Follow the muzzle depth at every vertex instead of bridging the cheeks.
  const smile = surface(72, 8, (u, t) => {
    const x = 0.125 * (2 * u - 1);
    const d = Math.abs(x) / 0.125;
    const base = -0.193 - 0.032 * Math.sin(pi * d ** 1.06) - 0.004 * d ** 3;
    const height = 0.0227 * Math.sqrt(1 - d ** 8);
    const y = base + (2 * t - 1) * height;
    return [x, y, faceZ(x, y) + 0.006];
  });
  // The lip corners lift as the eyelids close. The centre stays attached
  // under the nose, and the relaxed arc follows the depth of the muzzle.
  const lifted = smile.attributes.position.clone();
  lifted.name = 'Content';
  for (let i = 0; i < lifted.count; i++) {
    const x = lifted.getX(i);
    const t = Math.abs(x) / 0.125;
    const xx = x * (1 + 0.084 * t);
    const y = lifted.getY(i) + 0.013 * t * t - 0.002 * Math.sin(pi * t);
    lifted.setXYZ(i, xx, y, faceZ(xx, y) + 0.006);
  }
  smile.morphAttributes.position = [lifted];
  const mouth = mesh(head, 'Smile', smile, lips);
  mouth.castShadow = false;
  mesh(
    head,
    'Stem',
    surface(8, 12, (u, t) => {
      const x = 0.019 * (2 * u - 1);
      const y = -0.214 + t * 0.085;
      return [x, y, faceZ(x, y) + 0.0065];
    }),
    lips,
  ).castShadow = false;
  for (let j = 0; j < 2; j++) {
    const side = j ? 1 : -1;
    earShell(ears[j], side, colors);
    for (let i = 0; i < 2; i++) {
      const y = -0.216 - i * 0.049,
        x = (0.483 - 0.031 * i) * side;
      const z = faceZ(x, y);
      const b = i * 0.099;
      whiskers[j].push(
        makeWhisker(
          head,
          'Whisker' + (side < 0 ? 'R' : 'L') + i,
          [x, y, z + 0.003],
          [side * 0.706, y + 0.076 - b * 0.59, 0.535],
          [side * (0.83 - 0.01 * i), y + 0.022 - b, 0.402],
          0.0027,
          whisker,
        ),
      );
    }
  }
  // One softly triangular nose, inset at the bridge. The highlight and
  // lower edge are part of its texture so they stay on it in profile.
  const root = faceZ(0, -0.12);
  const pink = paint('Rose', 256, 128, (u, t) => {
    const y = Math.sin(pi * (t - 0.5));
    const a = tau * (u - 0.5);
    const c = shade([139, 51, 65], [255, 137, 145], curve(-0.249, 0.077, y - 0.15 * Math.abs(Math.sin(a))));
    return shade(
      c,
      [255, 219, 211],
      0.95 * curve(1.1, 0.61, Math.hypot((a + 0.249) / 0.2, (y - 0.37) / 0.114)),
    );
  });
  const leather = surface(
    56,
    32,
    (u, t) => {
      const a = tau * (u - 0.5),
        b = pi * (t - 0.5);
      const y = Math.sin(b);
      const r = Math.cos(b);
      const x = 0.069 * (1 + 0.522 * y) * r * Math.sin(a);
      return [x, -0.124 + 0.046 * y, root - 0.008 - 0.028 * y + 0.054 * r * Math.cos(a)];
    },
    false,
    true,
  );
  mesh(head, 'Nose', leather, pink);
  return { eyes: pair.map((e) => e.targets), gaze: pair.map((e) => e.gaze), mouth, whiskers };
}
