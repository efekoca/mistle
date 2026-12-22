import assert from 'node:assert/strict';
import { Vector3 } from 'three';
import { createKitten } from '../model.js';
import { fps, foreLength, upperLength, pose, tailCount, tailLength } from '../motion.js';
import { walkFrames, walkPhases, walkPose } from '../walk.js';

assert.equal(fps, 60);
assert(Number.isInteger(walkFrames) && walkFrames >= 7 * fps && walkFrames <= 11 * fps);
assert.deepEqual(walkPhases[0], [0, 'Seated']);
for (const [i, [start, label]] of walkPhases.entries()) {
  assert(label && start < walkFrames && (!i || start > walkPhases[i - 1][0]));
}

const cat = createKitten();
const { legs, hips, chest, head, ears, tail } = cat.joint;
const earOffsets = ears.map((ear) => ear.position.clone());
const azimuth = (-63 * Math.PI) / 180;
const root = cat.root.matrix.clone();
const seek = cat.seek;
function snapshot() {
  return [
    ...cat.bones.map((bone) => bone.matrixWorld.toArray()),
    ...cat.whiskers.flat().map((whisker) => whisker.quaternion.toArray()),
    ...cat.gaze.map((point) => point.toArray()),
    ...[cat.mouth, ...cat.eyes.flat()].map((mesh) => [
      ...mesh.position.toArray(),
      ...mesh.morphTargetInfluences,
    ]),
  ];
}

const idle = snapshot();
for (const f of [0, 47.5, 188.25, 302.75, 432, 539.125, walkFrames]) {
  walkPose(cat, f);
  const expected = snapshot();
  if (f % walkFrames === 0) assert.deepEqual(expected, idle, 'seated pose');
  pose(cat, 273);
  walkPose(cat, f - walkFrames);
  assert.deepEqual(snapshot(), expected, 'random access at ' + f);
}

const samples = process.argv.includes('--subframes') ? 4 : 1;
const vertex = new Vector3();
const previous = cat.bones.map((b) => ({ p: b.p.clone(), q: b.q.clone() }));
const paws = legs.flatMap(({ paw, foot }) => [paw, foot]);
const steps = new Map(paws.map((b) => [b, 0]));
const stance = new Map();
const surfaces = [];
cat.root.traverse((mesh) => {
  if (mesh.isMesh && /^(Sleeve|RearBoot|Heel|Thigh|Coat|Plume)/.test(mesh.name)) surfaces.push(mesh);
});
const bell = cat.root.getObjectByName('BellBody');
const bellCenter = new Vector3();

// Check the deformed skin, including the heel as the hind feet fold.
// A planted joint alone does not guarantee that its pad touches the floor.
function checkFloor(f) {
  let front = Infinity;
  let rear = Infinity;
  let clearance = Infinity;
  bell.getWorldPosition(bellCenter);
  for (const mesh of surfaces) {
    const sleeve = mesh.name.startsWith('Sleeve');
    const position = mesh.geometry.attributes.position;
    let lowest = Infinity;
    for (let j = 0; j < position.count; j++) {
      mesh.getVertexPosition(j, vertex).applyMatrix4(mesh.matrixWorld);
      lowest = Math.min(lowest, vertex.y);
      if (sleeve) {
        clearance = Math.min(clearance, vertex.distanceToSquared(bellCenter));
        if (position.getZ(j) >= upperLength + foreLength) front = Math.min(front, vertex.y);
      }
    }
    if (mesh.name.startsWith('RearBoot')) rear = Math.min(rear, lowest);
    assert(lowest >= -1e-6, mesh.name + ' through floor at ' + f);
  }
  assert(front < 1e-6 && rear < 1e-6, 'missing ground contact at ' + f);
  assert(clearance > 0.129 ** 2, 'bell touches sleeve at ' + f);
}

let maxStep = 0;
let maxTurn = 0;
let maxSlip = 0;
let peakHips = hips.p.y;
let yaw = 0;
let lastHeading = 0;
let right = -Infinity;
let left = Infinity;
let rightFrame;
let leftFrame;
for (let tick = 0; tick <= walkFrames * samples; tick++) {
  const f = tick / samples;
  walkPose(cat, f);
  assert.equal(cat.seek, seek);
  assert(cat.root.matrix.equals(root));
  peakHips = Math.max(peakHips, hips.p.y);
  for (const [i, ear] of ears.entries()) {
    assert(ear.position.distanceTo(earOffsets[i]) < 1e-7, 'ear pivot moves on head at ' + f);
  }
  for (const eye of cat.eyes.flat()) {
    const [half, shut] = eye.morphTargetInfluences;
    assert(half >= 0 && shut >= 0 && half + shut <= 1.00001);
  }
  for (const [i, b] of cat.bones.entries()) {
    assert(b.getWorldPosition(vertex).distanceTo(b.p) < 1e-8, 'bone sync ' + b.name);
    assert(Math.abs(b.q.length() - 1) < 1e-8);
    maxStep = Math.max(maxStep, b.p.distanceTo(previous[i].p) * samples);
    maxTurn = Math.max(maxTurn, b.q.angleTo(previous[i].q) * samples);
    previous[i].p.copy(b.p);
    previous[i].q.copy(b.q);
  }
  for (const { shoulder, elbow, wrist, foot, paw, hock } of legs) {
    assert(Math.abs(shoulder.p.distanceTo(elbow.p) - upperLength) < 1e-7);
    assert(Math.abs(elbow.p.distanceTo(wrist.p) - foreLength) < 1e-7);
    assert(hock.p.distanceTo(foot.p) > 0.48);
    assert(paw.p.distanceTo(foot.p) > 0.46, 'paws collide at ' + f);
    for (const b of tail) assert(b.p.distanceTo(foot.p) > 0.41);
  }
  for (let i = 1; i <= tailCount; i++) {
    assert(Math.abs(tail[i].p.distanceTo(tail[i - 1].p) - tailLength / tailCount) < 1e-8);
  }
  for (const paw of paws) {
    const contact = stance.get(paw);
    if (paw.p.y > 0.1173 + 1e-9) {
      if (contact) steps.set(paw, steps.get(paw) + 1);
      stance.delete(paw);
    } else if (contact) {
      maxSlip = Math.max(maxSlip, paw.p.distanceTo(contact.p));
      assert(paw.q.angleTo(contact.q) < 1e-6, 'sole twists at ' + f);
    } else {
      stance.set(paw, { p: paw.p.clone(), q: paw.q.clone() });
    }
  }
  assert(legs.some((l) => stance.has(l.paw)) && legs.some((l) => stance.has(l.foot)));
  checkFloor(f);

  // Recover heading from the actual spine. A mirrored or sliding return
  // could have the right screen positions without ever turning the body.
  const spine = vertex.subVectors(chest.p, hips.p);
  const angle = Math.atan2(spine.x, spine.z);
  const delta = angle - lastHeading;
  yaw += Math.atan2(Math.sin(delta), Math.cos(delta));
  lastHeading = angle;
  const center = vertex.lerpVectors(hips.p, chest.p, 0.5);
  const screenX = center.x * Math.cos(azimuth) - center.z * Math.sin(azimuth);
  if (screenX > right) {
    right = screenX;
    rightFrame = f;
  }
  if (screenX < left) {
    left = screenX;
    leftFrame = f;
  }
  assert(head.p.distanceTo(chest.p) < 0.7);
}
assert(right > 1.8 && left < -1 && rightFrame < leftFrame);
assert(peakHips > hips.p.y + 0.25, 'kitten stands up');
assert(Math.abs(yaw + 2 * Math.PI) < 1e-6);
assert([...steps.values()].every((n) => n >= 6));
assert(maxSlip < 1e-7);
assert(maxStep < 0.11 && maxTurn < 0.15);
assert.deepEqual(snapshot(), idle);
console.log({
  frames: walkFrames,
  samples: walkFrames * samples,
  steps: Object.fromEntries(paws.map((b) => [b.name, steps.get(b)])),
  maxSlip,
  maxStep,
  maxTurn,
  left,
  right,
});
