// Both forepaws against a snowball as tall as the cat. Three heaves, and it stays where it was.
import { pose } from './motion.js';
import { blend, dress, film, look } from './pose-film.js';
import { bridge, snapshot } from './pose-bridge.js';
import { curve, tau } from './shape.js';

// She leans across the gap she stopped at, or sits up against a ball that touches her.
export const shoveTracks = { shove: 226, shoveNear: 226 };
// Milliseconds. CatTiming::strain() pushes the ball along with these heaves.
export const shoveTime = {
  end: 5400,
  touch: 880,
  heaves: [[920, 1240, 1300, 1620, 0.8], [1680, 2020, 2100, 2420, 0.9], [2480, 2920, 3520, 3760, 1]],
  down: 3760,
};
const { sin } = Math;

export const strain = (ms) =>
  shoveTime.heaves.reduce((sum, [a, b, c, d, force]) => sum + force * curve(a, b, ms) * (1 - curve(c, d, ms)), 0);

const pair = (paw, other = {}) => [paw, Object.assign([...paw], other)];
const seat = {
  hip: [0.619, -0.425, -0.26], chest: [1.083, 0.312, -0.958], arch: -0.03,
  fore: pair([0.353, 0, 0.579, 0, 0]), hind: pair([0.403, 0, 0.096, 0, 0.13]),
  head: [-0.085, 0.264, 0.43], look: look(-0.075, -0.753, 0.046),
  fright: 0, flutter: 0, squint: 0, eyes: [0, 0], bell: [0, 0], tail: [-0.5, -0.12, 0.3, 0.62, 0.86, 0.5, 0.42, 0.33],
};
// Elbows bent, then everything behind the paws.
const bent = {
  ...seat, arch: -0.02, head: [-0.07, 0.47, 0.24], look: look(-0.02, -0.42, 0.05), fright: 0.3,
  tail: [-0.72, -0.4, 0.06, 0.36, 0.6, 0.45, 0.4, 0.36],
};
const stretched = {
  arch: 0.03, head: [-0.07, 0.5, 0.03], look: look(-0.1, -0.5, 0.1), fright: 0.8,
  tail: [-0.95, -0.55, 0.12, 0.55, 0.9, 0.45, 0.4, 0.36],
};
const paws = (z, lift, tuck) => [[0.29, lift, z, -1.15, tuck], [0.22, lift + 0.35, z - 0.16, -1.05, tuck]];

const lean = { ...bent, hip: [0.8, 0.01, -0.36], chest: [1.28, 0.936, -0.92], fore: paws(2.056, 1.19, 0.3), hind: pair([0.403, 0, 0.096, 0.1, 0.5]) };
const near = { ...bent, hip: [0.69, -0.35, -0.33], chest: [1.28, 0.5, -0.95], fore: paws(1.62, 1.19, 0.3), hind: pair([0.403, 0, 0.096, 0.05, 0.32]) };
const far = {
  gather: lean,
  heave: { ...lean, ...stretched, hip: [0.94, 0.24, -0.54], chest: [1.31, 1.226, -0.82], fore: paws(2.276, 1.17, 0.05), hind: pair([0.403, 0, 0.096, 0.5, 1.1]) },
  up: film([
    [0, seat],
    [280, { hip: [0.64, -0.36, -0.25], chest: [1.13, 0.4, -0.96], look: look(0, -0.5, 0.04), fore: [[0.33, 0.36, 0.8, 0.6, 0.35], seat.fore[1]] }],
    [600, { hip: [0.72, -0.19, -0.31], chest: [1.24, 0.69, -0.94], head: [-0.07, 0.42, 0.28], fore: [[0.29, 1.14, 1.78, -1.05, 0.33], [0.32, 0.4, 1, 0.6, 0.35]], tail: lean.tail }],
    [shoveTime.touch, lean],
  ]),
  // It rolled back. She comes down on her forepaws, sits back and looks at it, with her head to one side.
  down: film([
    [shoveTime.down, lean],
    [4000, { hip: [0.73, -0.15, -0.31], chest: [1.2, 0.72, -0.94], head: [-0.07, 0.42, 0.28], look: look(0.04, -0.4, 0.05), fright: 0.2,
      fore: [[0.31, 0.5, 1.3, 0.1, 0.35], [0.26, 1.2, 1.66, -0.8, 0.3]], hind: pair([0.403, 0, 0.096, 0, 0.27]) }],
    [4240, { hip: [0.66, -0.32, -0.26], chest: [1.1, 0.47, -0.95], head: [-0.08, 0.32, 0.38], look: look(0.04, -0.42, 0.06), fright: 0,
      fore: [[0.35, 0, 0.76, 0, 0], [0.33, 0.4, 1.02, 0.4, 0.35]], hind: seat.hind }],
    [4430, { hip: [0.63, -0.4, -0.26], chest: [1.08, 0.36, -0.955], fore: [[0.35, 0, 0.76, 0, 0], [0.35, 0, 0.72, 0, 0]] }],
    [4540, { hip: seat.hip, chest: seat.chest, look: look(-0.02, -0.42, 0.12), fore: [[0.352, 0.06, 0.67, 0.12, 0], [0.35, 0, 0.72, 0, 0]] }],
    [4650, { ...seat, look: look(-0.04, -0.44, 0.24), fore: [seat.fore[0], [0.35, 0, 0.72, 0, 0]] }],
    [4760, { look: look(-0.05, -0.46, 0.3), fore: [seat.fore[0], [0.352, 0.05, 0.65, 0.12, 0]] }],
    [4870, { fore: seat.fore }],
    [5060, { look: look(-0.05, -0.48, 0.3) }],
    [shoveTime.end, seat],
  ]),
};
const close = {
  gather: near,
  heave: { ...near, ...stretched, hip: [0.92, -0.1, -0.52], chest: [1.31, 0.79, -0.82], fore: paws(1.84, 1.17, 0.05), hind: pair([0.403, 0, 0.096, 0.42, 0.95]) },
  up: film([
    [0, seat],
    [280, { hip: [0.63, -0.42, -0.24], chest: [1.13, 0.33, -0.96], look: look(0, -0.5, 0.04), fore: [[0.33, 0.36, 0.72, 0.6, 0.35], seat.fore[1]] }],
    [600, { hip: [0.67, -0.38, -0.3], chest: [1.24, 0.44, -0.95], head: [-0.07, 0.42, 0.28], fore: [near.fore[0], [0.32, 0.4, 0.78, 0.6, 0.35]], tail: near.tail }],
    [shoveTime.touch, near],
  ]),
  down: film([
    [shoveTime.down, near],
    [4000, { hip: [0.67, -0.38, -0.3], chest: [1.21, 0.4, -0.95], head: [-0.07, 0.42, 0.28], look: look(0.04, -0.4, 0.05), fright: 0.2,
      fore: [[0.31, 0.55, 1.02, 0.1, 0.35], [0.26, 1.25, 1.32, -0.8, 0.3]], hind: pair([0.403, 0, 0.096, 0, 0.25]) }],
    [4250, { hip: [0.63, -0.42, -0.25], chest: [1.11, 0.33, -0.96], head: [-0.08, 0.3, 0.4], look: look(0.04, -0.42, 0.06), fright: 0,
      fore: [seat.fore[0], [0.33, 0.4, 0.8, 0.4, 0.35]], hind: seat.hind }],
    [4480, { ...seat, look: look(-0.02, -0.42, 0.12) }],
    [4760, { look: look(-0.05, -0.46, 0.3) }],
    [5060, { look: look(-0.05, -0.48, 0.3) }],
    [shoveTime.end, seat],
  ]),
};

export function desktopShove(cat, id, u) {
  const { gather, heave, up, down } = id === 'shove' ? far : close;
  const ms = u * shoveTime.end;
  pose(cat, 0);
  if (u === 0 || u === 1) return;
  const start = snapshot(cat);
  if (ms < shoveTime.touch) dress(cat, up(ms));
  else if (ms > shoveTime.down) dress(cat, { ...down(ms), squint: curve(4820, 4880, ms) * curve(5020, 4930, ms) });
  else {
    const force = strain(ms);
    const shake = 0.014 * force * sin((tau * ms) / 118) * curve(2820, 3020, ms) * curve(3540, 3500, ms);
    const push = blend(gather, heave, force);
    push.chest[1] += shake;
    push.head[0] += 0.5 * shake;
    push.squint = curve(0.35, 0.85, force) * (ms < 1650 ? 0.45 : 1);
    dress(cat, push);
  }
  bridge(cat, start, curve(0, 260, ms) * curve(shoveTime.end, 5000, ms));
}
