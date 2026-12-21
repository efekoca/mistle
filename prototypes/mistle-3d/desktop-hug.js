// Kiri lies down around the snowball, rests its chin on it, rubs a cheek
// against the snow and pats it away. The ball never leaves the ground, so the
// whole hug is posed around a point that Desk can place on its own.
import { curlPose } from './curl-pose.js';
import { pose, solveJoint, syncBones, tailCount, tailLength, upperLength, foreLength } from './motion.js';
import { catchSocket, right, up } from './desktop-contact.js';
import { bridge, snapshot } from './pose-bridge.js';
import { curve, mix, pi, q, tau, v } from './shape.js';

export const holdSamples = 253;
export const followSamples = 121;
const holdSeconds = 6.44;
const last = holdSamples - 1;
const scale = 18;
const radius = 8 / scale;
const pad = 0.1173;
// The paw drives the ball for five samples and lets go at this speed (pt/s).
const thrust = 5;
const launch = [92, -66];

const toCamera = right.clone().cross(up);
const forward = v(0, 0, 1);

// The point on the cat's midline seen at a socket, in points from the anchor.
function ballPoint([x, y]) {
  const p = right.clone().multiplyScalar(x / scale).addScaledVector(up, -y / scale);
  return p.addScaledVector(toCamera, -p.x / toCamera.x);
}

// Monotone cubic through [sample, value] keys. It never overshoots a key,
// so a paw or a chin that has arrived stays where it is.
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

// All channels run on the samples of the hold and carry on through the
// follow-through, where one sample lasts a little less than in the hold.
// Samples in which the end of the leap turns into the hug.
export const arrival = 24;
// The same quiet pose before, between and after the rubs and the roll, eyes
// closed and chin on the snow. Desk leaves the hug through whichever is closest.
export const rests = [56, 127, 198];
const cycle = rests[1] - rests[0];
const stir = (x) => rests.slice(1).reduce((sum, end) => sum + curve(end - cycle, end - cycle + 14, x) * curve(end, end - 14, x), 0);
const lie = keyed([0, 0.5], [44, 1], [268, 1], [348, 0]);
const chestLift = together([0, [0, 0.02, 0]], [48, [0, 0.05, 0.02]], [204, [0, 0.05, 0.02]],
  [224, [0, 0.14, 0]], [243, [0, 0.09, -0.07]], [252, [0, 0.16, 0.09]], [276, [0, 0.13, 0.02]], [348, [0, 0, 0]]);
const rub = keyed([60, 0], [73, 1], [90, -0.65], [107, 1], [122, 0]);
// Flop onto the far hip, wriggle there twice, roll back.
const flop = keyed([127, 0], [150, 0.38], [161, 0.25], [173, 0.38], [198, 0]);
const kick = (x) => Math.sin(pi * curve(148, 162, x)) + 0.8 * Math.sin(pi * curve(170, 185, x));
// The hindquarters wind up just before the pat.
const wiggle = (x) => curve(218, 226, x) * curve(249, 242, x) * Math.sin(tau * (x - 218) / 10.5);
// The paw swings from the ball's flank to the back of it as it strikes.
const swing = keyed([240, 0.95], [252, 0.42]);
const headAt = together([0, [-0.05, 1.52, 0.9]], [34, [-0.07, 1.47, 0.9]], [56, [-0.05, 1.33, 0.98]],
  [198, [-0.05, 1.33, 0.98]], [220, [-0.08, 1.48, 0.86]], [243, [-0.08, 1.43, 0.79]], [252, [-0.07, 1.45, 0.92]],
  [284, [-0.08, 1.47, 0.86]]);
const look = together([0, [0.16, -0.5, 0]], [34, [0.24, -0.6, 0]], [56, [0.2, -0.62, -0.12]], [127, [0.2, -0.62, -0.12]],
  [150, [0.16, -0.7, -0.3]], [175, [0.16, -0.7, -0.28]], [198, [0.2, -0.62, -0.12]], [220, [0.2, -0.6, 0.02]], [243, [0.25, -0.52, 0.04]],
  [252, [0.1, -0.4, 0]], [284, [-0.03, -0.38, 0.03]]);
const attend = keyed([264, 1], [342, 0]);
const chin = keyed([30, 0], [56, 1], [198, 1], [216, 0]);
const drowsy = keyed([38, 0], [56, 1], [198, 1], [210, 0]);
const smile = keyed([0, 0.3], [50, 1], [202, 1], [230, 0.55], [300, 0.4]);

export function hugSocket(x) {
  const push = Math.max(0, x - (last - thrust)) * holdSeconds / last;
  const travel = push ** 2 / (2 * thrust * holdSeconds / last);
  return [rolled(x) + launch[0] * travel, catchSocket[1] + launch[1] * travel];
}
const rolled = (x) => pull(x) + 0.6 * rub(x) + 3 * flop(x);
const pull = keyed([0, catchSocket[0]], [10, catchSocket[0]], [46, 22.4], [212, 22.4], [234, 23], [243, 22.4], [247, 22.4]);

// The collar turns just far enough for the bell to hang beside the snow.
function clearBell(cat, ball, weight) {
  if (!weight) return;
  const { neck, bell } = cat.joint;
  const hook = bell.p.clone().sub(neck.p), hang = bell.q.clone();
  const axis = v(0, 1, 0).applyQuaternion(neck.q);
  const body = bell.getObjectByName('BellBody').position;
  const place = (angle) => {
    const turn = q().setFromAxisAngle(axis, -angle);
    bell.p.copy(hook).applyQuaternion(turn).add(neck.p);
    bell.q.copy(hang).premultiply(turn);
    return body.clone().applyQuaternion(bell.q).add(bell.p).distanceTo(ball) - radius - 0.17;
  };
  if (place(0) >= 0) return;
  let a = 0, b = 1.7;
  for (let i = 0; i < 24; i++) {
    const m = (a + b) / 2;
    if (place(m) < 0) a = m; else b = m;
  }
  place(b * weight);
}

// Two rigid links. The elbow folds back and away from the ribs.
function arm({ s, shoulder, elbow, wrist, paw }, sh, grip, turn, pole) {
  paw.p.copy(grip);
  paw.q.copy(turn);
  wrist.p.copy(grip).add(v(0, 0.0397, -0.099).applyQuaternion(q(0, -s * 0.062)).applyQuaternion(turn));
  const reach = wrist.p.clone().sub(sh);
  const limit = upperLength + foreLength - 0.03;
  if (reach.length() > limit) sh = wrist.p.clone().addScaledVector(reach.normalize(), -limit);
  shoulder.p.copy(sh);
  solveJoint(elbow.p, sh, wrist.p, upperLength, foreLength, pole);
  shoulder.q.setFromUnitVectors(forward, elbow.p.clone().sub(sh).normalize());
  elbow.q.setFromUnitVectors(forward, wrist.p.clone().sub(elbow.p).normalize());
  wrist.q.copy(elbow.q);
}

// Roll a bone towards the far side, about a line just above the snow.
function lean(bone, angle) {
  const turn = q(0, 0, -angle);
  bone.p.y -= 0.2;
  bone.p.applyQuaternion(turn);
  bone.p.y += 0.2;
  bone.q.premultiply(turn);
}

// The flank bulges as it takes the weight. Keep it on top of the snow.
function restOnGround(cat, tip) {
  if (!tip) return;
  syncBones(cat);
  const coat = cat.root.getObjectByName('Coat');
  const p = v();
  let low = 0;
  for (let i = 0; i < coat.geometry.attributes.position.count; i++)
    low = Math.min(low, coat.getVertexPosition(i, p).applyMatrix4(coat.matrixWorld).y);
  const { hips, lumbar, ribs, tail } = cat.joint;
  for (const b of [hips, lumbar, ...tail]) b.p.y -= low;
  ribs.p.y -= 0.6 * low;
}

// The hips roll above planted hind paws. The near one can kick.
function hindLeg({ s, haunch, knee, hock, foot }, tip, kick) {
  const thigh = knee.p.distanceTo(haunch.p), shin = hock.p.distanceTo(knee.p);
  const pole = knee.p.clone().sub(haunch.p);
  lean(haunch, tip);
  if (kick) {
    const toe = foot.p.clone().sub(hock.p);
    const flick = q(-0.5 * kick);
    hock.p.add(v(0, 0.02 * kick, 0.12 * kick));
    foot.p.copy(hock.p).add(toe.applyQuaternion(flick));
    foot.q.premultiply(flick);
    hock.q.premultiply(flick);
  }
  const reach = haunch.p.distanceTo(hock.p);
  if (reach < thigh + shin && reach > Math.abs(thigh - shin)) solveJoint(knee.p, haunch.p, hock.p, thigh, shin, pole);
  knee.q.setFromUnitVectors(forward, hock.p.clone().sub(knee.p).normalize());
}

// Height at which the face comes to rest on the snow.
function chinRest(cat, ball) {
  const { head } = cat.joint;
  const p = v();
  let y = -Infinity;
  for (const name of ['Ginger', 'Nose', 'Smile']) {
    const mesh = cat.root.getObjectByName(name);
    const { position } = mesh.geometry.attributes;
    for (let i = 0; i < position.count; i++) {
      p.fromBufferAttribute(position, i).applyQuaternion(head.q);
      const gap = radius ** 2 - (head.p.x + p.x - ball.x) ** 2 - (head.p.z + p.z - ball.z) ** 2;
      if (gap > 0) y = Math.max(y, ball.y + Math.sqrt(gap) - p.y);
    }
  }
  return y;
}

function turnHead({ head, ears }, place, turn) {
  const from = head.p.clone(), back = head.q.clone().invert();
  head.p.copy(place);
  head.q.copy(turn);
  const delta = head.q.clone().multiply(back);
  for (const ear of ears) {
    ear.p.sub(from).applyQuaternion(delta).add(head.p);
    ear.q.premultiply(delta);
  }
}

// Lie down and get up as for a nap, one breath to a cycle.
function nest(cat, f, x, folds = 1) {
  pose(cat, 0);
  const seated = cat.joint.tail.map((b) => [b.p.clone(), b.q.clone()]);
  curlPose(cat, f, { nesting: folds, restTime: 192 * (x / cycle), dreamTime: 0 });
  const w = curve(27, 0, f);
  cat.joint.tail.forEach((b, i) => { b.p.lerp(seated[i][0], w); b.q.slerp(seated[i][1], w); });
}

// Shift the weight from hip to hip over planted feet.
function roll(cat, x, tip) {
  const { hips, lumbar, ribs, chest, legs, tail } = cat.joint;
  lean(hips, tip);
  lean(lumbar, 0.8 * tip);
  lean(ribs, 0.5 * tip);
  lean(chest, 0.3 * tip);
  tail.forEach((b, i) => lean(b, tip * (1 - i / tailCount)));
  restOnGround(cat, tip);
  for (const leg of legs) hindLeg(leg, tip, leg.s < 0 ? kick(x) : 0);
  const lift = v(...chestLift(x));
  chest.p.add(lift);
  ribs.p.addScaledVector(lift, 0.5);
  lumbar.p.addScaledVector(lift, 0.15);
}

function nuzzle(cat, x, tip, ball, held) {
  const { chest, neck, head, ears, bell } = cat.joint;
  const place = head.p.clone().lerp(v(...headAt(x)), held);
  place.x += 0.05 * rub(x) + 0.1 * tip;
  place.z += 0.03 * rub(x);
  const [pitch, yaw, tilt] = look(x);
  turnHead(cat.joint, place, head.q.clone().slerp(q(pitch, yaw + 0.06 * rub(x), tilt - 0.17 * rub(x)), held));
  const settled = chin(x);
  if (settled) {
    const drop = settled * (chinRest(cat, ball) - head.p.y);
    for (const b of [head, ...ears]) b.p.y += drop;
  }

  const collar = head.p.clone().lerp(chest.p, 0.56).add(v(0, -0.05, 0.08));
  const from = neck.p.clone(), back = neck.q.clone().invert();
  neck.p.lerp(collar, held);
  neck.q.slerp(q(0.34, -0.5, -0.08), held);
  bell.p.sub(from).applyQuaternion(back).applyQuaternion(neck.q).add(neck.p);
  clearBell(cat, ball, curve(last + 26, last, x));
}

function clasp(cat, leg, x, tip, ball, held) {
  const { s, shoulder, elbow, paw } = leg;
  const near = s < 0;
  // Knead the snow, one paw after the other.
  const knead = 0.5 + 0.5 * Math.sin((tau * x * holdSeconds) / last / 0.95 + (near ? 0 : pi));
  const press = stir(x) * knead;
  const angle = (near ? 0.24 : 0.1) + 0.2 * press;
  const gap = radius + 0.125 - 0.02 * press;
  const grip = ball.clone().add(v(s * gap * Math.cos(angle), gap * Math.sin(angle), -0.06));
  const palm = q(-0.2, -s * 0.3, -s * (0.45 + angle));
  if (near) {
    // Slip behind the ball, draw back and pat it forwards.
    const behind = curve(206, 228, x);
    const wind = curve(224, 240, x) * curve(247, 241, x);
    const carry = 0.2 * (1 - Math.exp(-Math.max(0, x - last) / 4));
    const side = swing(x);
    grip.lerp(ball.clone().add(v(-gap * Math.sin(side), -0.08, -gap * Math.cos(side))), behind);
    grip.add(v(-0.16 * wind, 0.12 * wind, -0.1 * wind)).add(v(0, 0.5 * carry, carry));
    grip.addScaledVector(toCamera, 0.14 * Math.sin(pi * behind));
    palm.slerp(q(-0.7 + 0.35 * wind, 0.1, 0.1), behind);
  } else {
    // The far leg takes the weight before the near one pushes.
    const stand = curve(200, 217, x);
    grip.lerp(v(0.32, pad, 0.8), stand);
    grip.y += 0.05 * Math.sin(pi * stand);
    palm.slerp(q(0, 0.062), stand);
  }
  const release = near ? curve(258, 284, x) : curve(286, 304, x);
  grip.lerp(paw.p, release);
  grip.y = Math.max(pad, grip.y + 0.05 * Math.sin(pi * release));
  palm.slerp(paw.q, release);
  const pole = v(s * 0.7, -0.35, -1).normalize();
  pole.lerp(elbow.p.clone().sub(shoulder.p).normalize(), release);
  const root = v(s * 0.23, -0.05, 0.02).applyQuaternion(q(0, 0, -0.3 * tip)).add(cat.joint.chest.p);
  arm(leg, shoulder.p.clone().lerp(root, held), grip, palm, pole);
}

function expression(cat, x, held) {
  const face = cat.mouth.morphTargetInfluences;
  face[0] = mix(face[0], smile(x), held);
  const close = drowsy(x);
  const shut = curve(0.47, 1, close);
  for (const [i, group] of cat.eyes.entries()) {
    for (const eye of group) {
      const lids = eye.morphTargetInfluences;
      lids[0] = mix(lids[0], curve(0, 0.67, close) - shut, held);
      lids[1] = mix(lids[1], shut, held);
      eye.position.multiplyScalar(1 - close * held);
    }
    cat.gaze[i].lerp({ x: 0.02, y: -0.03 }, held).multiplyScalar(1 - close * held);
  }
}

// `leap` is the pose in which the cat caught the ball.
export function hugPose(cat, x, leap) {
  const landed = leap ? curve(0, arrival, x) : 1;
  nest(cat, 110 * lie(x), x, landed);
  const socket = hugSocket(Math.min(x, last));
  const ball = ballPoint(socket);
  const held = attend(x);
  const tip = flop(x) + 0.03 * rub(x) + 0.06 * wiggle(x);
  roll(cat, x, tip);
  nuzzle(cat, x, tip, ball, held);
  for (const leg of cat.joint.legs) clasp(cat, leg, x, tip, ball, held);
  wag(cat.joint.tail, x);
  expression(cat, x, held);
  syncBones(cat);
  if (leap) {
    blend(cat, leap, landed);
    clearBell(cat, ball, curve(0, 6, x));
    syncBones(cat);
  }
  return { point: ball, socket };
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

// A swish that starts at the root and runs out to the tip.
function wag(tail, x) {
  const amount = stir(x);
  if (!amount) return;
  const link = tailLength / tailCount;
  const seconds = (x * holdSeconds) / last;
  const dir = v();
  for (let i = 5; i <= tailCount; i++) {
    const u = i / tailCount;
    const swing = 0.3 * curve(0.25, 1, u) * Math.sin(tau * (seconds / 1.5 - 0.34 * u));
    tail[i].q.premultiply(q(0, amount * swing, 0));
    if (i < tailCount) {
      dir.copy(forward).applyQuaternion(tail[i].q);
      tail[i + 1].p.copy(tail[i].p).addScaledVector(dir, link);
    }
  }
}

// Let go of a ball that has gone, and sit up.
export function unclaspPose(cat, u) {
  hugPose(cat, rests[0]);
  if (!u) return;
  const grip = snapshot(cat);
  nest(cat, 110 * curve(0.92, 0, u), rests[0]);
  syncBones(cat);
  blend(cat, grip, curve(0, 0.7, u));
}
