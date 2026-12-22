// Kiri hauls the snowball into its lap, sits down facing the viewer and cuddles
// it like a teddy bear, then nudges it on and watches it roll. The ball never
// leaves the ground, so Desk can let go of it at any moment.
import { Line3, Matrix4, Quaternion } from 'three';
import { lids } from './affection.js';
import { catchSocket } from './desktop-contact.js';
import { pose, solveJoint, syncBones, tailCount, tailLength, upperLength, foreLength } from './motion.js';
import { bridge } from './pose-bridge.js';
import { curve, mix, pi, q, rad, tau, v } from './shape.js';

export const holdSamples = 253;
export const followSamples = 121;
const holdSeconds = 6.44;
const last = holdSamples - 1;
const scale = 18;
const radius = 8 / scale;
const el = 2 * rad;
// The paw drives the ball for a few samples and lets go at this speed (pt/s).
const thrust = 7;
export const launch = [130, 0];
const forward = v(0, 0, 1);

// Monotone cubic through [sample, value] keys. It never overshoots a key,
// so a paw or a cheek that has arrived stays where it is.
function keyed(...keys) {
  const slope = keys.slice(1).map(([x, y], i) => (y - keys[i][1]) / (x - keys[i][0]));
  const tangent = keys.map((_, i) => {
    const a = slope[i - 1], b = slope[i];
    if (a === undefined || b === undefined || a * b <= 0) return 0;
    const h = keys[i][0] - keys[i - 1][0], n = keys[i + 1][0] - keys[i][0];
    return (3 * (h + n)) / ((2 * n + h) / a + (n + 2 * h) / b);
  });
  return (x) => {
    if (x <= keys[0][0]) return keys[0][1];
    const i = keys.findIndex(([at]) => at >= x);
    if (i < 0) return keys.at(-1)[1];
    const [a, from] = keys[i - 1], [b, to] = keys[i];
    const w = b - a, t = (x - a) / w;
    const rest = 1 - t;
    return from * rest * rest * (1 + 2 * t) + to * t * t * (3 - 2 * t)
      + w * t * rest * (tangent[i - 1] * rest - tangent[i] * t);
  };
}
const together = (...keys) => {
  const parts = keys[0][1].map((_, i) => keyed(...keys.map(([x, p]) => [x, p[i]])));
  return (x) => parts.map((f) => f(x));
};
const arc = (a, b, x) => Math.sin(pi * curve(a, b, x));

// Channels run on the samples of the hold and carry on through the
// follow-through, where one sample lasts a little less.
// The leap turns into the hug by this sample.
export const arrival = 24;
// The cheek lies on the ball at one end of the sway, the same pose every time.
// Desk leaves the hug through whichever is closest.
export const rests = [90, 150, 210];
const period = rests[1] - rests[0];
const cycle = (x) => (tau * (x - rests[0])) / period;
const cuddling = (x) => curve(72, rests[0], x) * curve(228, rests[2], x);
// One to the near side at a rest, minus one half a cycle later.
const sway = (x) => (x < rests[0] || x > rests[2] ? 1 : Math.cos(cycle(x))) * cuddling(x);
const beat = (x) => (x < rests[0] || x > rests[2] ? 0 : 0.5 - 0.5 * Math.cos(2 * cycle(x)));

const side = 63, facing = 21;
const bearing = keyed([10, side], [54, facing], [266, facing], [322, side]);
const gather = keyed([0, 0], [46, 1], [274, 1], [330, 0]);
// Each limb is a pair, near side first.
const both = (fn) => [0, 1].map(fn);
const lounging = [[20, 38, 300, 322], [34, 54, 282, 304]];
const letGo = [[278, 306], [272, 300]];

// Everything that also has to run its course when the hug is cut short.
function timeline(x) {
  return {
    x,
    angle: bearing(x),
    lag: (u) => bearing(x - 16 * u),
    held: gather(x),
    joy: joy(x),
    cheek: cheek(x),
    white: curve(306, 284, x),
    open: both((i) => curve(lounging[i][0], lounging[i][1], x) * curve(lounging[i][3], lounging[i][2], x)),
    step: both((i) => arc(lounging[i][0], lounging[i][1], x) + arc(lounging[i][2], lounging[i][3], x)),
    release: both((i) => curve(...letGo[i], x)),
  };
}

// Let go of a ball that has gone, and turn back to the side.
function leaving(u) {
  const turn = (t) => mix(facing, side, curve(0.08, 0.84, t));
  return {
    ...timeline(rests[0]),
    angle: turn(u),
    lag: (w) => turn(u - 0.22 * w * curve(1, 0.7, u)),
    held: curve(0.94, 0, u),
    joy: curve(0.4, 0, u),
    cheek: curve(0.3, 0, u),
    white: curve(0.7, 0.3, u),
    open: [curve(0.78, 0.4, u), curve(0.5, 0.1, u)],
    step: [arc(0.4, 0.78, u), arc(0.1, 0.5, u)],
    release: [curve(0.1, 0.68, u), curve(0, 0.58, u)],
  };
}

// The ball on the cat's midline, from the catch into the lap.
const reachZ = catchSocket[0] / scale / Math.sin(side * rad);
const lap = 0.92;
const haul = keyed([0, reachZ], [8, reachZ], [48, lap]);

const chestAt = together([0, [0, -0.1, 0.1]], [40, [0, -0.02, 0.03]], [68, [0, 0.035, -0.02]], [82, [0, -0.1, 0.07]],
  [90, [0, -0.08, 0.06]], [210, [0, -0.08, 0.06]], [226, [0, 0.01, 0]], [241, [0, -0.02, -0.04]], [253, [0, -0.05, 0.06]], [280, [0, 0, 0]]);
// Place of the head, then its pitch, yaw and tilt.
const headAt = together([0, [0, 1.44, 0.8]], [30, [0, 1.42, 0.74]], [50, [0, 1.45, 0.72]], [68, [0, 1.56, 0.62]], [84, [0, 1.42, 0.74]],
  [210, [0, 1.42, 0.74]], [228, [0, 1.53, 0.66]], [242, [-0.05, 1.5, 0.68]], [254, [0.03, 1.47, 0.74]], [280, [0, 1.49, 0.64]]);
const look = together([0, [0.2, -0.55, 0]], [30, [0.34, -0.36, 0.02]], [50, [0.36, -0.1, 0.06]], [68, [-0.1, -0.12, -0.07]], [84, [0.1, -0.14, 0.05]],
  [210, [0.1, -0.14, 0.05]], [226, [-0.04, -0.3, 0.08]], [242, [0.22, -0.04, -0.06]], [254, [0.24, 0.26, 0]], [276, [0.12, 0.36, 0.04]], [322, [-0.02, -0.42, 0.13]], [362, [-0.075, -0.753, 0.046]]);
const cheek = keyed([70, 0], [83, 1], [212, 1], [225, 0]);
const press = keyed([76, 0], [84, 0.055], [90, 0.035], [210, 0.035], [220, 0]);
const joy = keyed([72, 0], [82, 1], [212, 1], [224, 0]);
const smile = keyed([0, 0.3], [40, 0.35], [68, 0.9], [82, 1], [212, 1], [240, 0.8], [300, 0.55], [372, 0.18]);

export function projection(degrees) {
  const az = degrees * rad;
  return {
    right: v(Math.cos(az), 0, -Math.sin(az)),
    up: v(-Math.sin(az) * Math.sin(el), Math.cos(el), -Math.cos(az) * Math.sin(el)),
  };
}

function ballAt(x) {
  const az = -bearing(x);
  const { right, up } = projection(az);
  const point = v(0.055 * sway(x), 0, haul(x));
  // Clear of the far foot. The viewer does not see this depth.
  point.addScaledVector(right.clone().cross(up), 0.34 * curve(230, 249, x));
  // Roll with the sway, then away from the pushing paw.
  const push = (Math.max(0, x - (last - thrust)) * holdSeconds) / last;
  const travel = push ** 2 / ((2 * thrust * holdSeconds) / last);
  point.addScaledVector(right, (launch[0] * travel) / scale);
  point.y = (radius - point.x * up.x - point.z * up.z) / up.y;
  return { az, point, socket: [point.dot(right) * scale, -radius * scale] };
}

const frame = (y, z) => {
  const ahead = z.clone().addScaledVector(y, -z.dot(y)).normalize();
  return new Quaternion().setFromRotationMatrix(new Matrix4().makeBasis(y.clone().cross(ahead), y, ahead));
};

// Sit back with the soles towards the viewer. A foot stays where it
// stands in the snow while the hips turn, and moves with one small step.
function hindLeg({ s, haunch, knee, hock, foot }, { x, angle, joy, open: { [s < 0 ? 0 : 1]: open }, step: { [s < 0 ? 0 : 1]: step } }) {
  const planted = (from) => q(0, (from - angle) * rad);
  const seat = planted(side), lounge = planted(facing);
  // Happy toes.
  const wiggle = joy * (Math.sin(2 * cycle(x) - (s < 0 ? 0 : 1.1)) + 1.3 * arc(74, 90, x));
  const heel = v(s * 0.52, 0.172, 0.145), toes = v(s * 0.645, 0.232, 0.7);
  const move = (bone, place, turn) => {
    bone.p.applyQuaternion(seat).lerp(place.applyQuaternion(lounge), open);
    bone.q.premultiply(seat).slerp(turn.premultiply(lounge), open);
  };
  move(haunch, v(s * 0.42, 0.545, -0.17), q(0.44, s * 0.35, s * 0.1));
  move(foot, toes, q(-1.13 - 0.14 * wiggle, s * (0.3 + 0.2 * wiggle), -s * 0.06 * wiggle));
  move(hock, heel, hock.q.clone());
  for (const bone of [hock, foot]) bone.p.y += 0.07 * step;
  hock.q.slerp(new Quaternion().setFromUnitVectors(forward, foot.p.clone().sub(hock.p).normalize()), Math.min(1, 4 * open));
  knee.p.lerp(haunch.p.clone().lerp(hock.p, 0.5).add(v(s * 0.04, 0.1, 0.1)), open);
}

// Two rigid links. The shoulder gives a little when the ball is out of reach.
function arm({ shoulder, elbow, wrist, paw }, sh, hand, turn, pole, heel) {
  paw.p.copy(hand);
  paw.q.copy(turn);
  wrist.p.copy(hand).add(heel.applyQuaternion(turn));
  const reach = wrist.p.clone().sub(sh);
  const limit = upperLength + foreLength - 0.03;
  if (reach.length() > limit) sh.copy(wrist.p).addScaledVector(reach.normalize(), -limit);
  shoulder.p.copy(sh);
  solveJoint(elbow.p, sh, wrist.p, upperLength, foreLength, pole);
  shoulder.q.setFromUnitVectors(forward, elbow.p.clone().sub(sh).normalize());
  elbow.q.setFromUnitVectors(forward, wrist.p.clone().sub(elbow.p).normalize());
  wrist.q.copy(elbow.q);
}

// Directions from the ball to each paw, in the cat's frame.
const wrap = together([0, [0.72, 0.6, -0.2]], [22, [0.8, 0.42, 0.12]], [48, [0.82, 0.14, 0.5]], [68, [0.9, 0.12, 0.4]], [83, [0.79, 0.08, 0.62]]);
const gap = keyed([0, 0.22], [30, 0.2], [48, 0.16], [68, 0.2], [82, 0.13], [90, 0.14]);
const nudge = together([210, [0.79, 0.08, 0.62]], [234, [0.98, 0.12, 0.12]], [252, [1, 0.12, 0.05]]);
const windUp = keyed([226, 0], [241, 0.2], [249, 0], [252, 0]);
// The near paw follows the ball it has pushed. The far one lies down on the leg.
const farewell = together([252, [0, 0, 0]], [260, [0.3, 0.12, 0.1]], [274, [0.2, 0.05, 0.08]]);
const onLeg = v(0.47, 0.5, 0.5);

function clasp(cat, leg, { x, angle, held, release: { [leg.s < 0 ? 0 : 1]: release } }, ball) {
  const { s, shoulder, elbow, wrist, paw } = leg;
  const near = s < 0;
  const [out, up, ahead] = near && x > rests[2] ? nudge(x) : wrap(x);
  const dir = v(s * out, up, ahead).normalize();
  // The far paw swings wide of even the largest ball on its way round.
  const clear = near ? windUp(x) : 0.09 * arc(16, 46, x);
  const hand = ball.clone().addScaledVector(dir, radius + gap(x) + clear);
  const turn = frame(dir, v(-s * ahead, 0.12 + 0.4 * curve(rests[2], 240, x), out));
  if (near) hand.add(v(...farewell(x)));
  else {
    const down = curve(228, 252, x);
    hand.lerp(onLeg, down);
    hand.addScaledVector(dir, 0.16 * Math.sin(pi * down)).y += 0.06 * Math.sin(pi * down);
    turn.slerp(q(0.45, 0.3, 0), down);
  }
  const ground = q(0, (side - angle) * rad);
  hand.lerp(paw.p.clone().applyQuaternion(ground), release);
  hand.y += 0.12 * Math.sin(pi * release);
  turn.slerp(paw.q.clone().premultiply(ground), release);
  const rest = elbow.p.clone().sub(shoulder.p).normalize();
  const pole = v(s * 0.9, -0.5, -0.4).normalize().lerp(rest, release);
  const { chest } = cat.joint;
  const sh = v(s * 0.24, -0.07, 0.07).applyQuaternion(q(0, 0, -lean(x))).add(chest.p);
  const heel = wrist.p.clone().sub(paw.p).applyQuaternion(paw.q.clone().invert());
  arm(leg, shoulder.p.clone().lerp(sh, held), hand, turn, pole, v(0, 0.0397, -0.099).lerp(heel, release));
}

const lean = (x) => 0.1 * sway(x);

function torso({ lumbar, ribs, chest }, x, held) {
  const shift = v(...chestAt(x));
  const breath = 0.012 * cuddling(x) * Math.sin(cycle(x) + 0.9);
  shift.y += breath - 0.02 * beat(x) * cuddling(x);
  shift.multiplyScalar(held);
  for (const [bone, w] of [[lumbar, 0.3], [ribs, 0.62], [chest, 1]]) {
    const tip = q(0, 0, -lean(x) * held * w);
    bone.p.addScaledVector(shift, w).applyQuaternion(tip);
    bone.q.premultiply(tip);
  }
}

// Height at which the face comes to rest on the snow.
function cheekRest(cat, ball) {
  const { head } = cat.joint;
  const p = v();
  let y = -Infinity;
  for (const name of ['Ginger', 'Nose', 'Smile']) {
    const { position } = cat.root.getObjectByName(name).geometry.attributes;
    for (let i = 0; i < position.count; i++) {
      p.fromBufferAttribute(position, i).applyQuaternion(head.q);
      const gap = radius ** 2 - (head.p.x + p.x - ball.x) ** 2 - (head.p.z + p.z - ball.z) ** 2;
      if (gap > 0) y = Math.max(y, ball.y + Math.sqrt(gap) - p.y);
    }
  }
  return y;
}

const nod = (x) => {
  const [hx, hy, hz] = headAt(x), [pitch, yaw, tilt] = look(x);
  const s = sway(x);
  return { place: v(hx + 0.13 * s, hy, hz), turn: q(pitch - 0.03 * s, yaw + 0.05 * s, tilt + 0.25 * s) };
};

function nuzzle(cat, { x, held, joy, cheek: down }, ball) {
  const { head, ears, neck, bell, chest } = cat.joint;
  const from = head.p.clone(), back = head.q.clone().invert();
  const { place, turn } = nod(x);
  head.p.lerp(place, held);
  head.q.slerp(turn, held);
  if (down) head.p.y = mix(head.p.y, cheekRest(cat, ball) - press(x) - 0.02 * beat(x), down);
  const delta = head.q.clone().multiply(back);
  // The ears trail the head and fold back in the squeeze.
  const drag = nod(x - 1.5).turn.invert().multiply(nod(x + 1.5).turn);
  const fold = 0.3 * joy + 0.35 * arc(74, 90, x) - 0.16 * arc(50, 76, x);
  for (const [i, ear] of ears.entries()) {
    const s = i ? 1 : -1;
    ear.p.sub(from).applyQuaternion(delta).add(head.p);
    ear.q.premultiply(delta).multiply(q(-0.5 * fold - 2.2 * held * drag.x, s * 0.35 * fold, -s * 0.55 * fold - 2.2 * held * drag.z));
  }
  const nf = neck.p.clone(), nb = neck.q.clone().invert();
  // The collar follows the head down until it lies on the shoulders.
  const collar = head.p.clone().add(v(-0.05 * sway(x), -0.415, -0.11).applyQuaternion(q(0, 0, 0.12 * sway(x))));
  collar.y = Math.max(collar.y, chest.p.y - 0.03);
  neck.p.lerp(collar, held);
  neck.q.slerp(q(0.3, -0.05, 0.4 * (look(x)[2] + 0.25 * sway(x)) - 0.5 * lean(x)), held);
  bell.p.sub(nf).applyQuaternion(nb).applyQuaternion(neck.q).add(neck.p);
  bell.q.premultiply(nb).premultiply(neck.q);
}

// Swing the bell round the collar until it hangs beside the snow, then let it
// lie on the arm. The bell keeps its distance from the ring it hangs on.
function clearBell({ neck, bell, legs }, ball, angle, weight) {
  if (!weight) return;
  const hook = bell.p.clone().sub(neck.p), hang = bell.q.clone();
  const axis = v(0, 1, 0).applyQuaternion(neck.q);
  const body = bell.getObjectByName('BellBody').position;
  const place = (angle) => {
    const turn = q().setFromAxisAngle(axis, -angle);
    bell.p.copy(hook).applyQuaternion(turn).add(neck.p);
    bell.q.copy(hang).premultiply(turn);
    return body.clone().applyQuaternion(bell.q).add(bell.p).distanceTo(ball) - radius - 0.15;
  };
  if (place(0) < 0) {
    let a = 0, b = 1.7;
    for (let i = 0; i < 24; i++) {
      const m = (a + b) / 2;
      if (place(m) < 0) a = m; else b = m;
    }
    place(b * weight);
  }
  const drop = body.clone().applyQuaternion(bell.q);
  const swung = drop.clone();
  const viewer = v(Math.sin(angle * rad), 0, Math.cos(angle * rad));
  for (let i = 0; i < 6; i++) for (const { shoulder, elbow, wrist } of legs) for (const [from, to] of [[shoulder, elbow], [elbow, wrist]]) {
    const at = swung.clone().add(bell.p);
    const near = new Line3(from.p, to.p).closestPointToPoint(at, true, v());
    const off = at.sub(near), ahead = off.dot(viewer);
    const side = off.lengthSq() - ahead ** 2, clear = 0.27 ** 2 - side;
    if (clear > 0 && ahead < Math.sqrt(clear)) swung.addScaledVector(viewer, Math.sqrt(clear) - ahead).setLength(drop.length());
  }
  swung.lerp(drop, 1 - weight).normalize();
  bell.q.premultiply(q().setFromUnitVectors(drop.normalize(), swung));
}

// The plume trails the hips round, then swishes from the root to the tip.
function swish(tail, { x, angle, lag, joy }) {
  const link = tailLength / tailCount;
  for (let i = 0; i <= tailCount; i++) {
    const u = i / tailCount;
    const wave = 0.46 * joy * curve(0.2, 1, u) * Math.sin(cycle(x) - 2.1 * u);
    const curl = joy * curve(0.45, 1, u) * (0.2 * arc(62, 84, x - 6 * u) + 0.3 * Math.sin(cycle(x) - 2.6 * u - 0.7));
    tail[i].q.premultiply(q(0, (lag(u) - angle) * rad + wave)).multiply(q(-curl));
    if (i < tailCount) tail[i + 1].p.set(0, 0, link).applyQuaternion(tail[i].q).add(tail[i].p);
  }
}

const glance = keyed([0, 0], [30, 1], [54, 1], [66, 0], [226, 0], [240, 1], [262, 0.6], [300, 0]);
function expression(cat, { x, held, joy }) {
  const face = cat.mouth.morphTargetInfluences;
  face[0] = mix(face[0], smile(x), held);
  const blink = arc(296, 306, x);
  for (const i of [0, 1]) lids(cat, i, Math.max(joy, 0.96 * blink), 0.02 * curve(248, 262, x) * curve(312, 280, x), -0.03 * glance(x));
}

function settle(cat, now, ball) {
  pose(cat, 0);
  const { x, angle, open, white, joy } = now;
  const { legs, tail } = cat.joint;
  for (const leg of legs) hindLeg(leg, now);
  torso(cat.joint, x, now.held);
  nuzzle(cat, now, ball);
  for (const leg of legs) clasp(cat, leg, now, ball);
  clearBell(cat.joint, ball, angle, curve(0, 0.3, now.held));
  swish(tail, now);
  expression(cat, now);
  syncBones(cat);
  return { az: -angle, cuff: open.map((n) => 0.16 * n), soles: 1, joy: joy > 0, white };
}

// `leap` is the pose in which the cat caught the ball.
export function hugPose(cat, x, leap) {
  const { point, socket } = ballAt(Math.min(x, last));
  const look = settle(cat, timeline(x), point);
  if (leap) blend(cat, leap, curve(0, arrival, x));
  // No shadow is left on the ball by the time the agent draws it alone.
  return { ...look, point, socket, shade: curve(0, 12, x) * curve(242, 226, x) };
}

export function unclaspPose(cat, u) {
  return settle(cat, leaving(u), ballAt(rests[0]).point);
}

function blend(cat, from, t) {
  bridge(cat, from, t);
  // Interpolated joints cut corners. Give the arms their length back.
  const axis = v();
  const point = (bone, to) => {
    axis.copy(forward).applyQuaternion(bone.q);
    bone.q.premultiply(q().setFromUnitVectors(axis, to.p.clone().sub(bone.p).normalize()));
  };
  for (const { shoulder, elbow, wrist } of cat.joint.legs) {
    solveJoint(elbow.p, shoulder.p, wrist.p, upperLength, foreLength, elbow.p.clone().sub(shoulder.p));
    point(shoulder, elbow);
    point(elbow, wrist);
  }
  syncBones(cat);
}
