import assert from 'node:assert/strict';
import { Matrix4, Raycaster, Vector3 } from 'three';
import { createKitten } from './model.js';
import { frames, foreLength, upperLength, tailLength, tailCount } from './motion.js';

const cat = createKitten(),
  { legs, tail } = cat.joint;
const vertex = new Vector3(),
  meshes = [];
const bind = cat.bones.map((b) => b.matrixWorld.clone());
const hind = legs.map((l) => l.foot.p.clone());
const last = cat.bones.map((b) => ({ p: b.p.clone(), q: b.q.clone() }));
const names = new Set(cat.bones.map((b) => b.name));
assert.equal(names.size, cat.bones.length);
cat.root.traverse((o) => {
  if (!o.isMesh) return;
  meshes.push(o);
  const { normal, skinWeight: weights } = o.geometry.attributes;
  for (let i = 0; i < normal.count; i++) {
    assert(Math.abs(vertex.fromBufferAttribute(normal, i).length() - 1) < 1e-4, o.name);
    if (weights) assert(Math.abs([0, 1, 2, 3].reduce((sum, k) => sum + weights.getComponent(i, k), -1)) < 1e-6);
  }
});

// Head-local measurements are independent of the lens and the pose.
// Keep the broad cheeks and the step down from the forehead to the muzzle.
const head = cat.root.getObjectByName('Ginger');
const shape = head.geometry;
shape.computeBoundingBox();
const extent = shape.boundingBox.getSize(new Vector3());
assert(extent.y < 0.65 * extent.x && extent.y > 0.54 * extent.x, 'head silhouette');
// Keep the nape inside a continuous arc behind the ears.
assert(shape.boundingBox.min.z > -0.62, 'rear skull projection');
let brow = -Infinity;
const points = shape.attributes.position;
for (let i = 0; i < points.count; i++) {
  if (points.getY(i) > 0.1) brow = Math.max(brow, points.getZ(i));
}
assert(shape.boundingBox.max.z - brow > 0.125, 'muzzle projection');

// Cast opposite rays through the same point on the planted paw.
// The soft surfaces should just meet without swallowing the wrist.
const supportingPaw = cat.root.getObjectByName('SleeveR');
const up = new Raycaster(new Vector3(), new Vector3(0, 1, 0));
const down = new Raycaster(new Vector3(), new Vector3(0, -1, 0));
function chinContact(f) {
  const { x, z } = legs[0].paw.p;
  up.ray.origin.set(x, 0, z + 0.048);
  down.ray.origin.set(x, 0.43, z + 0.048);
  supportingPaw.computeBoundingSphere();
  const jaw = up.intersectObject(head, false)[0];
  const pad = down.intersectObject(supportingPaw, false)[0];
  assert(jaw && pad, 'chin support missing ' + f);
  const gap = jaw.point.y - pad.point.y;
  assert(gap >= -0.023 && gap <= 0.003, 'chin clearance ' + f + ' ' + gap);
}

// Sample the widest part of the closed fold in head space. Checking
// depth here catches a protruding lid even when it looks fine head-on.
function closedLids() {
  const dir = new Vector3(0, 0, -1).transformDirection(head.matrixWorld);
  for (const [side, name] of [
    [-1, 'EyelidR'],
    [1, 'EyelidL'],
  ]) {
    const origin = new Vector3(side * 0.334, -0.069, 1).applyMatrix4(head.matrixWorld);
    const ray = new Raycaster(origin, dir);
    const skin = ray.intersectObject(head, false)[0];
    const lid = ray.intersectObject(cat.root.getObjectByName(name), false)[0];
    assert(skin && lid, 'missing lid ' + name);
    const raised = skin.distance - lid.distance;
    assert(raised > 0.001 && raised < 0.018, 'closed lid depth ' + name + ' ' + raised);
  }
}

const bellBody = cat.root.getObjectByName('BellBody');
const bellRim = cat.root.getObjectByName('BellRim');
const bellCenter = new Vector3();
const bail = cat.root.getObjectByName('Bail');
const collar = cat.root.getObjectByName('Mint');
const toBand = new Matrix4();
function checkBail(f) {
  const { radiusTop, radiusBottom, height } = collar.geometry.parameters;
  toBand.copy(collar.matrixWorld).invert().multiply(bail.matrixWorld);
  // The ring should pass through the strap as the pendant slides.
  let inside = false,
    outside = false;
  for (let i = 0; i < bail.geometry.attributes.position.count; i++) {
    bail.getVertexPosition(i, vertex).applyMatrix4(toBand);
    const u = vertex.y / height + 0.5;
    if (u < 0 || u > 1) continue;
    const r = radiusBottom + (radiusTop - radiusBottom) * u;
    if (vertex.x ** 2 + vertex.z ** 2 < r * r) inside = true;
    else outside = true;
    if (inside && outside) return;
  }
  assert.fail('bell loop detached from collar at ' + f);
}

const maxBellRadius = bellRim.geometry.parameters.radius + bellRim.geometry.parameters.tube;
const quietTip = new Vector3();
const samplesPerFrame = process.argv.includes('--subframes') ? 4 : 1;
const lidStops = cat.eyes.map(() => 0);
let maxSupportHeight = 0,
  minBellDistance = Infinity,
  chinSamples = 0;
let lowest = Infinity,
  step = 0,
  turn = 0,
  clearance = Infinity;
for (let tick = 0; tick <= frames * samplesPerFrame; tick++) {
  const f = tick / samplesPerFrame;
  cat.seek(f);
  for (const [i, b] of cat.bones.entries()) {
    assert(b.matrixWorld.elements.every(Number.isFinite));
    step = Math.max(step, b.p.distanceTo(last[i].p));
    turn = Math.max(turn, b.q.angleTo(last[i].q));
    last[i].p.copy(b.p);
    last[i].q.copy(b.q);
    assert(b.getWorldPosition(vertex).distanceTo(b.p) < 1e-8);
    if (f === frames) assert(b.matrixWorld.equals(bind[i]), b.name + ' loop');
  }
  for (const [i, l] of legs.entries()) {
    assert(l.foot.p.distanceTo(hind[i]) < 1e-8);
    assert(Math.abs(l.shoulder.p.distanceTo(l.elbow.p) - upperLength) < 1e-7, 'upper ' + f);
    assert(Math.abs(l.elbow.p.distanceTo(l.wrist.p) - foreLength) < 1e-7, 'forearm ' + f);
    assert(l.paw.p.y >= 0.11729);
    if (f < 32 || (f >= 194 && f <= 415) || f >= 478) assert(Math.abs(l.paw.p.y - 0.1173) < 1e-7);
    for (const b of tail) clearance = Math.min(clearance, l.foot.p.distanceTo(b.p));
  }
  for (let j = 1; j < tail.length; j++) {
    assert(Math.abs(tail[j].p.distanceTo(tail[j - 1].p) - tailLength / tailCount) < 1e-8);
  }
  for (const eye of cat.eyes.flat()) {
    const [drowsy, shut] = eye.morphTargetInfluences;
    assert(drowsy >= 0 && shut >= 0 && drowsy + shut <= 1.00001);
    if (f >= 194 && f <= 415) assert.equal(shut, 1);
    if (f === 0 || f === frames) assert.equal(shut + drowsy, 0);
  }
  // A lid may pass through the half-closed shape, but must not stick there.
  for (const [i, eye] of cat.eyes.entries()) {
    lidStops[i] = eye[0].morphTargetInfluences[0] >= 0.99 ? lidStops[i] + 1 : 0;
    assert(lidStops[i] < 10 * samplesPerFrame, 'intermediate lid pose held at ' + f);
  }
  if (f >= 194 && f <= 415) {
    chinContact(f);
    chinSamples++;
    const tip = tail.at(-1).p;
    if (f === 194) quietTip.copy(tip);
    if (f < 309 || f >= 358) assert(tip.distanceTo(quietTip) < 0.002, 'sleeping tail drift ' + f);
  }
  if (f === 30 || f === 232) closedLids();
  const smile = cat.mouth.morphTargetInfluences[0];
  assert(smile >= 0 && smile <= 1);
  for (const aim of cat.gaze) assert(aim.length() < 0.072);
  // Check the deformed vertices, including the cheek, eyelid and lip surfaces.
  if (f === frames) break;
  checkBail(f);
  bellBody.getWorldPosition(bellCenter);
  let support = Infinity;
  for (const mesh of meshes) {
    const foreleg = mesh.name === 'SleeveR' || mesh.name === 'SleeveL';
    const position = mesh.geometry.attributes.position;
    const n = position.count;
    let y = Infinity;
    for (let j = 0; j < n; j++) {
      mesh.getVertexPosition(j, vertex).applyMatrix4(mesh.matrixWorld);
      y = Math.min(y, vertex.y);
      if (foreleg) {
        // Bind-space Z isolates the pads from a possible elbow contact.
        if (position.getZ(j) >= upperLength + foreLength) support = Math.min(support, vertex.y);
        minBellDistance = Math.min(minBellDistance, vertex.distanceToSquared(bellCenter));
      }
    }
    assert(y >= -1e-5 && Number.isFinite(y), mesh.name + ' at ' + f + ' y=' + y);
    lowest = Math.min(lowest, y);
  }
  maxSupportHeight = Math.max(maxSupportHeight, support);
  assert(support < 1e-5, 'both forepaws in the air ' + f);
  assert(minBellDistance >= maxBellRadius ** 2, 'pendant touches foreleg ' + f);
}
assert(step * samplesPerFrame < 0.05 && turn * samplesPerFrame < 0.11);
assert(clearance > 0.228 + 0.182);
console.log({
  frames,
  samples: frames * samplesPerFrame,
  joints: names.size,
  lowest,
  maxSupportHeight,
  chinSamples,
  bellClearance: Math.sqrt(minBellDistance) - maxBellRadius,
  maxJointStep: step,
  maxTurnRadians: turn,
  tailToRearPawCenters: clearance,
});
