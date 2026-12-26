// The Cozy Box: a look at it from afar, a real jump in, a calm look around, and out again.
// In between Kiri sits, lies and sleeps in it as anywhere else on the desktop.
import { desktopWalk } from './desktop-walk.js';
import { breatheSeated } from './desktop-idle.js';
import { pose as seated } from './motion.js';
import { dress, film, hermite, look } from './pose-film.js';
import { bridge, snapshot } from './pose-bridge.js';
import { curve, mix, rad, tau } from './shape.js';

const { cos, sin, max, min, round } = Math;
// Points on the desktop per model unit, along the cat and upwards.
const along = 18 * sin(63 * rad), upward = 18;

// Points from the middle of the box and up from the ground: where Kiri crouches, sits on the cushion and lands again.
export const place = { before: [-112, 0], seat: [5.5, 16.9], after: [98, 0] };
export const cushion = 7;

// Up behind the wall, its tip swept to one side.
const raised = (tip) => [0.42, 0.62, 0.74, 0.76, 0.7, 0.1, 0.1 + 0.3 * tip, 0.1 + tip];
const pair = (paw, other = {}) => [paw, Object.assign([...paw], other)];
const plume = (...pitch) => [...pitch, 0.12, 0.12, 0.12];
const mixed = (a, b, u) => a.map((n, i) => mix(n, b[i], u));
// Each part of the body has a film of its own: a key of one never holds another one still.
const together = (...films) => (t) => Object.assign({}, ...films.map((f) => f(t)));

const stand = {
  hip: [0.925, -0.5, -0.07], chest: [0.969, 0.49, 0.03], arch: 0.01,
  fore: pair([0.316, 0, 0.598, 0, 0]), hind: pair([0.329, 0, -0.36, 0, 1.13]),
  head: [-0.07, 0.4, 0.36], look: look(0.02, -0.54, 0), eyes: [0, 0], squint: 0,
  fright: 0, flutter: 0, bell: [0, 0], tail: plume(0.21, 0.5, 0.9, 1.2, 1.5),
};
// The hind paws under the belly, the weight over them, the eyes on the rim.
const crouch = {
  ...stand,
  hip: [0.617, -0.342, -0.06], chest: [0.663, 0.432, 0], arch: 0.09,
  fore: pair([0.34, 0, 0.6, 0, 0.35]), hind: pair([0.4, 0, 0.06, 0, 0.44]),
  head: [-0.06, 0.42, 0.4], look: look(-0.1, -0.46, 0.03), tail: plume(0.02, 0.1, 0.24, 0.4, 0.55),
};
// The same between the walls, the tail over the rim behind.
const boxed = { ...crouch, tail: plume(0.34, 0.34, 0.36, 0.42, 0.5) };
// Low in the cushion after the landing. The pitches are the ones that the jump ends with.
const hidden = {
  ...crouch,
  hip: [0.56, -0.357, -0.141], chest: [0.67, 0.417, -0.081],
  fore: pair([0.31, 0, 0.52, 0, 0.35]),
  head: [-0.06, 0.4, 0.4], look: look(-0.12, -0.52, 0.03), tail: raised(0.12),
};
const sitting = {
  ...stand,
  hip: [0.619, -0.425, -0.26], chest: [1.083, 0.312, -0.62], arch: 0.02,
  fore: pair([0.353, 0, 0.579, 0, 0]), hind: pair([0.403, 0, 0.096, 0, 0.42]),
  head: [-0.085, 0.38, 0.4], look: look(-0.075, -0.753, 0.046), tail: [-0.3, 0.1, 0.5, 0.75, 0.9, 0.1, 0.3, 0.6],
};
const pick = (pose, ...parts) => Object.fromEntries(parts.map((id) => [id, pose[id]]));

// The neck up to see into the box, the head down and up again to measure the jump, then the crouch. Milliseconds.
const peering = together(
  () => stand,
  film([
    [0, pick(stand, 'chest', 'arch')],
    [520, { chest: [1.05, 0.52, -0.1], arch: 0 }],
    [1300, { chest: [1.045, 0.522, -0.09] }],
    [1620, { chest: [0.96, 0.48, 0.02], arch: 0.04 }],
    [1860, { chest: [0.8, 0.455, 0.05], arch: 0.08 }],
    [2250, pick(crouch, 'chest', 'arch')],
  ]),
  film([
    [0, pick(stand, 'head', 'look')],
    [500, { head: [-0.07, 0.54, 0.42], look: look(-0.02, -0.42, 0.02) }],
    [900, { head: [-0.07, 0.46, 0.48], look: look(0.1, -0.42, 0.02) }],
    [1300, { head: [-0.07, 0.54, 0.42], look: look(-0.04, -0.42, 0.02) }],
    [2250, pick(crouch, 'head', 'look')],
  ]),
  film([
    [0, pick(stand, 'hip', 'hind')],
    [1300, {}],
    [1480, { hip: [0.9, -0.46, -0.02], hind: [[0.34, 0, -0.36, 0, 1.13], [0.36, 0.1, -0.12, 0.2, 0.85]] }],
    [1620, { hip: [0.82, -0.42, 0], hind: [[0.36, 0.02, -0.3, 0.3, 1.1], [0.4, 0, 0.06, 0, 0.62]] }],
    [1760, { hip: [0.74, -0.38, -0.02], hind: [[0.38, 0.1, -0.08, 0.2, 0.8], [0.4, 0, 0.06, 0, 0.55]] }],
    [1920, { hip: [0.66, -0.352, -0.04], hind: crouch.hind }],
    [2250, { hip: crouch.hip }],
  ]),
  film([[0, pick(stand, 'tail')], [600, { tail: plume(0.4, 0.75, 1.05, 1.3, 1.55) }], [1300, { tail: plume(0.42, 0.75, 1.03, 1.26, 1.5) }], [2250, { tail: crouch.tail }]]),
  film([[0, pick(stand, 'fore')], [1500, {}], [2150, { fore: crouch.fore }]]),
);

// A jump, in seconds: a wiggle in the crouch, the chest comes up, the hind legs throw, the forelegs catch.
// The span is in points, and so is the rise from one ground to the other as the desktop draws them.
// Between walls the tail is thrown over the rim behind the cat instead of down.
function jump({ wiggle, span, rise, rest, settle, air, push = 0.13, first = crouch, walled = 0 }) {
  const time = { rear: 0.16, push, air, absorb: 0.14 };
  const at = { rear: wiggle };
  at.push = at.rear + time.rear; at.off = at.push + time.push; at.touch = at.off + time.air;
  at.still = at.touch + time.absorb; at.end = at.still + settle;
  const far = span / along, up = rise / upward, g = 1130 / upward;
  const coiled = [0.045, 0.64], reared = [0.15, 0.8], lift = [1.4, 2.4], thrown = [0.64, 1.44];
  const caught = [far - 0.24, 1.18 + up], low = [far + 0.03, 0.59 + up];
  const calm = [far + (rest.hip[1] + rest.chest[1]) / 2, (rest.hip[0] + rest.chest[0]) / 2 + up];
  const fly = [(caught[0] - thrown[0]) / time.air, (caught[1] - thrown[1]) / time.air + (g * time.air) / 2];
  const hit = [fly[0], fly[1] - g * time.air];

  // The middle of the trunk, from the spot the cat crouched on.
  const middle = (t) => [0, 1].map((i) => {
    if (t <= at.rear) return coiled[i];
    if (t < at.push) return hermite(coiled[i], 0, reared[i], lift[i] * time.rear, (t - at.rear) / time.rear);
    if (t < at.off) return hermite(reared[i], lift[i] * time.push, thrown[i], fly[i] * time.push, (t - at.push) / time.push);
    const s = t - at.off;
    if (s < time.air) return thrown[i] + fly[i] * s - (i ? (g * s * s) / 2 : 0);
    if (t < at.still) return hermite(caught[i], hit[i] * time.absorb, low[i], 0, (s - time.air) / time.absorb);
    return mix(low[i], calm[i], curve(at.still, at.end, t));
  });
  // Where the picture stands: on the old spot until the throw, on the new one from the catch on.
  const root = (t) => {
    const u = max(0, min(1, (t - at.off) / time.air));
    if (!u) return [0, 0];
    if (u === 1) return [far, up];
    const m = middle(t), rel = [mix(thrown[0], caught[0] - far, u), mix(thrown[1], caught[1] - up, u)];
    return [m[0] - rel[0], m[1] - rel[1]];
  };

  // trunk [nose up, length, fold], fore from the chest and hind from the hips [side, up, along, toes, tuck or heel].
  const nose = Math.atan2(rest.chest[0] - rest.hip[0], rest.chest[1] - rest.hip[1]);
  const long = Math.hypot(rest.chest[0] - rest.hip[0], rest.chest[1] - rest.hip[1]);
  const keys = together(
    film([
      [at.rear, { trunk: [0.06, 0.775, 1], fore: pair([0.34, -0.55, 0.17, 0, 0.35]), hind: pair([0.4, -0.5, 0.4, 0, 0.44]) }],
      [at.push, { trunk: [0.62, 0.82, 0.6], fore: pair([0.27, -0.42, 0.2, 0.75, 0.55], { 1: -0.38, 2: 0.24 }) }],
      [at.off, { trunk: [1, 0.96, -0.4], fore: pair([0.23, -0.36, 0.26, 0.95, 0.6], { 1: -0.3, 2: 0.3 }), hind: pair([0.31, -0.98, -0.3, 0.95, 1.45]) }],
      [at.off + 0.22 * air, { trunk: [0.7, 0.97, -0.1], fore: pair([0.23, -0.42, 0.34, 0.85, 0.5], { 1: -0.36, 2: 0.4 }),
        hind: pair([0.3, -0.72, -0.45, 1.1, 1.25], { 1: -0.66, 2: -0.38 }) }],
      [at.off + 0.44 * air, { trunk: [0.2, 0.9, 0.7], fore: pair([0.24, -0.5, 0.44, 0.55, 0.35], { 1: -0.44, 2: 0.5 }),
        hind: pair([0.31, -0.48, -0.06, 0.7, 0.95], { 1: -0.45, 2: 0 }) }],
      [at.off + 0.68 * air, { trunk: [-0.24, 0.88, 0.8], fore: pair([0.26, -0.64, 0.48, 0.2, 0.15], { 1: -0.58, 2: 0.52 }),
        hind: pair([0.33, -0.44, 0.1, 0.5, 0.75], { 1: -0.42, 2: 0.14 }) }],
      [at.touch, { trunk: [-0.52, 0.92, 0.3], fore: pair([0.29, -0.82, 0.36, 0, 0]), hind: pair([0.36, -0.6, 0.22, 0.3, 0.8]) }],
      [at.touch + 0.08, { trunk: [-0.22, 0.86, 0.8], fore: pair([rest.fore[0][0], -0.7, 0.36, 0, 0.2]), hind: pair([0.39, -0.62, 0.34, 0, 0.6]) }],
      [at.still, { trunk: [0.05, 0.78, 1.1], fore: pair([rest.fore[0][0], -0.6, 0.36, 0, rest.fore[0][4]]) }],
      [at.end, { trunk: [nose, long, 1] }],
    ]),
    film([
      [0.1, { head: crouch.head, gaze: [-0.1, -0.46, 0.03] }],
      [at.rear, { gaze: [-0.2, -0.46, 0.03] }],
      [at.push, { head: [-0.05, 0.4, 0.42], gaze: [-0.36, -0.44, 0.03] }],
      [at.off, { head: [-0.05, 0.36, 0.46], gaze: [-0.42, -0.42, 0.03] }],
      [at.off + 0.22 * air, { head: [-0.05, 0.37, 0.45], gaze: [-0.18, -0.42, 0.03] }],
      [at.off + 0.44 * air, { head: [-0.05, 0.39, 0.43], gaze: [0.14, -0.42, 0.03] }],
      [at.off + 0.68 * air, { head: [-0.05, 0.42, 0.4], gaze: [0.3, -0.42, 0.03] }],
      [at.touch, { head: [-0.05, 0.43, 0.38], gaze: [0.14, -0.44, 0.03] }],
      [at.touch + 0.08, { head: [-0.05, 0.46, 0.33], gaze: [0.02, -0.46, 0.03] }],
      [at.still, { head: [-0.06, 0.43, 0.35], gaze: [-0.04, -0.5, 0.03] }],
      [at.end, { head: rest.head, gaze: [-0.12, -0.52, 0.03] }],
    ]),
    film([
      [at.rear, { tail: first.tail }],
      [at.push, { tail: plume(0 + 0.55 * walled, 0.06 + 0.5 * walled, 0.16 + 0.4 * walled, 0.3 + 0.3 * walled, 0.46 + 0.2 * walled) }],
      [at.off, { tail: plume(-0.36 + 0.7 * walled, -0.38 + 0.6 * walled, -0.28 + 0.4 * walled, -0.1 + 0.2 * walled, 0.12) }],
      [at.off + 0.22 * air, { tail: plume(-0.42, -0.5, -0.42, -0.26, -0.05) }],
      [at.off + 0.44 * air, { tail: plume(-0.05, 0, 0.1, 0.2, 0.3) }],
      [at.off + 0.68 * air, { tail: plume(0.4, 0.55, 0.66, 0.7, 0.68) }],
      [at.touch, { tail: plume(0.5, 0.66, 0.77, 0.81, 0.79) }],
      [at.touch + 0.08, { tail: plume(0.62, 0.82, 0.95, 0.98, 0.94) }],
      [at.end, { tail: rest.tail }],
    ]),
    // The bell and the wind in the ears.
    film([
      [at.rear, { wind: 0, bell: [0, 0] }], [at.push, { bell: [-0.2, 0.05] }], [at.off, { wind: 0.14, bell: [-0.35, 0.08] }],
      [at.off + 0.44 * air, { wind: 0.06, bell: [0.22, -0.08] }], [at.off + 0.68 * air, { bell: [0.4, -0.1] }], [at.touch, { wind: 0.12, bell: [0.3, 0] }],
      [at.touch + 0.08, { wind: 0.16, bell: [-0.25, 0.12] }], [at.still, { wind: 0.08, bell: [0.18, -0.08] }],
      [at.still + 0.14, { wind: 0, bell: [-0.08, 0.04] }], [at.still + 0.3, { bell: [0, 0] }],
    ]),
  );
  const spot = { fore: 0.6, hind: 0.06, foreDown: far + 0.52, hindDown: far + 0.06 };

  function pose(t) {
    const { trunk: [nose, length, fold], fore, hind, head, gaze, tail, wind, bell } = keys(t);
    const [mx, my] = middle(t), [rx, ry] = root(t);
    const x = mx - rx, y = my - ry;
    const [dx, dy] = [(cos(nose) * length) / 2, (sin(nose) * length) / 2];
    const hip = [y - dy, x - dx], chest = [y + dy, x + dx];
    const free = ([side, h, forth, toes, last], [oy, oz]) => [side, h + oy - 0.117, forth + oz, toes, last];
    const hold = (z, [side, , , toes, last], tread = 0) => [side, tread, z - rx, toes, last];
    const sway = t < at.rear ? sin((tau * t) / 0.32) * curve(0.08, 0.3, t) * curve(at.rear, at.rear - 0.14, t) : 0;
    const pushing = curve(at.push, at.off, t);
    const forepaw = (p, i) => {
      if (t >= at.touch) return hold(spot.foreDown, p);
      const leave = at.rear + 0.03 * i, up = curve(leave, leave + 0.09, t), down = curve(at.touch - 0.05, at.touch, t);
      if (up < 1) return mixed(hold(spot.fore, crouch.fore[i]), free(p, chest), up);
      return mixed(free(p, chest), hold(spot.foreDown, p), down);
    };
    const hindpaw = (p, i) => {
      if (t <= at.off) return hold(spot.hind, [mix(0.4, 0.31, pushing), 0, 0, 0.95 * curve(0.35, 1, pushing), 0.44 + 1.01 * pushing], 0.04 * max(0, i ? sway : -sway));
      return mixed(free(p, hip), hold(spot.hindDown, crouch.hind[i]), curve(at.touch + 0.03, at.touch + 0.08, t));
    };
    return {
      ...stand,
      hip: [...hip, -nose - 0.27 * fold + 0.27], chest: [...chest, -nose + 0.25 * fold - 0.19], arch: 0.06 * fold + 0.03,
      sway: 0.09 * sway,
      fore: fore.map(forepaw), hind: hind.map(hindpaw),
      head, look: look(...gaze), tail, flutter: wind, bell,
    };
  }
  const ground = (t) => (t < at.touch ? curve(at.off, at.off - 0.05, t) : curve(at.touch - 0.02, at.touch + 0.06, t));
  return { at, pose, path: (t) => root(t).map((n, i) => n * [along, upward][i]), ground };
}

const from = (a, b) => ({ span: b[0] - a[0], rise: b[1] - a[1] });
const hop = jump({ ...from(place.before, place.seat), wiggle: 0.8, air: 0.45, push: 0.1, rest: hidden, settle: 0.7 });
const hopOut = jump({ ...from(place.seat, place.after), wiggle: 0.75, air: 0.42, rest: crouch, settle: 0.3, first: boxed, walled: 1 });

// Out of the box with the eyes alone, a slow look around, then up to sit. Milliseconds.
const settling = together(
  () => hidden,
  film([
    [0, pick(hidden, 'hip', 'chest', 'arch')],
    [500, {}],
    [1700, { hip: [0.57, -0.36, -0.07], chest: [0.72, 0.41, -0.09], arch: 0.07 }],
    [3300, pick(sitting, 'hip', 'chest', 'arch')],
  ]),
  film([
    [0, pick(hidden, 'head', 'look')],
    [450, {}],
    [1500, { look: look(-0.08, -0.98, 0.05) }],
    [2050, {}],
    [3400, pick(sitting, 'head', 'look')],
  ]),
  film([[0, { tail: raised(0.12) }], [1500, { tail: raised(-0.2) }], [3300, { tail: sitting.tail }]]),
  film([[0, pick(hidden, 'fore', 'hind')], [1700, {}], [2900, pick(sitting, 'fore', 'hind')]]),
);
// From the seat down into the crouch, the head first.
const lowering = together(
  () => sitting,
  film([[0, pick(sitting, 'hip', 'chest', 'arch')], [220, {}], [1250, pick(crouch, 'hip', 'chest', 'arch')]]),
  film([[0, pick(sitting, 'head', 'look')], [750, { look: look(-0.02, -0.5, 0.03) }], [1250, pick(crouch, 'head', 'look')]]),
  film([[0, { tail: sitting.tail }], [1250, { tail: boxed.tail }]]),
  film([[0, pick(sitting, 'fore', 'hind')], [300, {}], [1100, pick(crouch, 'fore', 'hind')]]),
);

// Seconds, and pictures a second: the calm track needs fewer. The second around a leap gets 20 more.
const loweringTime = 1.25;
const lengths = {
  peer: [2.25, 40], settle: [3.4, 30],
  hop: [hop.at.end, 40, hop.at.rear], hopOut: [loweringTime + hopOut.at.end + 0.7, 40, loweringTime + hopOut.at.rear],
};
const steps = ([seconds, fps, quick]) => round(seconds * fps) + (quick ? 20 : 0);
export const boxTracks = Object.fromEntries(Object.entries(lengths).map(([id, length]) => [id, steps(length) + 1]));
// The second that a part of the track shows.
export function boxTime(id, u) {
  const [, fps, quick = Infinity] = lengths[id], s = (u * steps(lengths[id])) / fps;
  return s <= quick ? s : max(quick + ((s - quick) * fps) / (fps + 20), s - 20 / fps);
}
// Seconds within the two leaps: when the paws leave the ground and touch it again, and when the front of the box
// changes sides with the cat. All of the cat is over the rim then.
export const flights = {
  hop: { off: hop.at.off, touch: hop.at.touch, swap: hop.at.off + 0.2 },
  hopOut: { off: loweringTime + hopOut.at.off, touch: loweringTime + hopOut.at.touch, swap: loweringTime + hopOut.at.off + 0.17 },
};

// From one pose of the rig to another through a film. Both ends are met exactly.
function between(cat, first, poses, last, u, [give, take]) {
  if (u <= 0) return first(cat);
  if (u >= 1) return last(cat);
  first(cat);
  const start = snapshot(cat);
  last(cat);
  const end = snapshot(cat);
  dress(cat, poses(u));
  if (give) bridge(cat, start, curve(0, give, u));
  if (take) bridge(cat, end, curve(1, 1 - take, u));
}
const upright = (cat) => { seated(cat, 0); breatheSeated(cat, 0); };
const standing = (cat) => desktopWalk(cat, 'stand', 0);
const wear = (pose) => (cat) => dress(cat, pose);

// Poses the cat. The path is where the picture stands, in points from where the track began.
export function desktopBox(cat, id, u) {
  const s = boxTime(id, u);
  switch (id) {
    case 'peer': between(cat, standing, () => peering(s * 1000), wear(hop.pose(0)), u, [0.16, 0]); return {};
    case 'settle': between(cat, wear(hop.pose(hop.at.end)), () => settling(s * 1000), upright, u, [0, 0.55]); return {};
    case 'hop': dress(cat, hop.pose(s)); return { path: hop.path(s), ground: hop.ground(s) };
  }
  const t = s - loweringTime, { at, pose, path, ground } = hopOut;
  if (t < 0) { between(cat, upright, () => lowering(s * 1000), wear(boxed), s / loweringTime, [0.7, 0]); return { path: [0, 0], ground: 1 }; }
  if (t < at.end) dress(cat, pose(t));
  else between(cat, wear(pose(at.end)), () => pose(at.end), standing, (t - at.end) / 0.7, [0, 1]);
  return { path: path(min(t, at.end)), ground: ground(t) };
}
