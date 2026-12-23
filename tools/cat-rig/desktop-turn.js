import { lids } from './affection.js';
import { desktopWalk } from './desktop-walk.js';
import { pose, solveJoint, syncBones, tailCount, tailLength } from './motion.js';
import { curve, mix, pi, q, rad, v } from './shape.js';

// The two halves share one clock. The resident changes its horizontal
// basis at the facing cue, so outgoing captures use the opposite limbs.
// Keep front (a look at the viewer) independent of a complete turn.
export const turnTracks = { turn: 37, turnOut: 37, sitTurn: 49, sitTurnOut: 49 };
const view = 63 * rad;
const pulse = (t, a, b) => Math.sin(pi * curve(a, b, t));
const windowed = (t, a, b, c, d) => curve(a, b, t) * curve(d, c, t);
const rotate = (angle) => q(0, angle);

// Rows are inside fore, inside hind, outside fore, outside hind. Each
// stores the bearing of the middle print and lift/land windows. Standing
// starts on the diagonal. Sitting unloads the haunch on the reaching side.
const steps = [
  [9, 0.094, 0.30, 0.51, 0.716],
  [-11, 0.375, 0.58, 0.784, 0.985],
  [-9, 0.305, 0.505, 0.721, 0.92],
  [11, 0.171, 0.37, 0.583, 0.78],
];
const seatedSteps = [
  [11, 0.084, 0.32, 0.521, 0.712],
  [14, 0.142, 0.317, 0.499, 0.692],
  [-11, 0.335, 0.513, 0.72, 0.898],
  [-6, 0.345, 0.489, 0.713, 0.93],
];
const toFront = [[0, 0.10, 0.49], [0, 0.185, 0.493], [0, 0.51, 0.855], [0, 0.557, 0.936]];

function stride(t, [bearing, a, b, c, d]) {
  const first = curve(a, b, t);
  const second = c ? curve(c, d, t) : 0;
  // Store the bearing of each footprint in the snow. It changes only
  // during flight, even as the shoulders and pelvis rotate past it.
  const angle = mix(mix(view, bearing * rad, first), -view, second);
  const lift = Math.sin(pi * first) + Math.sin(pi * second);
  // Unload *before* moving a toe. The snow bed must never get drag
  // from a paw that has already begun the next step.
  const release = (start, end) => windowed(t, start - 0.042, start, end, Math.min(1, end + 0.042));
  const weight = 1 - release(a, b) - (c ? release(c, d) : 0);
  return { angle, lift, weight, pitch: lift * (0.16 - 0.34 * (first < 1 ? first : second)) };
}

// Bend in the starting joint's plane, transporting it to the new reach.
// Rotate the existing bind axes so the sleeves don't twist at the elbows.
// A roll swings the joint about the limb, to tuck an elbow in.
export function bend(a, b, c, base, end, roll = 0) {
  const upper = b.p.clone().sub(a.p);
  const lower = c.p.clone().sub(b.p);
  const axis = c.p.clone().sub(a.p).normalize();
  const goal = end.clone().sub(base).normalize();
  const pole = upper.clone().applyQuaternion(q().setFromUnitVectors(axis, goal)).applyAxisAngle(goal, roll);
  a.p.copy(base);
  c.p.copy(end);
  solveJoint(b.p, base, end, upper.length(), lower.length(), pole);
  const delta = (old, start, stop) =>
    q().setFromUnitVectors(old.normalize(), stop.p.clone().sub(start.p).normalize());
  a.q.premultiply(delta(upper, a, b));
  b.q.premultiply(delta(lower, b, c));
}

function step(leg, { lift, pitch }, fore, seated, angle, sway, bob) {
  const { shoulder, elbow, wrist, paw, haunch, knee, hock, foot } = leg;
  const pad = fore ? paw : foot;
  const rotation = rotate(angle);
  const target = pad.p.clone().applyQuaternion(rotation);
  target.y += lift * (fore ? 0.154 : seated ? 0.066 : 0.113);
  target.x += leg.s * lift * 0.025;
  const delta = target.clone().sub(pad.p);
  if (fore) {
    const reach = wrist.p.clone().sub(paw.p).applyQuaternion(q(pitch, angle)).add(target);
    const sh = shoulder.p.clone();
    sh.x += sway + 0.34 * delta.x;
    sh.y += bob + 0.024 * lift;
    sh.z += 0.42 * delta.z;
    bend(shoulder, elbow, wrist, sh, reach);
    wrist.q.copy(elbow.q);
  } else {
    const hip = haunch.p.clone();
    hip.x += sway + 0.24 * delta.x;
    hip.y += bob + 0.016 * lift;
    hip.z += 0.32 * delta.z;
    const heel = hock.p.clone().sub(foot.p);
    // Open the hock away from the root of the tail as a tucked toe
    // passes the flank. Ease the reversal when the foot changes sides.
    const fold = Math.hypot(delta.z, 0.015) - 0.015;
    const roll = seated ? 0.31 * fold : -0.75 * delta.z;
    const yaw = seated ? 2.4 * delta.x - leg.s * 0.54 * fold : angle * 0.39;
    const swing = q(roll, yaw);
    const end = heel.applyQuaternion(swing).add(target);
    bend(haunch, knee, hock, hip, end);
    hock.q.premultiply(swing);
  }
  pad.p.copy(target);
  pad.q.premultiply(rotation).multiply(q(pitch));
}

function move(bones, yaw, x, y) {
  const r = rotate(yaw);
  for (const bone of bones) {
    bone.p.x += x;
    bone.p.y += y;
    bone.p.applyQuaternion(r);
    bone.q.premultiply(r);
  }
}

function look(cat, t, side, front, bearing, sway, bob) {
  const { head, ears, neck, bell } = cat.joint;
  const amount = front ? curve(0.025, 0.76, t) : 2 * curve(0.025, 0.77, t);
  const center = 1 - Math.abs(1 - amount);
  const attention = windowed(t, 0, 0.14, 0.59, 0.94);
  const nod = pulse(t, 0.29, 0.67);
  const lead = side * (view * (1 - amount) - bearing);
  for (const [parent, children, pitch] of [[head, ears, -0.08], [neck, [bell], 0.16]]) {
    const old = parent.p.clone();
    const before = parent.q.clone().invert();
    // Remove the three-quarter rest yaw as the face passes the viewer.
    // The collar follows the sternum more closely than the chin.
    const bias = side * (1 - amount);
    parent.p.x *= bias;
    parent.p.x += sway + (parent === head ? 0.145 : 0.044) * Math.sin(lead);
    parent.p.y += bob + 0.032 * attention - 0.039 * nod;
    const neutral = q(pitch);
    const rest = parent.q.clone();
    if (bias < 0) {
      rest.y *= -1;
      rest.z *= -1;
    }
    parent.q.copy(neutral).slerp(rest, Math.abs(bias));
    parent.q.premultiply(rotate(lead * (parent === head ? 1 : 0.56)));
    parent.q.multiply(q(0.066 * nod, 0, -0.041 * side * attention));
    const delta = parent.q.clone().multiply(before);
    for (const child of children) {
      child.p.sub(old).applyQuaternion(delta).add(parent.p);
      child.q.premultiply(delta);
    }
  }
  const blink = front ? 0 : windowed(t, 0.429, 0.491, 0.513, 0.604);
  const focus = windowed(t, 0, 0.104, 0.46, 0.91);
  for (const [i, ear] of ears.entries()) {
    const inside = (i ? 1 : -1) === -side;
    const listen = inside ? pulse(t, 0, 0.55) : pulse(t, 0.065, 0.7);
    ear.q.multiply(q(-0.076 * listen, -0.1 * side * listen));
    const gaze = cat.gaze[i];
    gaze.x *= 1 - center;
    lids(cat, i, blink, -0.044 * side * focus, 0.012 * focus);
  }
}

// Delay the sweep progressively along the plume, keeping every ring at
// its rest distance. Lower a standing tail as it passes behind the head.
function sweep(tail, t, side, seated, front, bearing, rear, sway, bob, heading) {
  const root = tail[0].p;
  if (!front) root.x *= side * (1 - 2 * curve(0.19, 0.93, t));
  root.x += sway;
  root.y += bob;
  root.applyQuaternion(rotate(side * (rear - bearing)));
  const p = root.clone();
  for (const [i, bone] of tail.entries()) {
    const u = i / tailCount;
    const lag = heading(t - 0.12 * u * pulse(t, 0, 1));
    const yaw = 2 * Math.atan2(bone.q.y, bone.q.w) - pi;
    const curl = front ? 1 : side * (1 - 2 * curve(0.19 + 0.2 * u, 0.86 + 0.14 * u, t));
    const roll = seated ? 0 : 0.54 * windowed(t, 0.1, 0.41, 0.66, 0.992);
    bone.p.copy(p);
    bone.q.premultiply(rotate(side * (lag - bearing) + (curl - 1) * yaw)).multiply(q(roll));
    p.add(v(0, 0, tailLength / tailCount).applyQuaternion(bone.q));
  }
}

export function desktopTurn(cat, id, u, loads = []) {
  const front = id === 'front';
  const seated = front || id.startsWith('sit');
  const side = id.endsWith('Out') ? -1 : 1;
  const t = front ? u : side > 0 ? 0.5 * u : 1 - 0.5 * u;
  if (seated) pose(cat, 0);
  else desktopWalk(cat, 'stand', 0);
  const plan = front ? toFront : seated ? seatedSteps : steps;
  const feet = plan.map((row) => stride(t, row));
  for (const leg of cat.joint.legs) {
    const i = leg.s * side < 0 ? 0 : 2;
    loads.push(feet[i].weight, feet[i + 1].weight);
  }
  if (u === 0) return -63;

  const { hips, lumbar, ribs, chest, legs, tail } = cat.joint;
  const travel = front ? view : 2 * view;
  const shoulders = (f) => view - travel * curve(0.05, 0.914, f);
  const pelvis = (f) => view - travel * curve(0.135, 0.985, f);
  const bearing = shoulders(t), rear = pelvis(t);
  const twist = side * (rear - bearing);
  const [a, b, c, d] = feet.map((f) => f.lift);
  const sway = 0.043 * side * (a - c);
  const shift = 0.029 * side * (b - d);
  const bob = -0.026 * (a + c) - 0.029 * pulse(t, 0, 1);
  const rock = (seated ? 0.037 : -0.015) * (b + d);
  for (const leg of legs) {
    const i = leg.s * side < 0 ? 0 : 2;
    step(leg, feet[i], true, seated, side * (feet[i].angle - bearing), sway, bob);
    step(leg, feet[i + 1], false, seated, side * (feet[i + 1].angle - rear), shift, rock);
    move([leg.haunch, leg.knee, leg.hock, leg.foot], twist, 0, 0);
  }
  move([hips], twist, shift, rock);
  move([lumbar], 0.71 * twist, 0.7 * shift, 0.6 * rock);
  move([ribs], 0.23 * twist, 0.7 * sway, 0.7 * bob);
  move([chest], 0, sway, bob);
  look(cat, t, side, front, bearing, sway, bob);
  sweep(tail, t, side, seated, front, bearing, rear, shift, rock, pelvis);
  syncBones(cat);
  return (-side * bearing) / rad;
}
