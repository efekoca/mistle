// A fall ends on extended forelegs. The heels follow 50 ms later and
// the spine takes the weight before the tail is free to rise.
import { desktopWalk } from './desktop-walk.js';
import { foreLength, upperLength, solveJoint, syncBones, tailCount, tailLength } from './motion.js';
import { curve, mix, pi, q, v } from './shape.js';

const forward = v(0, 0, 1);
const along = (a, b) => b.p.clone().sub(a.p);
const length = (a, b) => a.p.distanceTo(b.p);

// Keep the pole in the half plane containing the previous elbow or knee.
// Swing the surfaces with the links, retaining their twist about each axis.
function bend(a, joint, end, upper, lower) {
  const top = along(a, joint);
  const base = along(joint, end);
  solveJoint(joint.p, a.p, end.p, upper, lower, top.clone());
  a.q.premultiply(q().setFromUnitVectors(top.normalize(), along(a, joint).normalize()));
  joint.q.premultiply(q().setFromUnitVectors(base.normalize(), along(joint, end).normalize()));
}

const catchAngle = (u) => q(0.42 - 0.87 * curve(0.16, 0.65, u) - 1.54 * curve(0.52, 0.98, u), pi + 0.17);

function plume(tail, root, rotate) {
  const p = root.clone();
  for (const [i, b] of tail.entries()) {
    rotate(b, i / tailCount);
    b.p.copy(p);
    p.addScaledVector(forward.clone().applyQuaternion(b.q), tailLength / tailCount);
  }
}

// At contact the front toes are already at the standing footprints.
// Deflect the pelvis around the planted heels, never sliding a footprint.
export function support(cat, t, mode = 'absorb') {
  desktopWalk(cat, 'stand', 0);
  if (t >= 1) return 0;
  const { hips, lumbar, legs, tail } = cat.joint;
  const light = mode === 'softLand';
  const lifting = mode === 'scoop';
  const planted = mode === 'cushion';
  const hind = planted ? 0 : curve(lifting ? 0.87 : 0.1, 0, t);
  const rear = lifting ? 0 : curve(0.055, 0.305, t) * curve(0.89, 0.305, t) * (light || planted ? 0.39 : 1);
  const shift = 0.064 * hind - 0.103 * rear;
  hips.p.y += shift;
  lumbar.p.y += shift * 0.54;
  hips.q.multiply(q(0.06 * hind - 0.095 * rear));
  for (const { haunch, knee, hock, foot } of legs) {
    const thigh = length(haunch, knee);
    const shin = length(knee, hock);
    const heel = along(foot, hock);
    haunch.p.y += shift;
    knee.p.y += shift * 0.84;
    foot.p.y += 0.085 * hind;
    const tuck = q(-0.185 * rear - 0.045 * hind);
    hock.p.copy(heel.applyQuaternion(tuck)).add(foot.p);
    hock.q.premultiply(tuck);
    bend(haunch, knee, hock, thigh, shin);
  }
  plume(tail, tail[0].p.clone().add(v(0, shift, 0)), (b, u) => {
    const lag = 0.13 * u;
    if (planted) return;
    const rise = lifting ? curve(lag, 0.84 + lag, t) : curve(0.08 + lag, 0.86 + lag, t);
    const flick = lifting ? 0 : 0.12 * Math.sin(pi * rise) * curve(0.46, 1, u);
    b.q.slerp(catchAngle(u), 1 - rise).premultiply(q(-flick));
  });
  syncBones(cat);
  if (planted) return 0.72 * curve(0, 0.23, t) * curve(0.86, 0.23, t);
  return (light ? 0.47 : 1.05) * curve(0, 0.185, t) * curve(0.79, 0.185, t);
}

// Reorient from the actual height and phase of the grip. The toes uncurl
// first, then the pelvis levels. The tail tip lags the rotation at its base.
export function rightInAir(cat, t) {
  const start = new Map(cat.bones.map((b) => [b, { p: b.p.clone(), q: b.q.clone() }]));
  const { head, neck, ears, bell, tail, legs } = cat.joint;
  const mouth = cat.mouth.morphTargetInfluences[0];
  const whiskers = cat.whiskers.flat().map((w) => w.quaternion.clone());
  const gaze = cat.gaze.map((g) => g.clone());
  support(cat, 0);
  const body = curve(0, 1, t);
  const spread = curve(0, 0.84, t);
  const lift = Math.sin(pi * body);
  const standing = legs.map(({ knee, hock, haunch, foot, paw, wrist }) => ({
    thigh: length(haunch, knee), shin: length(knee, hock), heel: length(hock, foot),
    offset: along(wrist, paw).applyQuaternion(paw.q.clone().invert()),
  }));
  for (const b of cat.bones) {
    const src = start.get(b);
    b.p.lerp(src.p, 1 - body);
    b.q.slerp(src.q, 1 - body);
  }
  for (const [i, { s, shoulder, elbow, wrist, paw, haunch, knee, hock, foot }] of legs.entries()) {
    const to = standing[i];
    // The wrist turns inside the paw. Its offset is a rigid link.
    const initial = along(start.get(wrist), start.get(paw));
    const local = initial.clone().applyQuaternion(start.get(paw).q.clone().invert());
    paw.q.copy(start.get(paw).q).slerp(q(0, s * 0.043), spread);
    local.lerp(to.offset, body).setLength(initial.length());
    paw.p.z += 0.041 * lift;
    paw.p.x += s * 0.023 * lift;
    wrist.p.copy(paw.p).sub(local.applyQuaternion(paw.q));
    bend(shoulder, elbow, wrist, upperLength, foreLength);
    wrist.q.copy(elbow.q);

    const link = (a, b, target) => mix(length(start.get(a), start.get(b)), target, body);
    const heel = along(foot, hock).setLength(link(foot, hock, to.heel));
    foot.p.y -= 0.027 * lift;
    foot.p.z -= 0.04 * lift;
    hock.p.copy(foot.p).add(heel);
    const axis = forward.clone().applyQuaternion(hock.q);
    hock.q.premultiply(q().setFromUnitVectors(axis, heel.normalize().negate()));
    bend(haunch, knee, hock, link(haunch, knee, to.thigh), link(knee, hock, to.shin));
  }
  // Follow the gaze down as the feet seek support.
  const before = head.q.clone().invert();
  head.q.multiply(q(0.115 * lift));
  const delta = head.q.clone().multiply(before);
  for (const ear of ears) {
    ear.p.copy(ear.position).applyQuaternion(head.q).add(head.p);
    ear.q.premultiply(delta);
  }
  bell.p.copy(bell.position).applyQuaternion(neck.q).add(neck.p);
  cat.mouth.morphTargetInfluences[0] = mix(mouth, cat.mouth.morphTargetInfluences[0], body);
  cat.whiskers.flat().forEach((w, i) => w.quaternion.slerp(whiskers[i], 1 - body));
  cat.gaze.forEach((g, i) => g.lerp(gaze[i], 1 - body));
  plume(tail, tail[0].p, (b, u) => {
    b.q.copy(start.get(b).q).slerp(catchAngle(u), curve(0.08 * u, 0.94 + 0.06 * u, t));
  });
  syncBones(cat);
}

const balance = (u, amount) => catchAngle(u).premultiply(q(amount * (0.48 - 0.96 * curve(0.23, 0.83, u))));

// Slide the shoulder blades forward, keeping a little flex at the elbow.
// The feet trail the wrists and the spine pitches toward the landing.
export function brace(cat, amount) {
  support(cat, 0);
  if (!amount) return;
  const { head, neck, ears, bell, chest, ribs, legs, tail } = cat.joint;
  ribs.p.y -= 0.024 * amount;
  chest.p.addScaledVector(v(0, -0.06, 0.055), amount);
  neck.p.addScaledVector(v(0, -0.072, 0.062), amount);
  neck.q.multiply(q(0.106 * amount));
  bell.p.copy(bell.position).applyQuaternion(neck.q).add(neck.p);
  bell.q.copy(neck.q).multiply(bell.quaternion);
  head.p.addScaledVector(v(0, -0.075, 0.077), amount);
  const before = head.q.clone().invert();
  head.q.multiply(q(0.365 * amount, 0.14 * amount));
  const delta = head.q.clone().multiply(before);
  for (const ear of ears) {
    ear.p.copy(ear.position).applyQuaternion(head.q).add(head.p);
    ear.q.premultiply(delta);
  }
  for (const g of cat.gaze) g.y -= 0.039 * amount;
  for (const { s, shoulder, elbow, wrist, paw, haunch, knee, hock, foot } of legs) {
    const offset = along(wrist, paw).applyQuaternion(q(0.55 * amount));
    shoulder.p.addScaledVector(v(0, -0.117, 0.172), amount);
    wrist.p.addScaledVector(v(s * 0.055, -0.173, 0.365 - s * 0.027), amount);
    paw.p.copy(wrist.p).add(offset);
    paw.q.premultiply(q(0.55 * amount));
    bend(shoulder, elbow, wrist, upperLength, foreLength);
    wrist.q.copy(elbow.q);

    const thigh = length(haunch, knee), shin = length(knee, hock);
    const heel = along(foot, hock).applyQuaternion(q(0.255 * amount));
    foot.p.addScaledVector(v(s * 0.05, -0.233, -0.237 + s * 0.038), amount);
    foot.q.premultiply(q(0.38 * amount));
    hock.p.copy(foot.p).add(heel);
    hock.q.premultiply(q(0.255 * amount));
    bend(haunch, knee, hock, thigh, shin);
  }
  plume(tail, tail[0].p, (b, u) => b.q.copy(balance(u, amount)));
  syncBones(cat);
}

export function openInAir(cat, t) {
  const start = new Map(cat.bones.map((b) => [b, { p: b.p.clone(), q: b.q.clone() }]));
  const { tail, legs, ears, head, bell, neck } = cat.joint;
  const lids = cat.eyes.flat().map((eye) => [...eye.morphTargetInfluences]);
  const mouth = cat.mouth.morphTargetInfluences[0];
  brace(cat, 0.5);
  const u = curve(0, 1, t);
  const blend = (a, b) => mix(length(start.get(a), start.get(b)), length(a, b), u);
  const links = legs.map(({ haunch, knee, hock, foot }) =>
    [blend(haunch, knee), blend(knee, hock), blend(hock, foot)]);
  for (const b of cat.bones) {
    const src = start.get(b);
    b.p.lerp(src.p, 1 - u);
    b.q.slerp(src.q, 1 - u);
  }
  for (const [i, { shoulder, elbow, wrist, paw, haunch, knee, hock, foot }] of legs.entries()) {
    paw.p.copy(along(wrist, paw).setLength(length(start.get(wrist), start.get(paw)))).add(wrist.p);
    bend(shoulder, elbow, wrist, upperLength, foreLength);
    wrist.q.copy(elbow.q);
    const [thigh, shin, heel] = links[i];
    const axis = forward.clone().applyQuaternion(hock.q).multiplyScalar(heel);
    foot.p.copy(hock.p).add(axis);
    bend(haunch, knee, hock, thigh, shin);
  }
  plume(tail, tail[0].p, (b, s) => {
    const lag = 0.16 * s;
    b.q.copy(start.get(b).q).slerp(balance(s, 0.5),
      curve(lag, 1, t));
  });
  for (const ear of ears) ear.p.copy(ear.position).applyQuaternion(head.q).add(head.p);
  bell.p.copy(bell.position).applyQuaternion(neck.q).add(neck.p);
  cat.eyes.flat().forEach((eye, i) => {
    eye.morphTargetInfluences.forEach((w, j, a) => { a[j] = mix(lids[i][j], w, curve(0, 0.56, t)); });
  });
  cat.mouth.morphTargetInfluences[0] = mix(mouth, cat.mouth.morphTargetInfluences[0], u);
  syncBones(cat);
  return u;
}
