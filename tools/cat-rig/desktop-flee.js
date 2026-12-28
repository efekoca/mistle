// Away from the snowplow: coil, bolt, gallop, leap at an upright edge, climb it and hang on.
// Everything is posed along the ground. The app turns the picture upright on the wall.
import { desktopStartle } from './desktop-startle.js';
import { desktopWalk } from './desktop-walk.js';
import { blend, dress, film, hermite, look } from './pose-film.js';
import { bridge, snapshot } from './pose-bridge.js';
import { curve, mix, pi, rad, tau } from './shape.js';

const { cos, sin, max, min } = Math;
const wrap = (t) => ((t % 1) + 1) % 1;
// Points on the desktop per model unit along the cat, on the 63° camera.
export const reach = 18 * sin(63 * rad);

// One bound of the gallop in model units.
export const bound = 90 / reach;

// Contact windows in one bound, near then far. The hind paws land almost together, the forepaws one after the other.
const holds = { hind: [[0, 0.2], [0.05, 0.25]], fore: [[0.55, 0.73], [0.43, 0.61]] };

// A hind paw between two holds of the gallop.
function swing(u, lift) {
  const z = hermite(-0.92, -1, 0.2, -1, u);
  const air = sin(pi * u), push = 1 - curve(0, 0.45, u);
  return [0.3 + 0.03 * air, lift * sin(pi * u ** 0.86), z, 0.9 * push - 0.25 * air, 0.78 - 0.78 * (z + 0.36) + 0.35 * push + 0.25 * air];
}

// Where a paw is under the body. On the ground it moves back as fast as the cat moves on.
function step(p, [on, off], [ahead, behind], lift, throwBack) {
  const down = off - on;
  const t = wrap(p - on);
  if (t <= down) return { z: ahead - (ahead - behind) * (t / down), y: 0, load: 1, u: t / down, air: 0 };
  const u = (t - down) / (1 - down);
  return { z: hermite(behind, -throwBack, ahead, -throwBack, u), y: lift * sin(pi * u ** 0.86), load: 0, u, air: sin(pi * u) };
}

export function gallop(p) {
  const wave = (at) => cos(tau * (p - at));
  // The back opens in the long flight and folds when the hind paws swing past the forepaws.
  const fold = -wave(0.34);
  const hip = [0.885 - 0.085 * wave(0.12), -0.5 + 0.1 * fold];
  const chest = [0.915 + 0.085 * wave(0.2), 0.5 - 0.07 * fold];
  const pitch = -Math.atan2(chest[0] - hip[0], chest[1] - hip[1]);
  const fore = holds.fore.map((hold) => {
    const { y, z, load, u, air } = step(p, hold, [0.92, -0.18], 0.36, 1.1);
    // Toes point down as they push off, then fold back under the wrist and open again to land.
    const toes = load ? 0.75 * curve(0.62, 1, u) : 0.75 - 0.75 * curve(0.1, 0.92, u) + 0.5 * sin(pi * u ** 0.8);
    return [0.27 - 0.03 * air, y, z, toes, 0.7 * air];
  });
  const hind = holds.hind.map(([on, off]) => {
    const t = wrap(p - on), down = off - on;
    if (t > down) return swing((t - down) / (1 - down), 0.3);
    const push = curve(0.45, 1, t / down), z = 0.2 - bound * t;
    return [0.3, 0, z, 0.9 * push, 0.78 - 0.78 * (z + 0.36) + 0.35 * push];
  });
  const plume = (u) => 0.3 * pitch + 0.02 + 0.52 * curve(0.05, 0.75, u) + (0.1 + 0.3 * u) * cos(tau * (p - 0.12 - 0.62 * u));
  return {
    hip: [...hip, pitch - 0.27 * fold - 0.03],
    chest: [...chest, pitch + 0.25 * fold + 0.03],
    arch: 0.075 * fold + 0.02,
    fore, hind,
    head: [-0.05, 0.35 - 0.65 * (chest[0] - 0.915), 0.48 + 0.04 * fold],
    look: look(0.06 + 0.25 * pitch, -0.4, 0.03),
    fright: 1, flutter: 0.06 * wave(0.6),
    bell: [0.3 * wave(0.75), 0.18 * wave(0.4)],
    tail: [...[0, 0.25, 0.5, 0.75, 1].map(plume), ...[0, 0.5, 1].map((u) => 0.12 + 0.1 * sin(tau * (p - 0.5 * u)))],
  };
}

const pair = (paw, other = {}) => [paw, Object.assign([...paw], other)];
const plume = (...pitch) => [...pitch, 0.12, 0.12, 0.12];

// The hind paws are under the chest and the weight is over them.
export const coil = {
  hip: [0.6, -0.36, -0.06], chest: [0.66, 0.42, 0.16], arch: 0.13,
  fore: pair([0.353, 0, 0.579, 0, 0.35]), hind: pair([0.403, 0, 0.096, 0, 0.42]),
  head: [-0.06, 0.38, 0.42], look: look(0, -0.42, 0.04),
  // The tail is over the rim of the Cozy Box if that is where it is.
  fright: 1, flutter: 0, bell: [0, 0], tail: plume(0.34, 0.34, 0.36, 0.42, 0.5),
};

// Seated, the flinch at the noise turns straight into the coil.
function alarm(cat, t) {
  desktopStartle(cat, 0.17 * curve(-0.05, 0.4, t));
  const start = snapshot(cat);
  if (!t) return;
  dress(cat, coil);
  bridge(cat, start, curve(0.22, 0.92, t));
}

// Standing, she ducks and draws both hind paws in with one quick hop.
const duck = film([
  [0, { ...coil, hip: [0.925, -0.5, -0.07], chest: [0.969, 0.49, 0.03], arch: 0.01,
    fore: pair([0.316, 0, 0.598, 0, 0]), hind: pair([0.329, 0, -0.36, 0, 1.13]),
    head: [-0.07, 0.4, 0.36], look: look(0.02, -0.54, 0), fright: 0.3, tail: plume(0.21, 0.5, 0.9, 1.2, 1.5) }],
  [0.3, { hip: [0.86, -0.5, 0.05], chest: [0.76, 0.42, 0.13], arch: 0.05, hind: pair([0.329, 0, -0.36, 0.2, 1.2]),
    head: [-0.06, 0.42, 0.36], look: look(-0.04, -0.46, 0.03), fright: 1, tail: plume(0.3, 0.5, 0.75, 0.9, 1) }],
  [0.5, { hip: [0.84, -0.44, 0.12], chest: [0.7, 0.41, 0.17], arch: 0.12, hind: pair([0.36, 0.13, -0.12, 0.25, 0.9]) }],
  [0.72, { hip: [0.66, -0.38, -0.02], chest: [0.68, 0.42, 0.16], arch: 0.14, hind: coil.hind }],
  [1, coil],
]);

function alarmStanding(cat, t) {
  desktopWalk(cat, 'stand', 0);
  const start = snapshot(cat);
  if (!t) return;
  dress(cat, duck(t));
  bridge(cat, start, curve(0, 0.3, t));
}

// She hops around, front view at the top. The way down is stored backwards, like the calm turn's.
const aloft = {
  hip: [1.12, -0.42, 0.05], chest: [1.24, 0.4, 0.02], arch: 0.12,
  fore: pair([0.25, 0.46, 0.44, 0.7, 0.4]), hind: pair([0.33, 0.36, -0.28, 0.7, 0.9]),
  head: [0, 0.36, 0.44], look: look(-0.06, 0, 0),
  fright: 1, flutter: 0.1, bell: [-0.2, 0], tail: [0.5, 0.75, 0.85, 0.8, 0.6, 0, 0, 0],
};
const spins = {
  spin: film([
    [0, coil],
    [0.28, { hip: [0.76, -0.4, -0.1], chest: [0.92, 0.38, -0.14], arch: 0.07, head: [-0.05, 0.38, 0.42], look: look(-0.06, -0.62, 0.05),
      fore: pair([0.33, 0.05, 0.56, 0.35, 0.35]), hind: pair([0.4, 0, 0.09, 0.35, 0.75]) }],
    [0.52, { hip: [0.97, -0.42, -0.08], chest: [1.13, 0.38, -0.12], arch: 0.05, look: look(-0.07, -0.44, 0.03),
      fore: pair([0.29, 0.3, 0.48, 0.65, 0.38]), hind: pair([0.37, 0.08, -0.08, 0.85, 0.95]) }],
    [1, aloft],
  ]),
  spinOut: film([
    [0, coil],
    [0.3, { hip: [0.55, -0.37, -0.03], chest: [0.61, 0.42, 0.15], arch: 0.14, flutter: 0.03, tail: plume(0, 0.2, 0.36, 0.46, 0.5) }],
    [0.46, { hip: [0.68, -0.39, 0.02], chest: [0.73, 0.41, 0.12], arch: 0.11, look: look(-0.02, -0.34, 0.03) }],
    [0.58, { hip: [0.84, -0.41, 0.05], chest: [0.88, 0.4, 0.08], arch: 0.1, hind: pair([0.39, 0.05, 0.02, 0.2, 0.7]) }],
    [0.74, { hip: [1.01, -0.42, 0.06], chest: [1.06, 0.4, 0.05], arch: 0.1, fore: pair([0.31, 0.16, 0.54, 0.2, 0.3]),
      hind: pair([0.36, 0.2, -0.12, 0.45, 0.85]), tail: [0.4, 0.66, 0.78, 0.76, 0.62, 0.05, 0.05, 0.05] }],
    [1, aloft],
  ]),
};
const turned = (u) => 1 - 2 * curve(0.1, 0.9, 0.5 * u);

// The first bound starts from the coiled paws and joins the gallop in the air.
export const from = 0.0436;
function bolt(u) {
  const p = mix(from, 1, u);
  const run = gallop(p);
  const travel = bound * (p - from);
  const off = 0.225;
  const hind = coil.hind.map(([, , z], i) => {
    if (p <= off) return [mix(0.403, 0.3, curve(from, off, p)), 0, z - travel, 0.9 * curve(0.13, off, p), 0.42 + 0.75 * curve(from, off, p)];
    const t = (p - off) / (holds.hind[i][0] + 1 - off);
    return swing(t, 0.3);
  });
  const fore = coil.fore.map(([x, , z], i) => {
    const land = holds.fore[i][0], lift = from + (i ? 0 : 0.03);
    if (p >= land) return run.fore[i];
    const t = max(0, (p - lift) / (land - lift));
    return [mix(x, 0.27, curve(0, 0.6, t)), 0.36 * sin(pi * t ** 0.8), hermite(z - bound * (min(p, lift) - from), -0.5, 0.92, -0.8, t),
      0.5 * sin(pi * t ** 0.7), mix(0.35, 0.6 * sin(pi * t), curve(0, 0.3, t))];
  });
  const start = { ...coil, fore, hind };
  return { ...blend(start, run, curve(from, 0.34, p)), fore, hind };
}

// Up the edge in even strokes: the forepaws hold while the hind paws gather, then the hind legs push.
export const stroke = 26 / reach;
const climbed = (p) => p - (0.75 / tau) * (sin(tau * (p - 0.12)) + sin(tau * 0.12));
const grips = { hind: [[0.38, 0.9], [0.44, 0.94]], fore: [[0.86, 1.5], [0.78, 1.42]] };

export function climb(p) {
  const wave = (at) => cos(tau * (p - at));
  const grip = ([on, off], ahead, lift) => {
    const t = wrap(p - on), down = off - on;
    const slid = (d) => ahead - stroke * (climbed(on + d) - climbed(on));
    if (t <= down) return { z: slid(t), y: 0, u: t / down, air: 0 };
    const u = (t - down) / (1 - down);
    return { z: hermite(slid(down), -0.3, ahead, -0.2, u), y: lift * sin(pi * u ** 0.9), u, air: sin(pi * u) };
  };
  const gather = wave(0.22);
  const fore = grips.fore.map((hold, i) => {
    const { z, y, u, air } = grip(hold, 1.02, 0.24);
    return [0.34 + 0.02 * air, y, z, air ? 0.45 * sin(pi * u ** 0.8) : 0.3 * curve(0.8, 1, u), 0.3 * air - 0.35];
  });
  const hind = grips.hind.map((hold) => {
    const { z, y, u, air } = grip(hold, 0.06, 0.2);
    const push = air ? 1 - curve(0, 0.5, u) : curve(0.4, 1, u);
    return [0.4 + 0.03 * air, y, z, 0.6 * push - 0.1 * air, 0.62 - 0.5 * (z + 0.36) + 0.2 * push + 0.2 * air];
  });
  return {
    hip: [0.72 + 0.09 * gather, -0.44 + 0.1 * gather, 0.02 - 0.2 * gather],
    chest: [0.7 - 0.05 * wave(0.05), 0.47 - 0.05 * gather, 0.02 + 0.2 * gather],
    arch: 0.03 + 0.07 * gather,
    fore, hind,
    head: [-0.06, 0.4, 0.44], look: look(-0.12 - 0.05 * gather, -0.42, 0.04), eyes: [0, 0],
    fright: 0.9, flutter: 0.05 * wave(0.6),
    bell: [0.35 + 0.15 * wave(0.8), 0.1 * wave(0.4)],
    tail: [...[0, 0.25, 0.5, 0.75, 1].map((u) => 0.1 + 0.22 * u + (0.08 + 0.26 * u) * cos(tau * (p - 0.2 - 0.6 * u))), 0.1, 0.1, 0.1],
  };
}

// Off the hind paws, through the air and onto the edge with the forepaws first. Milliseconds.
const leapTime = { push: 120, grab: 300, end: 400 };
// How far the desktop has turned the picture.
const uprightAt = (ms) => 90 * curve(leapTime.push, 290, ms);
const pushed = (ms) => (18 / reach) * hermite(0, 2, 1, 0.67, min(1, ms / leapTime.push));

const start = gallop(0), hold = climb(0);
const flight = film([
  [0, start],
  [55, { hip: [0.76, -0.4, -0.34], chest: [1.1, 0.42, -0.5], arch: 0.1, head: [-0.05, 0.4, 0.42], look: look(-0.3, -0.42, 0.03),
    fore: [[0.24, 0.62, 0.5, 0.9, 0.6], [0.24, 0.7, 0.62, 0.8, 0.6]], tail: [-0.3, -0.35, -0.2, 0, 0.2, 0.12, 0.12, 0.12] }],
  [120, { hip: [0.98, -0.32, -0.72], chest: [1.66, 0.28, -0.92], arch: 0.02, head: [-0.05, 0.38, 0.46], look: look(-0.52, -0.42, 0.03),
    fore: [[0.26, 1.72, 0.94, -0.35, 0.3], [0.26, 1.9, 0.84, -0.4, 0.3]], tail: [-0.62, -0.72, -0.62, -0.4, -0.1, 0.12, 0.12, 0.12] }],
  [205, { hip: [1, -0.42, -0.42], chest: [1.34, 0.42, -0.36], arch: 0.01, look: look(-0.36, -0.42, 0.03),
    fore: [[0.29, 1, 1.12, 0.05, 0.1], [0.29, 1.08, 1.06, 0, 0.1]], hind: [[0.33, 0.62, -1.16, 0.9, 0.9], [0.33, 0.5, -1.06, 0.9, 0.9]],
    tail: [-0.3, -0.36, -0.34, -0.26, -0.1, 0.12, 0.12, 0.12] }],
  [300, { hip: [1.02, -0.5, -0.06], chest: [0.9, 0.46, 0.06], arch: 0, head: hold.head, look: look(-0.2, -0.42, 0.04), flutter: hold.flutter,
    fore: hold.fore.map(([x, , z]) => [x, 0, z, 0, -0.35]), hind: [[0.36, 0.72, -1.02, 0.8, 0.9], [0.36, 0.56, -0.98, 0.8, 0.9]],
    tail: [0.12, 0.05, -0.02, -0.05, -0.05, 0.1, 0.1, 0.1] }],
  [345, { hip: [0.88, -0.46, 0.02], chest: [0.62, 0.45, 0.1], arch: 0.03, fore: hold.fore, tail: [0.2, 0.3, 0.36, 0.36, 0.3, 0.1, 0.1, 0.1] }],
  [400, hold],
]);

function leap(u) {
  const ms = u * leapTime.end;
  const travel = pushed(ms);
  const pose = flight(ms);
  const run = gallop(travel / bound);
  const pose0 = blend(run, pose, curve(0, 60, ms));
  // Both hind paws hold the ground until the push ends. The far one is still about to land.
  const planted = [0.2, 0.2 + bound * holds.hind[1][0]].map((z, i) => {
    const push = curve(50, 120, ms);
    return blend(run.hind[i], [0.3, 0, z - travel, 0.95 * push, 0.5 + 0.95 * push], curve(0, 20, ms));
  });
  return { ...pose0, hind: ms <= leapTime.push ? planted : blend(planted, pose.hind, curve(leapTime.push, 205, ms)) };
}

export const fleeTracks = { alarm: 26, alarmStand: 16, spin: 13, spinOut: 13, bolt: 24, dash: 20, leap: 26, climb: 16 };

const poses = { ...spins, bolt, dash: gallop, leap, climb };

// Poses the cat and says how to show it: the camera's yaw, how far the desktop turns the picture nose up,
// how much of the shadow on the ground is left, and the share of the way this frame has covered.
export function desktopFlee(cat, id, u) {
  if (id === 'alarm') alarm(cat, u);
  else if (id === 'alarmStand') alarmStanding(cat, u);
  else dress(cat, poses[id](u));
  const ms = u * leapTime.end;
  switch (id) {
    case 'spin': case 'spinOut': return { az: -63 * turned(u), lightSide: curve(1, 0.3, u) };
    case 'leap': return { roll: uprightAt(ms), ground: curve(leapTime.push, 60, ms), travel: (pushed(ms) * reach) / 18 };
    case 'climb': return { roll: 90, ground: 0, travel: climbed(u) };
  }
  return {};
}
