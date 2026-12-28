import { desktopWalk } from './desktop-walk.js';
import { pose } from './motion.js';
import { dress, film, look } from './pose-film.js';
import { bridge, snapshot } from './pose-bridge.js';
import { curve, tau } from './shape.js';

const { sin, exp } = Math;
const pair = (paw) => [paw, [...paw]];
const stand = {
  hip: [0.925, -0.5, -0.07], chest: [0.969, 0.49, 0.03], arch: 0.01,
  fore: pair([0.316, 0, 0.598, 0, 0]), hind: pair([0.329, 0, -0.36, 0, 1.13]),
  head: [-0.07, 0.4, 0.36], look: look(0.02, -0.54, 0),
  fright: 0, flutter: 0, squint: 0, eyes: [0, 0], bell: [0, 0], tail: [0.21, 0.5, 0.9, 1.2, 1.5, 0.12, 0.12, 0.12],
};

// Snow comes down beside her. Seated, she shoots up and backwards, lands low and wide, and stares at it.
// The app moves the root back by up to `shyTime.back` points between `off` and `down`.
export const shyTracks = { shy: 105 };
export const shyTime = { end: 2600, off: 130, down: 420, back: 62 };
const seat = {
  hip: [0.619, -0.425, -0.26], chest: [1.04, 0.312, -0.958], arch: -0.03,
  fore: pair([0.353, 0, 0.579, 0, 0]), hind: pair([0.403, 0, 0.096, 0, 0.13]),
  head: [-0.085, 0.264, 0.43], look: look(-0.075, -0.753, 0.046),
  fright: 0, flutter: 0, squint: 0, eyes: [0, 0], bell: [0, 0], tail: [-0.5, -0.12, 0.3, 0.62, 0.86, 0.5, 0.42, 0.33],
};
const low = {
  hip: [0.66, -0.47, 0.04], chest: [0.62, 0.48, 0.1], arch: 0.07,
  fore: stand.fore, hind: pair([0.329, 0, -0.36, 0, 0.62]),
  head: [-0.06, 0.38, 0.38], look: look(-0.02, -0.36, 0.04), fright: 1, tail: [-0.1, 0.02, 0.2, 0.42, 0.6, 0.12, 0.12, 0.12],
};
const hop = film([
  [0, seat],
  [70, { hip: [0.6, -0.44, -0.22], chest: [1.025, 0.24, -0.8], head: [-0.075, 0.36, 0.3], look: look(-0.05, -0.42, 0.05), fright: 0.8, tail: [-0.45, -0.05, 0.35, 0.7, 0.9, 0.4, 0.35, 0.3] }],
  [shyTime.off, { hip: [0.93, -0.36, -0.42], chest: [1.36, 0.2, -0.62], arch: 0.02, head: [-0.07, 0.4, 0.3], fright: 1,
    fore: [[0.31, 0.5, 0.74, 0.5, 0.4], [0.28, 0.62, 0.8, 0.5, 0.4]], hind: pair([0.403, 0, 0.096, 0, 1.05]) }],
  [275, { hip: [1.42, -0.42, -0.02], chest: [1.62, 0.4, -0.16], arch: 0.13, head: [-0.06, 0.38, 0.36], look: look(0.06, -0.4, 0.05), flutter: 0.1,
    fore: [[0.28, 1.0, 0.74, 0.6, 0.4], [0.24, 1.12, 0.84, 0.45, 0.4]], hind: pair([0.34, 0.68, -0.06, 0.8, 0.85]),
    tail: [0.4, 0.82, 1.28, 1.5, 1.5, 0.12, 0.12, 0.12] }],
  [shyTime.down, { hip: [0.86, -0.47, 0.06], chest: [1.06, 0.46, -0.03], arch: 0.1, look: look(0.02, -0.38, 0.05), flutter: 0,
    fore: [[0.31, 0.2, 0.62, 0.2, 0.2], [0.3, 0.26, 0.66, 0.2, 0.2]], hind: pair([0.329, 0, -0.36, 0, 0.9]) }],
  [490, { chest: [0.82, 0.47, 0.06], hip: [0.72, -0.47, 0.06], fore: stand.fore, hind: pair([0.329, 0, -0.36, 0, 0.72]), tail: [0.3, 0.55, 0.8, 0.95, 1, 0.12, 0.12, 0.12] }],
  [620, low],
  [1000, { head: [-0.06, 0.41, 0.35], look: look(-0.06, -0.38, 0.05), fright: 0.7 }],
  [1350, { hip: [0.67, -0.47, 0.03], chest: [0.65, 0.48, 0.08], head: [-0.07, 0.42, 0.36], look: look(-0.08, -0.4, 0.09), fright: 0.45, tail: [-0.05, 0.1, 0.35, 0.6, 0.8, 0.12, 0.16, 0.24] }],
  [1700, { look: look(-0.05, -0.42, 0.06), fright: 0.3, tail: [0, 0.15, 0.4, 0.65, 0.85, 0.12, 0.08, 0.02] }],
  [2300, { ...stand, fright: 0.1, look: look(-0.02, -0.46, 0.03) }],
  [shyTime.end, stand],
]);

export function desktopShy(cat, u) {
  const ms = u * shyTime.end;
  if (u >= 1) return void desktopWalk(cat, 'stand', 0);
  // Out of the pose she sits in at the start, into the one she stands in at the end.
  if (ms < 1300) pose(cat, 0); else desktopWalk(cat, 'stand', 0);
  if (u === 0) return;
  const other = snapshot(cat);
  const p = hop(ms);
  // The low crouch trembles once and dies away.
  const s = (ms - 520) / 1000;
  if (s > 0 && s < 0.5) p.chest = [p.chest[0] + 0.012 * sin(tau * 9 * s) * exp(-7 * s), p.chest[1], p.chest[2]];
  dress(cat, p);
  bridge(cat, other, ms < 1300 ? curve(0, 80, ms) : curve(shyTime.end, 2250, ms));
}
