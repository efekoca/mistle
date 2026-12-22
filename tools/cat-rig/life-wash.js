import { Color, Float32BufferAttribute, Matrix4, MeshStandardMaterial } from 'three';
import { lids } from './affection.js';
import { faceZ } from './kitten.js';
import { resetWash, washSleeve } from './life-wash-sleeve.js';
import { foreLength, pose, solveJoint, syncBones, tailCount, tailLength, upperLength } from './motion.js';
import { curve, mesh, mix, pi, q, surface, tau, v } from './shape.js';

const clamp01 = (x) => (x <= 0 ? 0 : x >= 1 ? 1 : x);
const span = (f, a, b, c, d) => curve(a, b, f) * (1 - curve(c, d, f));
const pulse = (f, a, b) => Math.sin(pi * curve(a, b, f));
const arch = (t) => 4 * t * (1 - t);

const axisX = v(1, 0, 0);
const basis = new Matrix4();

// Keep +Z along the limb and +X across its bend.
function orient(out, z, across) {
  const y = v().crossVectors(z, across).normalize();
  const x = v().crossVectors(y, z);
  return out.setFromRotationMatrix(basis.makeBasis(x, y, z));
}

// The planted wrist stays in its footprint. As the other paw lifts, ease
// its elbow out from the ribs and let both segments share the hinge axis.
function foreleg({ shoulder, elbow, wrist }, lift = 0, reach = 0) {
  const axis = wrist.p.clone().sub(shoulder.p);
  const pole = v(0, -axis.z, axis.y).normalize();
  pole.lerp(v(-0.39 - 0.36 * reach, -0.94 - 0.21 * reach, -0.32 - 0.1 * reach), lift);
  // Let the paw unfold before tucking the elbow back under the chest.
  pole.x += 7 * reach * lift * (1 - lift) ** 3;
  solveJoint(elbow.p, shoulder.p, wrist.p, upperLength, foreLength, pole);
  const upper = elbow.p.clone().sub(shoulder.p).normalize();
  const lower = wrist.p.clone().sub(elbow.p).normalize();
  const hinge = v().crossVectors(lower, upper).normalize();
  orient(shoulder.q, upper, axisX.clone().applyQuaternion(shoulder.q).lerp(hinge, lift));
  orient(elbow.q, lower, axisX.clone().applyQuaternion(elbow.q).lerp(hinge, lift));
  wrist.q.copy(elbow.q);
}

// Head-local poses. +Y is the back of the paw, +Z points along the toes.
function pawPose(point, back, toes) {
  const y = back.normalize();
  const x = v().crossVectors(y, toes).normalize();
  const z = v().crossVectors(x, y);
  return { point, rotation: q().setFromRotationMatrix(basis.makeBasis(x, y, z)) };
}

const mouth = pawPose(v(-0.071, -0.436, 0.719), v(0.27, 0.9, -0.34), v(0.58, 0.2, 0.79));
const temple = pawPose(v(-0.498, 0.105, 0.531), v(0.61, -0.33, -0.73), v(0.81, 0.53, 0.5));
const cheek = pawPose(v(-0.455, -0.366, 0.589), v(0.44, 0.66, -0.61), v(0.695, 0.13, 0.705));
const brow = v(-0.671, -0.068, 0.436);
const pad = v(-0.7, -0.251, 0.523);

function arc(start, control, end, t) {
  return start.clone().lerp(control, t).lerp(control.clone().lerp(end, t), t);
}

function washPaw({ paw, wrist }, head, lift, reach, stroke, brush, returnArc) {
  // Roll from the outer eye over the round of the cheek, then turn in
  // under the whiskers. On the return, skim just clear of the same cheek.
  const target = reach < 1
    ? arc(mouth.point, v(-0.635, -0.245, 0.875), temple.point, reach)
    : arc(temple.point, brow, pad, stroke).lerp(arc(brow, pad, cheek.point, stroke), stroke);
  target.x -= 0.046 * returnArc;
  target.z += 0.052 * returnArc - 0.005 * brush;
  // Keep the wrist curled over the brow and unfurl it as the toes draw in.
  const roll = stroke - 0.095 * brush + 0.068 * returnArc;
  const turn = mouth.rotation.clone().slerp(temple.rotation, reach).slerp(cheek.rotation, roll);
  target.applyQuaternion(head.q).add(head.p);
  turn.premultiply(head.q);

  const offset = wrist.p.clone().sub(paw.p).applyQuaternion(paw.q.clone().invert());
  const length = offset.length();
  const fold = 4 * lift * (1 - lift);
  paw.p.lerp(target, lift);
  paw.p.x -= mix(0.115, 0.125, reach) * fold;
  paw.p.z += mix(0.092, 0.098, reach) * fold;
  paw.q.slerp(turn, lift).multiply(q(0.27 * fold, -0.065 * fold, 0.05 * fold));
  offset.lerp(v(0, -0.018 - 0.035 * reach, -0.1), lift).setLength(length);
  wrist.p.copy(paw.p).add(offset.applyQuaternion(paw.q));
}

// 7.6 seconds at 30 fps. Match the poses at each lick boundary and at
// either end of each wipe so a retreat can skip the remaining repetitions.
export function wash(cat, u) {
  pose(cat, 0);
  const f = 228 * (Number.isFinite(u) ? clamp01(u) : 0);
  if (f === 0 || f === 228) {
    resetWash(cat);
    return 0;
  }

  const { lumbar, ribs, chest, neck, head, ears, bell, legs, tail } = cat.joint;
  const near = legs.find((leg) => leg.s < 0);
  const far = legs.find((leg) => leg.s > 0);
  const lift = span(f, 8, 33, 194, 221);
  // Quick second lick and a slightly longer last contact.
  const lick =
    span(f, 33, 42, 42, 51) + span(f, 51, 60, 60, 69) ** 1.22 + span(f, 69, 78, 78, 87) ** 0.78;
  // Slow the tongue once it meets the paw as the muzzle finishes its nod.
  const tongue = mix(lick, 0.57 + 0.045 * lick, curve(0.4, 0.62, lick));
  const reach = curve(87, 110, f);
  const first = curve(110, 139, f);
  const back = curve(139, 163, f);
  const second = curve(163, 194, f);
  // A firm early pull, then a lighter, more even pass. Let the head
  // follow the pressure a couple of frames behind the paw in both directions.
  const stroke = first + 0.06 * arch(first) - back + second;
  const brush = arch(first) + 0.7 * arch(second);
  const returnArc = arch(back);
  const press = span(f, 87, 110, 194, 224);
  const followPaw = press * (stroke - 0.098 * brush + 0.113 * returnArc);
  const bow = span(f, 4, 33, 194, 225);
  const sigh = pulse(f, 194, 228);

  // Move the chest over the supporting foot before lifting the other one.
  const lean = 0.055 * span(f, 1, 16, 199, 226) - 0.011 * followPaw;
  const rise =
    -0.018 * pulse(f, 1, 30) + 0.009 * span(f, 18, 33, 194, 213) + 0.009 * press - 0.021 * followPaw - 0.016 * sigh;
  lumbar.p.add(v(0.26 * lean, 0.24 * rise, 0));
  ribs.p.add(v(0.65 * lean, 0.7 * rise, 0.012 * bow));
  ribs.q.multiply(q(0, 0, -0.6 * lean));
  chest.p.add(v(lean, rise, 0.025 * bow));
  chest.q.multiply(q(0.024 * bow + 0.022 * followPaw, 0.02 * lift, -0.86 * lean));
  far.shoulder.p.add(v(lean, 0.74 * rise - 0.26 * lean, 0.02 * bow));
  foreleg(far);

  // One bow to the paw, then tip the near temple into the stroke.
  const yaw = 0.185 * span(f, 6, 33, 87, 110) - 0.036 * followPaw;
  const pitch = 0.174 * bow - 0.028 * press + 0.069 * followPaw;
  const roll = 0.032 * bow + 0.151 * press + 0.074 * followPaw + 0.017 * brush;
  const drop = 0.04 * bow + 0.057 * press + 0.042 * followPaw;
  head.p.add(v(0.8 * lean - 0.048 * press - 0.014 * followPaw, 0.68 * rise - drop, 0.042 * bow));
  head.q.premultiply(q(0, yaw)).multiply(q(pitch, 0, roll));
  // Set the wrist before the small nod so the muzzle comes to a still paw.
  if (lift) washPaw(near, head, lift, reach, stroke, brush, returnArc);
  head.p.y -= 0.008 * lick;
  head.q.multiply(q(0.025 * lick));
  neck.p.add(v(0.85 * lean - 0.018 * press, 0.74 * rise - 0.53 * drop, 0.03 * bow));
  neck.q.premultiply(q(0, 0.38 * yaw)).multiply(q(0.41 * pitch, 0, 0.65 * roll));

  const slide = 0.29 * span(f, 7, 33, 194, 221);
  bell.p.copy(bell.position).applyQuaternion(q(0, slide)).applyQuaternion(neck.q).add(neck.p);
  bell.q.copy(neck.q).multiply(bell.quaternion).multiply(q(-0.055 * lift, slide, 0.027 * press));

  // Slide the shoulder back along the ribs as the temple comes down.
  // Let the shoulder roll out and down to clear the cheek at full reach.
  const high = reach * (1 - stroke);
  near.shoulder.p.add(
    v(
      lean - mix(0.17, 0.104, stroke) * lift - 0.135 * high,
      0.72 * rise - 0.193 * lift - 0.05 * high,
      mix(0.017, -0.038, stroke) * lift - 0.187 * high,
    ),
  );
  foreleg(near, lift, high + 0.58 * stroke);
  washSleeve(cat, near, span(f, 2, 15, 214, 227));

  // Eyes lead the lift. The near ear gives way just before contact, then
  // the whiskers follow the paw down to the corner of the cheek.
  const focus = span(f, 1, 14, 87, 105);
  const follow = span(f, 14, 33, 87, 105);
  const attention = pulse(f, 2, 33);
  const smile = cat.mouth.morphTargetInfluences;
  smile[0] = mix(smile[0], 0.88, 0.24 * bow + 0.48 * press + 0.17 * sigh);
  for (const [i, ear] of ears.entries()) {
    const s = i ? 1 : -1;
    const t = f - 0.8 * i;
    const soft = 0.27 * span(t, 12, 32, 196, 226);
    const close = mix(soft, 1, span(t, 87, 106, 194, 220));
    const glance = -0.028 + 0.024 * curve(12, 33, f) - s * (0.014 * lift + 0.024 * follow);
    lids(cat, i, close, glance * focus, -(0.054 + 0.043 * follow) * focus);
    cat.gaze[i].clampLength(0, 0.071);

    const fold = 0.077 * press + (i ? 0.035 : 0.145) * (press - followPaw) - 0.045 * attention;
    ear.p.copy(ear.position).applyQuaternion(head.q).add(head.p);
    ear.q.copy(head.q).multiply(ear.quaternion).multiply(q(-0.6 * fold, s * 0.46 * fold, -s * fold));

    const sweep = (i ? 0.021 : 0.126) * brush * (0.42 + stroke);
    for (const [j, whisker] of cat.whiskers[i].entries()) {
      const drag = sweep * (0.24 + 0.12 * j);
      whisker.quaternion.multiply(q(0, s * (sweep - 0.04 * focus) * (1 - 0.18 * j), -s * (0.041 * press + drag)));
    }
  }

  // A quiet curl at the tip, with no change to the planted rings.
  for (let i = 11; i <= tailCount; i++) {
    const along = i / tailCount;
    const curl = curve(0.52, 1, along) * span(f - 7 * along, 5, 26, 194, 219);
    const bone = tail[i];
    bone.q.premultiply(q(0, 0.082 * curl));
    if (i < tailCount) {
      tail[i + 1].p.copy(bone.p).addScaledVector(v(0, 0, 1).applyQuaternion(bone.q), tailLength / tailCount);
    }
  }
  syncBones(cat);
  return tongue;
}

// Standalone tiny natural-pink oval curved grooming tongue attached to the head
// bone. Emerges forward and downward from (0, -0.21, faceZ(0, -0.21)) and
// retracts cleanly with zero permanent side effects. Reusable across clips.
export function groomingTongue(cat) {
  const { head } = cat.joint;
  const rootY = -0.21;
  const rootZ = faceZ(0, rootY);
  const intervals = 8;

  // Closed 3D oval curved blade sampled along length t (0..1) and cross-section u (0..1).
  function tonguePoint(u, t, amount) {
    const a = clamp01(amount);
    const ext = curve(0, 1, a);
    const theta = tau * u;
    const cx = Math.sin(theta);
    const cy = Math.cos(theta);

    // At amount = 0, collapse just behind the lip seam so extension glides out smoothly.
    const length = 0.156 * ext;
    const drop = 0.106 * ext;
    const curl = 0.026 * ext;

    // Smooth curved spine exiting forward (+Z) and downward (-Y) from the lip.
    const s = Math.sin(0.5 * pi * t);
    const spineY = rootY - drop * (0.66 * t + 0.34 * t * t) + curl * Math.max(0, t - 0.55) ** 2;
    const spineZ = rootZ - 0.01 + length * (0.94 * s + 0.06 * t) - 0.018 * ext * t * t;

    const dy = -drop * (0.66 + 0.68 * t) + 2 * curl * Math.max(0, t - 0.55);
    const dz = length * (0.94 * 0.5 * pi * Math.cos(0.5 * pi * t) + 0.06) - 0.036 * ext * t;
    const tLen = Math.hypot(dy, dz) || 1;
    const ny = dz / tLen;
    const nz = -dy / tLen;

    // Natural oval kitten tongue silhouette: narrow at lip root, softly plump
    // mid-blade, smoothly rounded oval tip closing cleanly at t = 1.
    const scale = 0.15 + 0.85 * ext;
    const tipClose = Math.sqrt(Math.max(0, 1 - t ** 3.6));
    const rootTaper = 0.58 + 0.42 * curve(0, 0.35, t);
    const ovalBulge = 1 + 0.16 * Math.sin(pi * t);
    const halfW = 0.058 * scale * rootTaper * ovalBulge * tipClose;
    const halfH = 0.016 * scale * (0.72 + 0.28 * curve(0, 0.25, t)) * Math.sqrt(Math.max(0, 1 - t * t));

    // Subtle dorsal midline groove and gentle spooned cupping along the edges.
    const dorsal = Math.max(0, cy);
    const groove = 0.0044 * scale * dorsal * Math.exp(-((cx / 0.28) ** 2)) * Math.sin(pi * t);
    const cup = 0.005 * scale * cx * cx * Math.sin(pi * t);

    const x = cx * halfW;
    const localNormal = cy * halfH - groove + cup;

    return [x, spineY + ny * localNormal, spineZ + nz * localNormal];
  }

  const geometry = surface(28, 18, (u, t) => tonguePoint(u, t, 0), true, true);
  const { position, uv } = geometry.attributes;

  const colors = new Float32BufferAttribute(new Float32Array(position.count * 3), 3);
  const deep = new Color(0xc7546e);
  const mid = new Color(0xf48da0);
  const tipTint = new Color(0xffb4be);
  const underside = new Color(0xd86680);
  const c = new Color();

  for (let i = 0; i < uv.count; i++) {
    const theta = tau * uv.getX(i);
    const t = uv.getY(i);
    const cx = Math.sin(theta);
    const cy = Math.cos(theta);
    const dorsal = curve(-0.2, 0.5, cy);
    c.copy(deep).lerp(mid, curve(0.05, 0.65, t));
    c.lerp(tipTint, 0.52 * curve(0.45, 0.98, t) * dorsal * (0.45 + 0.55 * Math.sqrt(Math.max(0, 1 - cx * cx))));
    c.lerp(underside, 0.35 * (1 - dorsal));
    c.lerp(deep, 0.24 * Math.exp(-((cx / 0.24) ** 2)) * dorsal * Math.sin(pi * t));
    colors.setXYZ(i, c.r, c.g, c.b);
  }
  geometry.setAttribute('color', colors);

  const posMorphs = [];
  const normMorphs = [];
  for (let k = 1; k <= intervals; k++) {
    const g = surface(28, 18, (u, t) => tonguePoint(u, t, k / intervals), true, true);
    posMorphs.push(g.attributes.position);
    normMorphs.push(g.attributes.normal);
  }
  geometry.morphAttributes.position = posMorphs;
  geometry.morphAttributes.normal = normMorphs;

  const material = new MeshStandardMaterial({
    color: 0xffffff,
    vertexColors: true,
    roughness: 0.56,
    metalness: 0,
    emissive: new Color(0x4a1623),
    emissiveIntensity: 0.32,
  });

  const obj = mesh(head, 'GroomingTongue', geometry, material);
  obj.castShadow = false;
  obj.receiveShadow = false;
  obj.visible = false;

  return (amount = 0) => {
    const a = Number.isFinite(amount) ? clamp01(amount) : 0;
    const weights = obj.morphTargetInfluences;
    if (a <= 0) {
      obj.visible = false;
      for (let k = 0; k < intervals; k++) weights[k] = 0;
      return;
    }
    obj.visible = true;
    const f = a * intervals;
    for (let k = 0; k < intervals; k++) {
      weights[k] = Math.max(0, 1 - Math.abs(f - (k + 1)));
    }
  };
}
