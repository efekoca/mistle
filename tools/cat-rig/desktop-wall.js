// Up on the edge: hang on by the claws, watch the snowplow go by, slip, slide down and jump off.
// Posed along the ground like the climb. The desktop turns the picture upright.
import * as T from 'three';
import { desktopWalk } from './desktop-walk.js';
import { climb, reach, stroke } from './desktop-flee.js';
import { blend, dress, film, look } from './pose-film.js';
import { syncBones } from './motion.js';
import { bridge, snapshot } from './pose-bridge.js';
import { curve, mix, pi, q, rad, tau, v } from './shape.js';

const { cos, sin } = Math;

// A direction on the desktop is [towards the wall, up, out to the viewer].
// This is the model's own for a picture taken from `az`, perhaps mirrored, then turned anticlockwise by `roll`.
const onScreen = (az, roll, mirrored) => {
  const right = v(cos(az * rad), 0, -sin(az * rad)), out = v(sin(az * rad), 0, cos(az * rad));
  const [c, s] = [cos(roll * rad), sin(roll * rad)];
  return ([x, y, z]) => v(0, c * y - s * x, 0).addScaledVector(right, (mirrored ? -1 : 1) * (c * x + s * y)).addScaledVector(out, z).normalize();
};

// Turns the head to this nose and crown, and the pupils on to what she is looking at.
function face(aim, { nose, crown, target }) {
  const z = aim(nose), x = aim(crown).cross(z).normalize();
  const turn = q().setFromRotationMatrix(new T.Matrix4().makeBasis(x, z.clone().cross(x), z));
  const eyes = aim(target).applyQuaternion(turn.clone().invert());
  return { look: turn.toArray().map((n) => (turn.w < 0 ? -n : n)), eyes: [0.075 * eyes.x, 0.075 * eyes.y] };
}

// The head is this many points above the middle of the plow.
const above = 107;
const upright = onScreen(-63, 90);
// Looking down at a plow this many points out from the head, or on the far side of the wall when negative.
function down(out) {
  const bearing = Math.atan(out / above), turn = 0.72 * bearing;
  return { nose: [-0.64 * sin(turn), -0.66 * cos(turn), 0.75], crown: [-0.12 - 0.3 * sin(turn), 0.85, 0.35], target: [-sin(bearing), -cos(bearing), 0.55] };
}
// Where the plow is when she starts to follow it and when she has seen it off.
export const [near, gone] = [200, -220];

// Looking past the wall she leans out from it. The neck is measured from the chest, the nape from the skull in the skull's own frame.
function gaze(out) {
  const lean = curve(110, -150, out);
  return {
    chest: [0.78 + 0.1 * lean, 0.46 + 0.05 * lean, -0.06 - 0.1 * lean],
    neck: [-0.02 - 0.26 * lean, 0.07 + 0.1 * lean, 0.12], nape: [0, -0.47, -0.14 + 0.08 * lean],
    ...face(upright, down(out)),
  };
}

// The collar rests on the trunk. Its front turns halfway after the face.
function collar(turn) {
  const y = v(0, 0.9, 1).normalize().lerp(v(0, 1, 0).applyQuaternion(turn), 0.2).normalize();
  const z = v(0, -1, 0).lerp(v(0, 0, 1).applyQuaternion(turn), 0.5).projectOnPlane(y).normalize();
  return q().setFromRotationMatrix(new T.Matrix4().makeBasis(y.clone().cross(z), y, z));
}

// Along the ground `dress` hangs the neck from the head. Up here the head is upright and the body is not:
// as far as she is `raised`, the neck sits on the shoulders and the skull turns on the neck.
function wear(cat, { raised, neck: seat, nape, ...pose }) {
  const turn = new T.Quaternion(...pose.look).normalize();
  const lean = q(0.4 * pose.chest[2]);
  const skull = v(...seat).sub(v(...nape).applyQuaternion(lean.clone().invert().multiply(turn)));
  dress(cat, { ...pose, head: blend(pose.head, skull.toArray(), raised) });
  const { chest, neck, bell } = cat.joint;
  const loose = neck.q.clone().invert();
  const hook = bell.p.clone().sub(neck.p).applyQuaternion(loose);
  const hang = loose.multiply(bell.q);
  neck.p.lerp(v(...seat).applyQuaternion(lean).add(chest.p), raised);
  neck.q.slerp(collar(turn), raised);
  bell.p.copy(hook).applyQuaternion(neck.q).add(neck.p);
  bell.q.copy(neck.q).multiply(hang);
  syncBones(cat);
}

const hanging = {
  hip: [0.66, -0.34, 0.02], arch: 0.05,
  fore: [[0.34, 0, 0.98, 0, -0.35], [0.36, 0, 0.84, 0, -0.35]],
  hind: [[0.42, 0, -0.42, 0, 0.5], [0.42, 0, -0.24, 0, 0.5]],
  ...gaze(near), raised: 1, head: climb(0).head,
  fright: 0.35, flutter: 0, bell: [0.3, 0], tail: [0.1, 0.1, 0.12, 0.3, 0.6, 0.1, 0.1, 0.1],
};

// The body sinks past a paw that holds on. The paw moves in turns of its own: [from, to, how far down, how far off the wall].
function clawed([x, , z, toes, tuck], sunk, moves, u) {
  let along = z + sunk, off = 0;
  for (const [from, to, down, lift = 0] of moves) {
    const t = curve(from, to, u);
    along -= down * t;
    off += lift * sin(pi * t);
  }
  return [x, off, along, toes + 3 * off, tuck];
}

const breathe = (pose, breath) => ({
  hip: [pose.hip[0] + 0.008 * breath, pose.hip[1], pose.hip[2]],
  chest: [pose.chest[0] + 0.012 * breath, pose.chest[1], pose.chest[2]],
});
const plume = (sway, lift = 0) => [0, 0.25, 0.5, 0.75, 1].map((s, i) => hanging.tail[i] + 0.34 * s * sway(0.3 * s) + lift * s).concat(0.1, 0.1, 0.1);

// Waiting for it: she sags, one forepaw after the other gives a little, then she hauls herself back up.
const sag = 0.24;
const sags = {
  fore: [[[0.2, 0.26, sag], [0.6, 0.7, -sag, 0.07]], [[0.42, 0.48, sag], [0.73, 0.83, -sag, 0.07]]],
  hind: [[[0.5, 0.56, sag], [0.86, 0.95, -sag, 0.06]], [[0.32, 0.38, sag], [0.67, 0.76, -sag, 0.06]]],
};
const sunkBy = { cling: (u) => sag * curve(0.02, 0.6, u) * curve(0.95, 0.62, u) };
function cling(u, side) {
  const sunk = sunkBy.cling(u);
  const haul = sin(pi * curve(0.6, 0.98, u));
  const sway = (lag) => sin(tau * (u - lag));
  const pose = { ...hanging, ...gaze(side) };
  return {
    ...pose, ...breathe(pose, sin(tau * 2 * u)),
    arch: pose.arch + 0.04 * haul,
    neck: [pose.neck[0], pose.neck[1], pose.neck[2] + 0.012 * sway(0.1) - 0.03 * haul],
    fore: hanging.fore.map((paw, i) => clawed(paw, sunk, sags.fore[i], u)),
    hind: hanging.hind.map((paw, i) => clawed(paw, sunk, sags.hind[i], u)),
    tail: plume(sway),
  };
}

// The plow goes by underneath. Her claws give way a little at a time.
const sink = 13 / reach;
const slips = {
  fore: [[0.17, 0.47, 0.8], [0.31, 0.63, 0.93]],
  hind: [[0.23, 0.55, 0.87], [0.08, 0.39, 0.71]],
};
const wide = 0.055;
const lost = [...slips.fore[0], ...slips.fore[1]];
sunkBy.pass = (u) => sink * (0.5 * u + (0.5 / lost.length) * lost.reduce((sum, at) => sum + curve(at - 0.02, at + 0.07, u), 0));
const slipping = Object.fromEntries(Object.entries(slips).map(([id, paws]) => [id, paws.map((times) => {
  let level = 0;
  return times.map((at, i) => {
    const next = i + 1 < times.length ? sunkBy.pass((at + times[i + 1]) / 2) : sink;
    const move = [at, at + wide, next - level, id === 'hind' ? 0.05 : 0];
    level = next;
    return move;
  });
})]));
function pass(u, from, to) {
  const sunk = sunkBy.pass(u);
  const out = mix(from, to, u);
  const under = curve(140, 10, Math.abs(out));
  const sway = (lag) => sin(tau * (u - lag));
  const pose = { ...hanging, ...gaze(out) };
  const breath = sin(tau * 2 * u);
  return {
    ...pose, ...breathe(pose, breath),
    fright: 0.35 + 0.35 * under, arch: 0.05 + 0.03 * under,
    neck: [pose.neck[0], pose.neck[1], pose.neck[2] + 0.012 * sway(0.1) + 0.03 * under],
    fore: hanging.fore.map((paw, i) => clawed(paw, sunk, slipping.fore[i], u)),
    hind: hanging.hind.map((paw, i) => clawed(paw, sunk, slipping.hind[i], u)),
    // The tail keeps out of its way.
    tail: plume(sway, 0.5 * under),
  };
}

// Get all four paws in, then look for what is coming.
const hold = { ...climb(0) };
function settle(side) {
  const end = cling(0, side);
  const glance = (t) => blend({ look: hold.look, eyes: hold.eyes, raised: 0 }, { look: end.look, eyes: end.eyes, raised: 1 }, t);
  return film([
    [0, { ...hold, neck: end.neck, nape: end.nape, raised: 0 }],
    [0.22, { hip: [0.7, -0.4, 0.06], chest: [0.66, 0.44, 0.08], arch: 0.08, hind: end.hind, fright: 0.8, ...glance(0.12), tail: [0.12, 0.2, 0.3, 0.42, 0.5, 0.1, 0.1, 0.1] }],
    [0.4, { fore: [hold.fore[0], end.fore[1]], ...glance(0.4) }],
    [0.62, { hip: [0.64, -0.33, 0.02], chest: blend([0.665, 0.47, 0.05], end.chest, 0.6), arch: 0.045, fore: end.fore, fright: 0.45, ...glance(0.78) }],
    [0.82, { ...glance(0.97) }],
    [1, end],
  ]);
}

// Gathered on the wall over the hind paws, eyes on the place to land.
const poised = {
  ...hanging, ...gaze(120), hip: [0.58, -0.24, -0.12], chest: [0.76, 0.5, -0.03], arch: 0.12,
  fore: [[0.33, 0, 0.93, 0, -0.35], [0.35, 0, 0.83, 0, -0.35]], hind: [[0.41, 0, 0.06, 0, 0.35], [0.41, 0, 0.14, 0, 0.35]],
  fright: 0.55, flutter: 0, bell: [0.1, 0], tail: [0.2, 0.3, 0.4, 0.5, 0.55, 0.1, 0.1, 0.1],
};

// Her grip goes. She slides down the wall on dragging claws and brakes with the hind paws.
function slide(start, out) {
  return film([
    [0, start],
    [0.2, { ...gaze(mix(out, 120, 0.35)), hip: [0.62, -0.38, 0.04], chest: blend(start.chest, [0.68, 0.4, -0.06], 0.5), arch: 0.03, fright: 0.7,
      fore: [[0.34, 0, 1.08, 0, -0.3], [0.36, 0, 0.98, 0, -0.3]], hind: [[0.43, 0, -0.38, 0, 0.5], [0.43, 0, -0.22, 0, 0.5]], tail: [0.12, 0.16, 0.24, 0.42, 0.66, 0.1, 0.1, 0.1] }],
    [0.5, { ...gaze(110), hip: [0.58, -0.4, 0.02], chest: [0.68, 0.4, -0.06], arch: 0.02, fright: 0.8, flutter: 0.08, bell: [0.5, 0.05],
      fore: [[0.35, 0, 1.14, 0, -0.25], [0.37, 0, 1.06, 0, -0.25]], hind: [[0.45, 0, -0.26, 0, 0.5], [0.45, 0, -0.12, 0, 0.5]], tail: [0.24, 0.4, 0.56, 0.7, 0.78, 0.1, 0.1, 0.1] }],
    [0.8, { ...gaze(118), hip: [0.55, -0.3, -0.08], chest: [0.72, 0.46, -0.02], arch: 0.1,
      fore: [[0.34, 0, 1.0, 0, -0.3], [0.36, 0, 0.92, 0, -0.3]], hind: [[0.42, 0, 0.0, 0, 0.4], [0.42, 0, 0.09, 0, 0.4]], tail: [0.26, 0.44, 0.6, 0.7, 0.72, 0.1, 0.1, 0.1] }],
    [1, poised],
  ]);
}

// Off the wall: a push with the hind legs, half a turn in the air and down on the forepaws. Milliseconds.
export const jump = { push: 150, swap: 230, land: 420, heels: 475, end: 920 };
const swung = (ms) => curve(30, 430, ms);
const roll = (ms) => 90 * curve(415, 50, ms);
const standing = {
  hip: [0.925, -0.5, -0.07], chest: [0.969, 0.49, 0.03], arch: 0.01,
  fore: [[0.316, 0, 0.598, 0, 0], [0.316, 0, 0.598, 0, 0]], hind: [[0.329, 0, -0.36, 0, 1.13], [0.329, 0, -0.36, 0, 1.13]],
  head: [-0.07, 0.4, 0.36], look: look(0.02, -0.54, 0), eyes: [0, 0],
  fright: 0, flutter: 0, bell: [0, 0], tail: [0.21, 0.5, 0.9, 1.2, 1.5, 0.12, 0.12, 0.12],
};
const both = (paw) => [paw, paw];
// The head stays level while the body swings round below it.
const level = film([
  [0, down(120)],
  [150, { nose: [-0.5, -0.44, 0.75], crown: [-0.24, 0.9, 0.3] }],
  [300, { nose: [-0.6, -0.4, 0.7], crown: [-0.1, 0.93, 0.3], target: [-0.75, -0.75, 0.4] }],
  [420, { nose: [-0.59, -0.34, 0.74], crown: [-0.04, 0.95, 0.2], target: [-0.75, -0.6, 0.5] }],
  [600, { nose: [-0.55, -0.14, 0.82], crown: [0, 1, 0.1], target: [-0.6, -0.16, 0.8] }],
  [920, { nose: [-0.53, -0.02, 0.847], crown: [0, 1, 0], target: [-0.53, -0.02, 0.847] }],
]);
const off = film([
  [0, poised],
  [70, { hip: [0.62, -0.26, -0.2], chest: [0.92, 0.42, -0.3], arch: 0.08, head: [-0.06, 0.42, 0.42],
    fore: [[0.32, 0.2, 0.86, 0.3, 0.1], [0.34, 0.1, 0.82, 0.2, 0]], fright: 0.8, tail: [0.1, 0.1, 0.15, 0.3, 0.45, 0.05, 0.05, 0.05] }],
  [150, { hip: [0.92, -0.3, -0.24], chest: [1.2, 0.4, -0.22], arch: 0.02, head: [-0.02, 0.38, 0.44], raised: 0,
    fore: both([0.28, 0.5, 0.56, 0.7, 0.4]), hind: [[0.36, 0, 0.02, 0.75, 1.25], [0.36, 0, 0.08, 0.75, 1.25]], tail: [0.1, 0, 0, 0.1, 0.2, 0, 0, 0] }],
  [230, { hip: [1.1, -0.42, 0], chest: [1.2, 0.4, 0.04], arch: 0.08, head: [0, 0.37, 0.44],
    fore: both([0.26, 0.5, 0.5, 0.65, 0.4]), hind: both([0.32, 0.34, -0.4, 0.8, 1]), tail: [0.4, 0.5, 0.5, 0.4, 0.3, 0, 0, 0] }],
  [330, { hip: [1.18, -0.56, 0.16], chest: [1.08, 0.3, 0.24], arch: 0.07, head: [-0.03, 0.36, 0.44],
    fore: both([0.29, 0.34, 0.72, -0.1, 0.15]), hind: both([0.31, 0.5, -0.62, 0.9, 1]), tail: [0.5, 0.7, 0.75, 0.65, 0.5, 0.05, 0.05, 0.05] }],
  [420, { hip: [1.2, -0.74, 0.3], chest: [1.0, 0.18, 0.32], arch: 0.06, head: [-0.06, 0.36, 0.42],
    fore: standing.fore, hind: both([0.32, 0.34, -0.66, 0.7, 0.95]), tail: [0.5, 0.8, 0.95, 0.95, 0.85, 0.1, 0.1, 0.1] }],
  [475, { hip: [1.02, -0.58, 0.16], chest: [0.8, 0.42, 0.3], arch: 0.09, hind: standing.hind }],
  [560, { hip: [0.78, -0.46, 0.02], chest: [0.72, 0.52, 0.2], arch: 0.12, head: [-0.06, 0.37, 0.38], fright: 0.4, tail: [0.3, 0.6, 0.9, 1.15, 1.25, 0.12, 0.12, 0.12] }],
  [730, { hip: [0.9, -0.49, -0.05], chest: [0.93, 0.5, 0.06], arch: 0.03, head: [-0.07, 0.4, 0.36], fright: 0.1, tail: [0.24, 0.52, 0.9, 1.18, 1.4, 0.12, 0.12, 0.12] }],
  [920, standing],
]);

export const wallTracks = {
  settleOut: 33, settleIn: 33, clingOut: 49, clingIn: 49, passIn: 85, passOut: 85, slideOut: 49, slideIn: 49, alight: 15, alightOut: 43,
  slideIn45: 25, slideIn62: 25, slideIn79: 25, slideOut86: 25,
};
// The plow can drive out of sight before it has passed. Then she lets go from there and joins the slide halfway down.
function early(frame, from, to) {
  const u = frame / (wallTracks.passIn - 1);
  const start = slide(pass(u, from, to), mix(from, to, u));
  return (t) => start(0.5 * t);
}
const poses = {
  settleOut: settle(near), settleIn: settle(gone),
  clingOut: (u) => cling(u, near), clingIn: (u) => cling(u, gone),
  passIn: (u) => pass(u, near, gone), passOut: (u) => pass(u, gone, near),
  slideOut: slide(cling(0, near), near), slideIn: slide(cling(0, gone), gone),
  slideIn45: early(38, near, gone), slideIn62: early(52, near, gone), slideIn79: early(66, near, gone), slideOut86: early(72, gone, near),
};

// The travel is how far she has slipped, in strokes of the climb.
export function desktopWall(cat, id, u) {
  const wall = { roll: 90, ground: 0 };
  switch (id) {
    case 'alight': case 'alightOut': {
      const after = id === 'alightOut';
      const ms = after ? mix(jump.swap, jump.end, u) : jump.swap * u;
      const turn = Math.abs(1 - 2 * swung(ms));
      const az = -63 * turn;
      wear(cat, { ...off(ms), ...face(onScreen(az, roll(ms), after), level(ms)) });
      if (ms > 730) {
        const start = snapshot(cat);
        desktopWalk(cat, 'stand', 0);
        bridge(cat, start, curve(730, 920, ms));
      }
      return {
        az, roll: (after ? -1 : 1) * roll(ms), lightSide: curve(0, 1, turn),
        ground: curve(jump.land - 8, jump.land + 20, ms),
      };
    }
  }
  wear(cat, poses[id](u));
  if (id.startsWith('cling')) return { ...wall, travel: sunkBy.cling(u) / stroke };
  if (id.startsWith('pass')) return { ...wall, travel: sunkBy.pass(u) / stroke };
  return wall;
}
