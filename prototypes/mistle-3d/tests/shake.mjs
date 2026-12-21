import assert from 'node:assert/strict';
import { createKitten } from '../model.js';
import { foreLength, fps, pose, tailCount, tailLength, upperLength } from '../motion.js';
import { shakeFrames, shakePose } from '../shake.js';
import { q, rad, v } from '../shape.js';

assert.equal(fps, 60);
assert(Number.isInteger(shakeFrames) && shakeFrames >= 120 && shakeFrames <= 150);
const samples = process.argv.includes('--subframes') ? 4 : 1;
const cat = createKitten();
const { head, ears, hips, legs, tail, bell } = cat.joint;
const mesh = (name) => cat.root.getObjectByName(name);
const root = cat.root.matrix.clone();
const seek = cat.seek;
const headY = head.p.y;
const sockets = ears.map((ear) => ear.position.clone());
const anchor = bell.position.clone();
const planted = [hips, ...legs.flatMap(({ paw, foot }) => [paw, foot]), ...tail.slice(0, 6)];
const rest = planted.map((bone) => bone.matrixWorld.clone());
const links = legs.flatMap(({ shoulder, elbow, wrist, paw, haunch, knee, hock, foot }) => [
  [shoulder, elbow, upperLength],
  [elbow, wrist, foreLength],
  [wrist, paw, wrist.p.distanceTo(paw.p)],
  [haunch, knee, haunch.p.distanceTo(knee.p)],
  [knee, hock, knee.p.distanceTo(hock.p)],
  [hock, foot, hock.p.distanceTo(foot.p)],
]);
for (let i = 1; i <= tailCount; i++) links.push([tail[i - 1], tail[i], tailLength / tailCount]);

function snapshot() {
  return [
    ...cat.bones.map((b) => b.matrixWorld.toArray()),
    ...cat.rig.boneMatrices,
    ...cat.whiskers.flat().map((w) => w.quaternion.toArray()),
    ...cat.gaze.map((g) => g.toArray()),
    ...[cat.mouth, ...cat.eyes.flat()].map((o) => [...o.position, ...o.morphTargetInfluences]),
  ];
}

const idle = snapshot();
for (const f of [31.375, 102.25, 15.125, 48.5, 75.875, 136.75, 0]) {
  shakePose(cat, f);
  const expected = snapshot();
  for (const offset of [0, -shakeFrames, shakeFrames]) {
    pose(cat, 232);
    shakePose(cat, f + offset);
    assert.deepEqual(snapshot(), expected, 'seek at ' + f);
  }
}

const surfaces = [];
cat.root.traverse((obj) => {
  if (obj.isMesh) surfaces.push(obj);
});
const collar = mesh('Mint');
const bail = mesh('Bail');
const bellBody = mesh('BellBody');
const rim = mesh('BellRim').geometry.parameters;
const bellRadius = rim.radius + rim.tube;
const center = v();
const p = v();
let minBellGap = Infinity;
function checkSurfaces(f) {
  bellBody.getWorldPosition(center);
  const toBand = collar.matrixWorld.clone().invert();
  const { height, radiusTop, radiusBottom } = collar.geometry.parameters;
  let inside = false;
  let outside = false;
  for (const obj of surfaces) {
    const pos = obj.geometry.attributes.position;
    const sleeve = obj.name.startsWith('Sleeve');
    const boot = obj.name.startsWith('RearBoot');
    let bottom = Infinity;
    let pad = Infinity;
    let gap = Infinity;
    for (let i = 0; i < pos.count; i++) {
      obj.getVertexPosition(i, p).applyMatrix4(obj.matrixWorld);
      bottom = Math.min(bottom, p.y);
      if (boot || (sleeve && pos.getZ(i) >= upperLength + foreLength)) pad = Math.min(pad, p.y);
      if (obj.parent !== bell) gap = Math.min(gap, p.distanceToSquared(center));
      if (obj === bail) {
        p.applyMatrix4(toBand);
        const t = p.y / height + 0.5;
        if (t < 0 || t > 1) continue;
        if (Math.hypot(p.x, p.z) < radiusBottom + (radiusTop - radiusBottom) * t) inside = true;
        else outside = true;
      }
      if (obj.name === 'Ginger') {
        assert(p.distanceToSquared(bell.p) > 0.063 ** 2, 'chin hits bail at ' + f);
        // The top trim nestles in the ruff at rest. Keep the cheek
        // above the exposed band all the way around the neck.
        p.applyMatrix4(toBand);
        const r2 = p.x ** 2 + p.z ** 2;
        if (r2 > 0.435 ** 2 && r2 < 0.478 ** 2) assert(p.y > 0.034, 'collar at ' + f);
      }
      if (obj.name === 'Plume' && pos.getZ(i) > 0.6) {
        assert(p.distanceToSquared(hips.p) > 0.8 ** 2, 'tail hits rump at ' + f);
        for (const { haunch } of legs) assert(p.distanceToSquared(haunch.p) > 0.56 ** 2);
      }
    }
    assert(bottom >= -1e-6, obj.name + ' below floor at ' + f);
    if (sleeve || boot) assert(pad < 1e-6, obj.name + ' lifted at ' + f);
    minBellGap = Math.min(minBellGap, Math.sqrt(gap) - bellRadius);
    assert(minBellGap > 0, 'bell touches ' + obj.name + ' at ' + f);
  }
  assert(inside && outside, 'bail detached at ' + f);
}

// Follow actual surface points for snow release. The last row of the
// head and ear meshes collapses to a tip. Sample the near side of the
// saddle just above the ribs, where two spine bones influence the coat.
const coat = mesh('Coat');
const uv = coat.geometry.attributes.uv;
const distance = (i) => (uv.getX(i) - 0.45) ** 2 + (uv.getY(i) - 0.56) ** 2;
let saddle = 0;
for (let i = 1; i < uv.count; i++) if (distance(i) < distance(saddle)) saddle = i;
function track(obj, index = obj.geometry.attributes.position.count - 1) {
  const last = v();
  const speed = [];
  return {
    sample() {
      obj.getVertexPosition(index, p).applyMatrix4(obj.matrixWorld);
      speed.push(speed.length ? p.distanceTo(last) * samples : 0);
      return last.copy(p);
    },
    peaks() {
      return [30, 42, 53].map((start) => {
        const from = (start - 3) * samples;
        const range = speed.slice(from, (start + 7) * samples);
        return (from + range.indexOf(Math.max(...range)) - 0.5) / samples;
      });
    },
  };
}
const top = track(mesh('Ginger'));
const tips = ears.map((ear) => track(ear.getObjectByName('Outer')));
const back = track(coat, saddle);
const previous = cat.bones.map((b) => ({ p: b.p.clone(), q: b.q.clone(), velocity: v(), spin: q() }));
const right = v(Math.cos(-63 * rad), 0, -Math.sin(-63 * rad));
const crown = [];
const tip = tail.at(-1).p.clone();
const whisker = cat.whiskers[0][0];
const fan = whisker.quaternion.clone();
const hang = bell.quaternion.clone();
const lids = cat.eyes.map(([eye]) => [...eye.morphTargetInfluences]);
let maxStep = 0;
let maxTurn = 0;
let maxAcceleration = 0;
let maxAngularAcceleration = 0;
let maxCurl = 0;
let maxFan = 0;
let maxSwing = 0;
for (let tick = 0; tick <= shakeFrames * samples; tick++) {
  const f = tick / samples;
  shakePose(cat, f);
  assert.equal(cat.seek, seek);
  assert(cat.root.matrix.equals(root));
  if (f <= 5 || f >= shakeFrames - 6) assert.deepEqual(snapshot(), idle, 'seam at ' + f);
  for (const [i, bone] of cat.bones.entries()) {
    const last = previous[i];
    assert(bone.getWorldPosition(p).distanceTo(bone.p) < 1e-8, bone.name + ' sync at ' + f);
    assert(Math.abs(bone.q.length() - 1) < 1e-8);
    const velocity = p.subVectors(bone.p, last.p).multiplyScalar(samples);
    const spin = bone.q.clone().multiply(last.q.clone().invert());
    maxStep = Math.max(maxStep, velocity.length());
    maxTurn = Math.max(maxTurn, bone.q.angleTo(last.q) * samples);
    maxAcceleration = Math.max(maxAcceleration, velocity.distanceTo(last.velocity) * samples);
    maxAngularAcceleration = Math.max(maxAngularAcceleration, spin.angleTo(last.spin) * samples ** 2);
    last.velocity.copy(velocity);
    last.spin.copy(spin);
    last.p.copy(bone.p);
    last.q.copy(bone.q);
  }
  for (const [a, b, length] of links) {
    assert(Math.abs(a.p.distanceTo(b.p) - length) < 1e-8, b.name + ' length at ' + f);
  }
  for (const [i, bone] of planted.entries()) {
    assert(
      bone.matrixWorld.elements.every((x, j) => Math.abs(x - rest[i].elements[j]) < 1e-8),
      bone.name + ' shifted at ' + f,
    );
  }
  for (const { shoulder, wrist } of legs) {
    assert(shoulder.p.distanceTo(wrist.p) < upperLength + foreLength - 0.02, 'locked elbow at ' + f);
  }
  assert(bell.position.distanceTo(anchor) < 1e-8);
  for (const [i, ear] of ears.entries()) {
    assert(ear.position.distanceTo(sockets[i]) < 1e-8, 'ear pivot at ' + f);
    assert(cat.gaze[i].length() < 0.072);
    for (const eye of cat.eyes[i]) {
      const [half, shut] = eye.morphTargetInfluences;
      assert(half >= 0 && shut >= 0 && half + shut <= 1.000001);
      assert(Math.abs(half - lids[i][0]) * samples < 0.32);
      assert(Math.abs(shut - lids[i][1]) * samples < 0.32);
      if (f >= 22 && f <= 89) assert(shut === 1 && cat.gaze[i].length() === 0);
    }
    lids[i] = [...cat.eyes[i][0].morphTargetInfluences];
  }
  const smile = cat.mouth.morphTargetInfluences[0];
  assert(smile >= 0 && smile <= 1);
  if (f === 22) assert(head.p.y < headY - 0.065);
  if (f === 100) assert(head.p.y > headY + 0.03 && smile > 0.9);
  crown.push(top.sample().dot(right));
  for (const t of tips) t.sample();
  back.sample();
  maxCurl = Math.max(maxCurl, tail.at(-1).p.distanceTo(tip));
  maxFan = Math.max(maxFan, whisker.quaternion.angleTo(fan));
  maxSwing = Math.max(maxSwing, bell.quaternion.angleTo(hang));
  checkSurfaces(f);
}

// Measure the silhouette at the default camera angle. Six reversals,
// followed by a quiet recovery, with a smaller arc after each big swing.
const turns = [];
for (let i = 20 * samples; i <= 90 * samples; i++) {
  if ((crown[i] - crown[i - 1]) * (crown[i + 1] - crown[i]) < 0) turns.push(i / samples);
}
assert.equal(turns.length, 6);
let arc = Infinity;
for (let i = 1; i < turns.length; i++) {
  const interval = turns[i] - turns[i - 1];
  assert(interval >= 10 && interval <= 16);
  const sweep = Math.abs(crown[turns[i] * samples] - crown[turns[i - 1] * samples]);
  assert(sweep > 0.16 && sweep < arc);
  if (i === 2) assert(sweep > 0.42);
  if (i >= 2) arc = sweep;
}
assert(maxCurl > 0.075 && maxCurl < 0.2);
assert(maxFan > 0.1 && maxSwing > 0.2);
assert(maxStep < 0.065 && maxTurn < 0.11);
assert(maxAcceleration < 0.019 && maxAngularAcceleration < 0.033);
const peaks = { crown: top.peaks(), ears: tips.map((t) => t.peaks()), back: back.peaks() };
for (const [i, f] of peaks.crown.entries()) {
  assert(peaks.ears.every((ear) => ear[i] >= f && ear[i] <= f + 2));
  assert(peaks.back[i] >= f + 3 && peaks.back[i] <= f + 6);
}
console.log({
  shakeFrames,
  samples,
  turns,
  ...peaks,
  maxStep,
  maxTurn,
  maxAcceleration,
  maxAngularAcceleration,
  minBellGap,
});
