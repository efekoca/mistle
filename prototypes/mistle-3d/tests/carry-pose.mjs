import assert from 'node:assert/strict';
import { createKitten } from '../model.js';
import { foreLength, pose, upperLength } from '../motion.js';
import { carryPose } from '../carry-pose.js';
import { q, rad, v } from '../shape.js';

const cat = createKitten();
assert.equal(cat.bones.length, 46);
const { legs, tail, head, chest, ears, bell } = cat.joint;
const root = cat.root.matrix.clone();
const paws = legs.flatMap(({ paw, foot }) => [paw, foot]);
const planted = paws.map((b) => [b.p.clone(), b.q.clone()]);
const links = legs.flatMap((l) => [l.elbow, l.wrist, l.paw, l.knee, l.hock, l.foot]);
const lengths = [...links, ...tail.slice(1)].map((b) => [b, b.position.length()]);
const sockets = [...ears, bell].map((b) => [b, b.position.clone()]);
const seated = head.q.clone();
const chestY = chest.p.y;
const snapshot = () => [
  ...cat.bones.map((b) => b.matrixWorld.toArray()),
  ...cat.rig.boneMatrices,
  ...cat.gaze.flatMap((g) => g.toArray()),
  ...cat.whiskers.flat().flatMap((w) => w.quaternion.toArray()),
  ...[cat.mouth, ...cat.eyes.flat()].flatMap((o) => [...o.position, ...o.morphTargetInfluences]),
];
const idle = snapshot();
const held = { height: 1.18, swing: 0.2, time: 0.59 };
for (const state of [held, { compression: 1 }, { ...held, height: 0, falling: 1 }]) {
  carryPose(cat, state);
  const expected = snapshot();
  pose(cat, 232);
  carryPose(cat, state);
  assert.deepEqual(snapshot(), expected);
}
assert.deepEqual(snapshot(), idle);
carryPose(cat, held);
const hanging = paws.map((b) => v(0, 0, 1).applyQuaternion(b.q).y);
carryPose(cat, { ...held, falling: 1 });
paws.forEach((b, i) => assert(v(0, 0, 1).applyQuaternion(b.q).y > hanging[i] + 0.25));
carryPose(cat, { ...held, reduced: true });
const calm = snapshot();
carryPose(cat, { ...held, reduced: true, time: 12 });
assert.deepEqual(snapshot(), calm);

// Measure the skinned soles and the silhouette in the garden camera.
const camera = q(-8 * rad, -63 * rad).invert();
const pendant = cat.root.getObjectByName('BellBody');
const meshes = [];
cat.root.traverse((o) => {
  if (o.isMesh) meshes.push(o);
});
const p = v();
let left = Infinity,
  right = -Infinity,
  top = 0,
  high = 0,
  clearance = Infinity;
function surfaces(height) {
  const center = pendant.getWorldPosition(v());
  for (const mesh of meshes) {
    const pos = mesh.geometry.attributes.position;
    const front = mesh.name.startsWith('Sleeve');
    let sole = Infinity,
      low = Infinity,
      gap = Infinity;
    for (let j = 0; j < pos.count; j++) {
      mesh.getVertexPosition(j, p).applyMatrix4(mesh.matrixWorld);
      low = Math.min(low, p.y);
      if (front && pos.getZ(j) >= upperLength + foreLength) sole = Math.min(sole, p.y);
      if (front || mesh.name === 'Bib') gap = Math.min(gap, p.distanceToSquared(center));
      high = Math.max(high, p.y);
      p.applyQuaternion(camera);
      left = Math.min(left, p.x);
      right = Math.max(right, p.x);
      top = Math.max(top, p.y);
    }
    assert(low >= -1e-6 && gap > 0.129 ** 2, mesh.name + ' floor or bell');
    if (mesh.name.startsWith('RearBoot')) sole = low;
    if (front || mesh.name.startsWith('RearBoot')) {
      assert(height ? sole > 0 && sole < height : sole < 1e-6, mesh.name + ' contact');
      if (height === held.height) clearance = Math.min(clearance, sole);
    }
  }
}

const trailing = [...paws, tail.at(-1)];
for (const height of [0, 0.001, 0.15, 0.32, 0.56, 0.64, 0.79, 0.94, 1.18]) {
  for (const phase of [0, 0.5, 1]) {
    const compression = height ? 0 : phase;
    let previous;
    for (const swing of [-0.2, 0, 0.2]) {
      // The widest tail sweep happens partway through the lift.
      const time = height === 0.64 ? 1.385 : 0.65 + 2.8 * phase;
      carryPose(cat, { height, swing, compression, falling: phase, time });
      assert(cat.root.matrix.equals(root));
      for (const b of cat.bones) assert(b.getWorldPosition(p).distanceTo(b.p) < 1e-8, b.name);
      for (const [b, length] of lengths) assert(Math.abs(b.position.length() - length) < 1e-8, b.name);
      for (const [b, offset] of sockets) assert(b.position.distanceTo(offset) < 1e-8, b.name);
      for (const { haunch, hock, shoulder, wrist } of legs) {
        assert(shoulder.p.distanceTo(wrist.p) < upperLength + foreLength - 0.005);
        const local = haunch.worldToLocal(p.copy(hock.p));
        const h = local.y / 0.52;
        assert(Math.hypot(local.x / 0.32, h, (local.z + 0.037 * h) / 0.517) < 1, 'detached heel');
      }
      if (height) {
        assert(Math.abs(chest.p.y - chestY - height) < 1e-8);
        if (previous) trailing.forEach((b, i) => assert(b.p.z < previous[i], b.name + ' lag'));
        previous = trailing.map((b) => b.p.z);
        if (height === held.height) assert(head.q.angleTo(seated) > 0.15);
      } else {
        if (compression) assert(chest.p.y < chestY);
        assert(cat.eyes.flat().every((eye) => !eye.morphTargetInfluences[1]));
        paws.forEach((b, i) => assert.deepEqual([b.p, b.q], planted[i]));
      }
      surfaces(height);
    }
  }
}
assert(clearance > 0.6 && clearance < 0.9);
assert(high < 3.5 && top < 3.4 && left > -2.12 && right < 1.5);
console.log({ high, left, right, top, clearance });
