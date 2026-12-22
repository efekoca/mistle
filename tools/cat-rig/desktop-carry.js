import { foreLength, pose, syncBones, tailCount, tailLength, upperLength } from './motion.js';
import { carryPose } from './carry-pose.js';
import { stockings, unfolded } from './carry-fur.js';
import { lids } from './affection.js';
import { desktopWalk } from './desktop-walk.js';
import { support, rightInAir } from './desktop-landing.js';
import { curve, pi, q, tau, v } from './shape.js';

const fullHeight = 0.94;
const liftDuration = 0.72;
const hangPeriod = 5.37;
// In-between frames only. The renderer keeps the exact source at
// release and all rows arrive on the same front paw contact.
const hangSteps = 13, hangRows = 12;
const liftSteps = 10, liftRows = 22;
export const dropTracks = {
  lower: hangSteps + 2, fallHang: (hangRows - 1) * hangSteps, fallLift: liftRows * liftSteps,
  absorb: 31, softLand: 31, scoop: 25, extend: 25, cushion: 21,
};
const forward = v(0, 0, 1);
const clamp = (n, a, b) => Math.min(b, Math.max(a, n));
const wardrobe = new WeakMap();

function dress(cat, height = 0) {
  let update = wardrobe.get(cat);
  if (!update) {
    if (!height) return;
    update = stockings(cat);
    wardrobe.set(cat, update);
  }
  update(height, false);
  cat.root.updateMatrixWorld(true);
}

export function clearCarry(cat) {
  dress(cat, 0);
}

// Layer the live carry-pose waves using integer harmonics of the 5.37 s sway
// period so the hanging loop closes cleanly, then strip the carry height.
function poseCarry(cat, height, falling, phase, close) {
  if (!height) {
    pose(cat, 0);
    dress(cat, 0);
    return;
  }
  const hang = curve(0, 0.72, height);
  const trail = curve(0, 0.94, height);
  let seatedTail;
  if (trail < 1) {
    pose(cat, 0);
    seatedTail = cat.joint.tail.map((b) => b.q.clone());
  }
  carryPose(cat, { height, falling, motion: 0 });
  const brace = falling * hang;
  const { legs, tail, head, neck, bell, ears } = cat.joint;

  for (const { s, shoulder, elbow, wrist, paw, hock, foot } of legs) {
    const wave = Math.sin(3 * tau * phase - 0.55 * s);
    const w = hang * wave;
    const reach = wrist.p.clone().sub(shoulder.p).applyQuaternion(q(0.026 * w));
    const curl = q(0.057 * w);
    paw.p.sub(wrist.p).applyQuaternion(curl);
    paw.q.premultiply(curl);
    wrist.p.copy(shoulder.p).add(reach);
    paw.p.add(wrist.p);
    const length = reach.length();
    const along = (upperLength ** 2 + length ** 2 - foreLength ** 2) / (2 * length);
    const back = v(0, -reach.z, reach.y).normalize();
    elbow.p
      .copy(shoulder.p)
      .addScaledVector(reach, along / length)
      .addScaledVector(back, Math.sqrt(Math.max(0, upperLength ** 2 - along ** 2)));
    shoulder.q.setFromUnitVectors(forward, reach.subVectors(elbow.p, shoulder.p).normalize());
    elbow.q.setFromUnitVectors(forward, reach.subVectors(wrist.p, elbow.p).normalize());
    wrist.q.copy(elbow.q);

    const wt = trail * wave;
    hock.q.premultiply(q(0.037 * wt));
    foot.p.copy(foot.position).applyQuaternion(hock.q).add(hock.p);
    foot.q.premultiply(q(0.064 * wt));
  }

  const p = tail[0].p.clone();
  const tangent = v();
  for (const [i, bone] of tail.entries()) {
    const u = i / tailCount;
    const tip = curve(0.5, 1, u);
    const wave = Math.sin(3 * tau * phase - 3.6 * u);
    const dip = 0.58 + 0.58 * curve(0, 0.35, u) - 2.95 * curve(0.35, 0.99, u);
    const target = q(dip + 0.18 * tip * wave, pi + 0.35 + 0.095 * wave);
    if (trail < 1) bone.q.copy(seatedTail[i]).slerp(target, trail);
    else bone.q.copy(target);
    bone.p.copy(p);
    p.addScaledVector(tangent.copy(forward).applyQuaternion(bone.q), tailLength / tailCount);
  }

  const look = hang * Math.sin(2 * tau * phase);
  const tilt0 = hang * (0.12 - 0.085 * brace);
  const tilt1 = hang * (0.12 + 0.081 - 0.085 * brace) + 0.037 * look;
  head.p.y += 0.009 * look;
  head.q
    .multiply(q(0.115 * hang + 0.102 * brace, -0.184 * hang, tilt0).invert())
    .multiply(q(0.115 * hang + 0.102 * brace, -0.184 * hang + 0.048 * look, tilt1));
  neck.q
    .multiply(q(0.056 * brace, -0.078 * hang, 0.23 * tilt0).invert())
    .multiply(q(0.056 * brace, -0.078 * hang, 0.23 * tilt1));
  bell.p.copy(bell.position).applyQuaternion(neck.q).add(neck.p);
  bell.q.copy(neck.q).multiply(bell.quaternion);

  for (const [i, ear] of ears.entries()) {
    const s = i ? 1 : -1;
    const perk0 = (0.074 + 0.021 * s) * hang;
    const perk1 = perk0 + 0.022 * look;
    ear.p.copy(ear.position).applyQuaternion(head.q).add(head.p);
    ear.q
      .copy(head.q)
      .multiply(ear.quaternion)
      .multiply(q(perk0, -s * perk0, s * perk0).invert())
      .multiply(q(perk1, -s * perk1, s * perk1));
    lids(cat, i, close, -0.011 * look, 0);
  }

  // The desktop engine moves and swings the resident in screen space;
  // remove the carry height from every bone so no net lift is baked in.
  for (const b of cat.bones) b.p.y -= height;
  syncBones(cat);
  dress(cat, height);
}

// Absorb touchdown over the rising pose using carry-pose's compression offsets,
// preserving the elbow bend plane and socket attachments from desktopWalk.
function compress(cat, press) {
  const { lumbar, ribs, chest, legs, tail, head, neck, bell, ears } = cat.joint;
  lumbar.p.y -= 0.033 * press;
  lumbar.q.multiply(q(0.052 * press));
  ribs.p.y -= 0.079 * press;
  ribs.q.multiply(q(0.12 * press));
  chest.p.add(v(0, -0.115 * press, 0.034 * press));
  chest.q.multiply(q(0.19 * press));

  for (const { shoulder, elbow, wrist } of legs) {
    const prevAxis = wrist.p.clone().sub(shoulder.p);
    const prevUpper = elbow.p.clone().sub(shoulder.p);
    const prevFore = wrist.p.clone().sub(elbow.p).normalize();
    const prevPole = prevUpper
      .clone()
      .addScaledVector(prevAxis, -prevUpper.dot(prevAxis) / prevAxis.lengthSq());
    if (prevPole.lengthSq() < 1e-10) prevPole.set(0, -prevAxis.z, prevAxis.y);
    prevPole.normalize();
    prevAxis.normalize();
    prevUpper.normalize();

    shoulder.p.add(v(0, -0.115 * press, 0.026 * press));
    const reach = wrist.p.clone().sub(shoulder.p);
    const length = reach.length();
    const axis = reach.clone().divideScalar(length);
    const along = (upperLength ** 2 + length ** 2 - foreLength ** 2) / (2 * length);
    const bend = Math.sqrt(Math.max(0, upperLength ** 2 - along ** 2));
    const pole = prevPole.clone().applyQuaternion(q().setFromUnitVectors(prevAxis, axis));
    pole.addScaledVector(axis, -pole.dot(axis));
    if (pole.lengthSq() < 1e-10) pole.set(0, -axis.z, axis.y);
    pole.normalize();
    elbow.p.copy(shoulder.p).addScaledVector(axis, along).addScaledVector(pole, bend);
    shoulder.q.premultiply(q().setFromUnitVectors(prevUpper, elbow.p.clone().sub(shoulder.p).normalize()));
    elbow.q.premultiply(q().setFromUnitVectors(prevFore, wrist.p.clone().sub(elbow.p).normalize()));
    wrist.q.copy(elbow.q);
  }

  const p = tail[0].p.clone();
  const tangent = v();
  for (const [i, bone] of tail.entries()) {
    const tip = curve(0.5, 1, i / tailCount);
    bone.q.premultiply(q(-0.17 * press * tip));
    bone.p.copy(p);
    p.addScaledVector(tangent.copy(forward).applyQuaternion(bone.q), tailLength / tailCount);
  }

  head.p.add(v(0, -0.132 * press, 0.04 * press));
  head.q.multiply(q(0.092 * press));
  neck.p.add(v(0, -0.122 * press, 0.039 * press));
  neck.q.multiply(q(0.077 * press));
  bell.p.copy(bell.position).applyQuaternion(neck.q).add(neck.p);
  bell.q.copy(neck.q).multiply(bell.quaternion).multiply(q(-0.095 * press));
  cat.mouth.morphTargetInfluences[0] = Math.min(1, cat.mouth.morphTargetInfluences[0] + 0.38 * press);

  const close = 0.28 * press;
  const shut = curve(0.47, 1, close);
  const half = curve(0, 0.67, close) - shut;
  for (const [i, ear] of ears.entries()) {
    const s = i ? 1 : -1;
    const perk = -0.15 * press;
    ear.p.copy(ear.position).applyQuaternion(head.q).add(head.p);
    ear.q.copy(head.q).multiply(ear.quaternion).multiply(q(perk, -s * perk, s * perk));
    for (const [j, w] of cat.whiskers[i].entries()) {
      const fan = 0.036 * press * (1 - 0.22 * j);
      w.quaternion.multiply(q(0, -s * fan, -s * 0.057 * press));
    }
    cat.gaze[i].y -= 0.013 * press;
    cat.gaze[i].multiplyScalar(1 - close);
    for (const eye of cat.eyes[i]) {
      const weights = eye.morphTargetInfluences;
      if (weights[1] < shut) weights[1] = shut;
      weights[0] = Math.min(1 - weights[1], Math.max(weights[0], half));
      eye.position.multiplyScalar(1 - close);
    }
  }
  syncBones(cat);
}

// 0.50 s: cushion the landing (peak at 0.08 s), then rise straight to stand.
function land(cat, t) {
  const press = 0.41 * curve(0, 0.16, t) * curve(0.46, 0.16, t);
  const rise = clamp((t - 0.11) / 0.89, 0, 1);
  if (t >= 1) desktopWalk(cat, 'stand', 0);
  else desktopWalk(cat, 'rise', rise);
  if (press > 0) compress(cat, press);
  dress(cat, 0);
}

function descend(cat, hold, amount, u, duration = 0.16) {
  const height = hold ? fullHeight : fullHeight * amount;
  const phase = hold ? amount : ((amount - 1) * liftDuration) / hangPeriod;
  if (u >= 1) {
    support(cat, 0);
    dress(cat, 0);
    return;
  }
  poseCarry(cat, height, 0, phase + (u * duration) / hangPeriod, 0);
  if (u > 0) {
    rightInAir(cat, u);
    dress(cat, cat.joint.legs.map((leg) => Math.max(Math.min(height, 0.16), unfolded(leg))));
  }
}

export function desktopCarry(cat, id, t) {
  if (!Number.isFinite(t)) throw new RangeError('Expected finite normalized time t, got ' + t);
  if (id === 'hang' || id === 'hangHalf' || id === 'hangShut') {
    const u = ((t % 1) + 1) % 1;
    poseCarry(cat, fullHeight, 0, u, id === 'hangHalf' ? 0.5 : id === 'hangShut' ? 1 : 0);
    return;
  }
  const u = clamp(t, 0, 1);
  if (id === 'lift') {
    poseCarry(cat, fullHeight * u, 0, ((u - 1) * liftDuration) / hangPeriod, 0);
  } else if (id === 'lower') {
    descend(cat, true, 0, u);
  } else if (id === 'fallHang' || id === 'fallLift') {
    const frame = Math.round(u * (dropTracks[id] - 1));
    const hold = id === 'fallHang';
    const steps = hold ? hangSteps : liftSteps;
    const row = Math.floor(frame / steps);
    descend(cat, hold, hold ? (row + 1) / hangRows : row / liftRows, (1 + frame % steps) / (steps + 1));
  } else if (id === 'absorb' || id === 'softLand' || id === 'cushion') {
    const press = support(cat, u, id);
    if (press > 0) compress(cat, press);
    dress(cat, 0);
  } else if (id === 'extend') {
    // Pick up the sway in its forward direction before the grip settles.
    descend(cat, true, 0, 1 - u, -0.56 * 1.05);
  } else if (id === 'scoop') {
    support(cat, 1 - u, id);
    dress(cat, 0);
  } else if (id === 'land') {
    land(cat, u);
  } else {
    throw new RangeError('Unknown carry clip ' + id);
  }
}
