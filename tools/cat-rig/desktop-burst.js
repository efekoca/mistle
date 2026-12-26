// Out of the Cozy Box at a run: a low leap over the rim from the coil that lands in the gallop.
import { bound, coil, gallop, reach } from './desktop-flee.js';
import { blend, dress, film, hermite, look } from './pose-film.js';
import { curve, mix } from './shape.js';

const { cos, sin, max, min } = Math;
const upward = 18;

// Milliseconds: the chest comes up, the hind legs throw, the far forepaw lands at that phase of the gallop.
export const at = { push: 90, off: 185, touch: 535, end: 721 };
const caught = 0.43;
// Points from the cushion to the lane.
export const way = { air: 108.7, rise: 16.9 };
const g = 1130 / upward;
const air = (at.touch - at.off) / 1000;

const pair = (paw, other = {}) => [paw, Object.assign([...paw], other)];
const plume = (...pitch) => [...pitch, 0.12, 0.12, 0.12];
const middleOf = ({ hip, chest }) => [(hip[1] + chest[1]) / 2, (hip[0] + chest[0]) / 2];

const coiled = middleOf(coil), reared = [0.14, 0.84], thrown = [0.72, 1.24], landed = [0.02, 1.08];
// How fast the middle of the trunk leaves the box and meets the ground, in units a second.
const vx = (way.air / reach + landed[0] - thrown[0]) / air;
const vy = (landed[1] - way.rise / upward - thrown[1]) / air + (g * air) / 2;
const lift = [3.2, 3.6];

function middle(ms) {
  const t = ms / 1000, push = (at.off - at.push) / 1000;
  if (ms <= at.push) return [0, 1].map((i) => hermite(coiled[i], 0, reared[i], (lift[i] * at.push) / 1000, ms / at.push));
  if (ms <= at.off) return [vx, vy].map((v, i) => hermite(reared[i], lift[i] * push, thrown[i], v * push, (ms - at.push) / (at.off - at.push)));
  const u = min(1, (ms - at.off) / (at.touch - at.off));
  return [0, 1].map((i) => mix(thrown[i], landed[i], u));
}

const phase = (ms) => mix(caught, 1, max(0, (ms - at.touch) / (at.end - at.touch)));

// trunk [nose up, length, fold], the paws in the air from the chest and the hips [side, up, along, toes, tuck or heel].
const keys = film([
  [0, { trunk: [0.08, 0.78, 1], fore: pair([0.34, -0.55, 0.16, 0.1, 0.4]), hind: pair([0.4, -0.5, 0.4, 0, 0.44]),
    head: coil.head, gaze: [0, -0.42, 0.04], tail: coil.tail, wind: 0, bell: [0, 0] }],
  [90, { trunk: [0.42, 0.84, 0.4], fore: pair([0.28, -0.42, 0.28, 0.8, 0.5], { 1: -0.36, 2: 0.34 }), gaze: [-0.2, -0.42, 0.03], tail: plume(0.46, 0.42, 0.42, 0.46, 0.52), bell: [-0.2, 0.05] }],
  [185, { trunk: [0.62, 0.98, -0.4], fore: pair([0.24, -0.28, 0.46, 0.75, 0.45], { 1: -0.2, 2: 0.54 }), hind: pair([0.31, -0.9, -0.2, 0.95, 1.45]),
    gaze: [-0.22, -0.42, 0.03], tail: plume(0.3, 0.2, 0.12, 0.14, 0.24), wind: 0.14, bell: [-0.3, 0.08] }],
  [255, { trunk: [0.46, 0.96, 0], fore: pair([0.24, -0.34, 0.5, 0.7, 0.4], { 1: -0.26, 2: 0.58 }), hind: pair([0.3, -0.5, -0.46, 1.1, 1.2], { 1: -0.42, 2: -0.4 }),
    gaze: [-0.1, -0.42, 0.03], tail: plume(0.12, 0.02, 0, 0.06, 0.18) }],
  [345, { trunk: [0.16, 0.9, 0.7], fore: pair([0.25, -0.46, 0.5, 0.5, 0.3], { 1: -0.4, 2: 0.56 }), hind: pair([0.31, -0.42, -0.04, 0.6, 0.85], { 1: -0.38, 2: 0.04 }),
    gaze: [0.08, -0.42, 0.03], tail: plume(0.16, 0.16, 0.22, 0.3, 0.4), wind: 0.08, bell: [0.2, -0.08] }],
  [445, { trunk: [-0.12, 0.9, 0.8], fore: pair([0.26, -0.62, 0.5, 0.2, 0.1], { 1: -0.56, 2: 0.54 }), hind: pair([0.32, -0.46, 0.2, 0.3, 0.6], { 1: -0.42, 2: 0.28 }),
    gaze: [0.14, -0.42, 0.03], tail: plume(0.4, 0.5, 0.56, 0.58, 0.56), bell: [0.35, -0.1] }],
  [535, { trunk: [-0.3, 0.94, 0.6], fore: pair([0.27, -0.76, 0.46, 0.1, 0]), hind: pair([0.32, -0.5, 0.3, 0.2, 0.5], { 1: -0.46, 2: 0.38 }),
    head: [-0.05, 0.38, 0.42], gaze: [0.06, -0.42, 0.03], tail: plume(0.55, 0.72, 0.8, 0.8, 0.74), wind: 0.12, bell: [0.3, 0] }],
]);

/** Where the picture stands, in points from the cushion on, and as far up from the lane. */
export function path(ms) {
  if (ms <= at.off) return [0, way.rise];
  if (ms >= at.touch) return [way.air + reach * bound * (phase(ms) - caught), 0];
  const u = (ms - at.off) / (at.touch - at.off);
  return [way.air * u, way.rise * (1 - u) + ((g * air * air) / 2) * upward * u * (1 - u)];
}

// A paw in the air, from the joint that carries it.
const free = ([side, up, along, toes, last], [y, z]) => [side, up + y - 0.117, along + z, toes, last];

function pose(ms) {
  const { trunk: [nose, length, fold], fore, hind, head, gaze, tail, wind, bell } = keys(ms);
  const [x, y] = middle(ms);
  const [dx, dy] = [(cos(nose) * length) / 2, (sin(nose) * length) / 2];
  const hip = [y - dy, x - dx], chest = [y + dy, x + dx];
  const planted = coil.hind.map(([side, , z]) => { const u = curve(40, at.off + 15, ms); return [mix(side, 0.31, u), 0, z, 0.9 * curve(0.3, 1, u), mix(0.42, 1.25, u)]; });
  return {
    ...coil,
    hip: [...hip, -nose - 0.27 * fold + 0.27], chest: [...chest, -nose + 0.25 * fold - 0.19], arch: 0.06 * fold + 0.03,
    fore: fore.map((p, i) => blend(coil.fore[i], free(p, chest), curve(15 * i, 75 + 15 * i, ms))),
    hind: ms <= at.off ? planted : hind.map((p) => free(p, hip)),
    head, look: look(...gaze), tail, flutter: wind, bell,
  };
}

// The forelegs take up the fall while the hind legs swing in under the body.
function landing(ms) {
  const run = gallop(phase(ms)), last = pose(at.touch);
  const t = (ms - at.touch) / 1000, down = 0.07, fall = vy - g * air;
  const sink = (from, low, to) => (t < down ? hermite(from, fall * down, low, 0, t / down) : mix(low, to, curve(down, (at.end - at.touch) / 1000, t)));
  const body = blend(last, run, curve(at.touch, at.end, ms));
  const hip = [sink(last.hip[0], 0.9, run.hip[0]), ...body.hip.slice(1)];
  return {
    ...body, hip,
    chest: [sink(last.chest[0], 0.72, run.chest[0]), ...body.chest.slice(1)],
    fore: run.fore.map((paw, i) => (i ? paw : blend(last.fore[0], paw, curve(at.touch, at.touch + 36, ms)))),
    hind: run.hind.map((paw, i) => blend(free(keys(at.touch).hind[i], hip), paw, curve(at.touch, at.end - 30, ms))),
  };
}

export const burstTracks = { burst: 44 };

export function desktopBurst(cat, u) {
  const ms = u * at.end;
  const p = ms <= at.touch ? pose(ms) : landing(ms);
  dress(cat, ms < 70 ? blend(coil, p, curve(0, 70, ms)) : p);
  return { path: path(ms), ground: ms < at.touch ? curve(at.off, at.off - 50, ms) : curve(at.touch - 20, at.touch + 60, ms) };
}
