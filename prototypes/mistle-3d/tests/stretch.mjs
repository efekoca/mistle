import assert from 'node:assert/strict';
import { Vector3 } from 'three';
import { createKitten } from '../model.js';
import { fps, pose, foreLength, upperLength, tailCount, tailLength } from '../motion.js';
import { stretchFrames, stretchPose } from '../stretch.js';

assert.equal(fps, 60);
assert(Number.isInteger(stretchFrames) && stretchFrames >= 4 * fps && stretchFrames <= 6 * fps);
const cat = createKitten();
const { legs, ears, head, hips, chest, lumbar, ribs, tail } = cat.joint;
const root = cat.root.matrix.clone();
const seek = cat.seek;
const samples = process.argv.includes('--subframes') ? 4 : 1;
const earOffsets = ears.map((ear) => ear.position.clone());
const hind = legs.map(({ foot }) => foot.matrixWorld.clone());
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
    ...cat.whiskers.flat().map((w) => w.quaternion.toArray()),
    ...cat.gaze.map((g) => g.toArray()),
    ...[cat.mouth, ...cat.eyes.flat()].map((o) => [...o.position, ...o.morphTargetInfluences]),
  ];
}
const idle = snapshot();
for (const f of [0, 36.25, 83.5, 148.875, 217.25, 274.75, stretchFrames]) {
  stretchPose(cat, f);
  const expected = snapshot();
  if (!f || f === stretchFrames) assert.deepEqual(expected, idle);
  for (const offset of [-stretchFrames, stretchFrames]) {
    pose(cat, 242);
    stretchPose(cat, f + offset);
    assert.deepEqual(snapshot(), expected, 'seek at ' + f);
  }
}

// Check the posed surfaces. The toes share their skin with the whole
// foreleg, so a low elbow must never count as a planted pad.
const surfaces = [];
const ball = new Vector3(-0.12, 0.29, 2.18);
const bell = cat.root.getObjectByName('BellBody');
const pendant = new Vector3();
const vertex = new Vector3();
let gap = Infinity;
cat.root.traverse((mesh) => {
  if (mesh.isMesh) surfaces.push(mesh);
});
function checkSurfaces(f) {
  bell.getWorldPosition(pendant);
  for (const mesh of surfaces) {
    const pos = mesh.geometry.attributes.position;
    const fore = legs.find((leg) => mesh.name === 'Sleeve' + leg.suffix);
    let y = Infinity;
    let pad = Infinity;
    let bellDistance = Infinity;
    let ballDistance = Infinity;
    for (let j = 0; j < pos.count; j++) {
      mesh.getVertexPosition(j, vertex).applyMatrix4(mesh.matrixWorld);
      y = Math.min(y, vertex.y);
      ballDistance = Math.min(ballDistance, vertex.distanceToSquared(ball));
      if (fore) {
        bellDistance = Math.min(bellDistance, vertex.distanceToSquared(pendant));
        if (pos.getZ(j) >= upperLength + foreLength) pad = Math.min(pad, vertex.y);
      }
    }
    gap = Math.min(gap, Math.sqrt(ballDistance) - 0.29);
    assert(gap > 0.02, mesh.name + ' touches snowball at ' + f);
    assert(y >= -1e-6, mesh.name + ' below floor at ' + f);
    if (mesh.name.startsWith('RearBoot')) assert(y < 1e-6, 'hind paw lifted at ' + f);
    if (fore) {
      assert(bellDistance > 0.129 ** 2, 'bell touches sleeve at ' + f);
      if (fore.paw.p.y <= 0.1173 + 1e-9) assert(pad < 1e-6, 'floating pad at ' + f);
      else assert(pad > 0, 'dragging toes at ' + f);
    }
  }
}

const last = cat.bones.map((b) => ({ p: b.p.clone(), q: b.q.clone(), velocity: new Vector3() }));
const contacts = new Map();
const steps = [0, 0];
let maxStep = 0;
let maxTurn = 0;
let maxAcceleration = 0;
let extended = 0;
for (let tick = 0; tick <= stretchFrames * samples; tick++) {
  const f = tick / samples;
  stretchPose(cat, f);
  assert.equal(cat.seek, seek);
  assert(cat.root.matrix.equals(root));
  for (const [i, bone] of cat.bones.entries()) {
    const prev = last[i];
    assert(bone.getWorldPosition(vertex).distanceTo(bone.p) < 1e-8, 'bone sync ' + bone.name);
    assert(Math.abs(bone.q.length() - 1) < 1e-8);
    const velocity = vertex.subVectors(bone.p, prev.p).multiplyScalar(samples);
    maxStep = Math.max(maxStep, velocity.length());
    maxTurn = Math.max(maxTurn, bone.q.angleTo(prev.q) * samples);
    maxAcceleration = Math.max(maxAcceleration, velocity.distanceTo(prev.velocity) * samples);
    prev.velocity.copy(velocity);
    prev.p.copy(bone.p);
    prev.q.copy(bone.q);
  }
  for (const [a, b, length] of links) {
    assert(Math.abs(a.p.distanceTo(b.p) - length) < 1e-8, b.name + ' length at ' + f);
  }
  for (const [i, { shoulder, wrist, paw, haunch, hock, foot }] of legs.entries()) {
    // Check the heel meets the thigh inside its slanted ellipsoid, and
    // that the other end of the heel mesh stays buried in the boot.
    const local = haunch.worldToLocal(vertex.copy(hock.p));
    const h = local.y / 0.52;
    assert(Math.hypot(local.x / 0.32, h, (local.z + 0.037 * h) / 0.517) < 1, 'detached heel at ' + f);
    const toe = vertex.set(0, 0, 0.522).applyMatrix4(hock.matrixWorld);
    assert(toe.distanceTo(foot.p) < 0.1, 'detached boot at ' + f);
    assert(foot.matrixWorld.elements.every((x, j) => Math.abs(x - hind[i].elements[j]) < 1e-8));
    assert(shoulder.p.distanceTo(wrist.p) < upperLength + foreLength - 0.005, 'locked elbow at ' + f);
    assert(paw.p.distanceTo(foot.p) > 0.46);
    const contact = contacts.get(paw);
    if (paw.p.y > 0.1173 + 1e-9) {
      if (contact) steps[i]++;
      contacts.delete(paw);
    } else if (contact) {
      assert(paw.p.distanceTo(contact.p) < 1e-8, 'sliding paw at ' + f);
      assert(paw.q.angleTo(contact.q) < 1e-6, 'twisting sole at ' + f);
    } else contacts.set(paw, { p: paw.p.clone(), q: paw.q.clone() });
  }
  assert(contacts.size >= 1, 'no supporting front paw at ' + f);
  assert(head.p.distanceTo(chest.p) < 0.7);
  for (const [i, ear] of ears.entries()) {
    assert(ear.position.distanceTo(earOffsets[i]) < 1e-8);
    assert(cat.gaze[i].length() < 0.072);
  }
  for (const eye of cat.eyes.flat()) {
    const [half, shut] = eye.morphTargetInfluences;
    assert(half >= 0 && shut >= 0 && half + shut <= 1.00001);
  }
  const smile = cat.mouth.morphTargetInfluences[0];
  assert(smile >= 0 && smile <= 1);
  // A sustained bow with the toes well ahead of the muzzle's pivot,
  // a descending spine and the tail raised in counterbalance.
  if (hips.p.y - chest.p.y > 0.47 && head.p.y < 0.95) {
    assert(hips.p.y > lumbar.p.y && lumbar.p.y > ribs.p.y && ribs.p.y > chest.p.y);
    assert(legs.every(({ paw }) => contacts.has(paw) && paw.p.z > head.p.z + 0.23));
    assert(tail.at(-1).p.y > 1.9);
    assert(cat.eyes.flat().every((eye) => eye.morphTargetInfluences[1] > 0.98));
    assert(smile > 0.95);
    extended++;
  }
  checkSurfaces(f);
}
assert.deepEqual(snapshot(), idle);
assert.deepEqual(steps, [2, 2]);
assert(extended >= 0.65 * fps * samples);
assert(maxStep < 0.05 && maxTurn < 0.11 && maxAcceleration < 0.012);
console.log({
  stretchFrames,
  samples,
  maxStep,
  maxTurn,
  maxAcceleration,
  snowballGap: gap,
  bowFrames: extended / samples,
});
