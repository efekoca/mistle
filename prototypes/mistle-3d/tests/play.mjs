import assert from 'node:assert/strict';
import { Raycaster, Vector3 } from 'three';
import { createKitten } from '../model.js';
import { fps, foreLength, upperLength, tailCount, tailLength } from '../motion.js';
import { playFrames, playPhases, playPose, createSnowball, setSnowball } from '../play.js';

const cat = createKitten(),
  ball = createSnowball();
const [snow, shadow] = ball.children;
const radius = snow.geometry.parameters.radius;
const { legs, tail, head } = cat.joint;
const [near, far] = legs.map((l) => cat.root.getObjectByName('Sleeve' + l.suffix));
const cheek = cat.root.getObjectByName('Ginger');
const bell = cat.root.getObjectByName('BellBody');
const idle = cat.bones.map((b) => b.matrixWorld.clone());
const root = cat.root.matrix.clone(),
  seek = cat.seek;
const planted = legs.map((l) => l.foot.p.clone());
const last = cat.bones.map((b) => ({ p: b.p.clone(), q: b.q.clone() }));
const v = new Vector3(),
  bellPoint = v.clone(),
  closest = v.clone();
const ray = new Raycaster();
const samples = process.argv.includes('--subframes') ? 4 : 1;
assert.equal(fps, 60);
assert(playFrames >= 7 * fps && playFrames <= 11 * fps);
assert.deepEqual(playPhases[0], [0, 'Oturuş']);
for (const [i, [f, name]] of playPhases.entries()) {
  assert(f < playFrames && (!i || f > playPhases[i - 1][0]) && name.length);
}
function render(f) {
  playPose(cat, f);
  setSnowball(ball, f);
  ball.updateMatrixWorld(true);
}

// Find the closest sample on the *skinned* paw or cheek, then cast back
// through that point into the actual rotating, slightly lumpy snow mesh.
function clearance(mesh, paw = false) {
  const pos = mesh.geometry.attributes.position;
  let d = Infinity,
    pad = Infinity,
    pendant = Infinity;
  for (let j = 0; j < pos.count; j++) {
    mesh.getVertexPosition(j, v).applyMatrix4(mesh.matrixWorld);
    if (paw) {
      assert(v.y >= -1e-6, 'foreleg through floor');
      pendant = Math.min(pendant, v.distanceToSquared(bellPoint));
      if (pos.getZ(j) < upperLength + foreLength) continue;
      pad = Math.min(pad, v.y);
    }
    const distance = v.distanceToSquared(ball.position);
    if (distance < d) {
      closest.copy(v);
      d = distance;
    }
  }
  if (paw) assert(pendant > 0.129 ** 2, 'bell hits sleeve');
  let gap = Math.sqrt(d) - radius;
  if (gap < 0.04) {
    const normal = closest.sub(ball.position).normalize();
    ray.ray.origin.copy(ball.position).add(normal);
    ray.ray.direction.copy(normal).negate();
    const hit = ray.intersectObject(snow, false)[0];
    assert(hit, 'snow surface missing');
    gap = Math.sqrt(d) - (1 - hit.distance);
  }
  return { gap, pad };
}

let maxStep = 0,
  maxTurn = 0,
  maxHeight = 0,
  deepest = 0,
  loosest = -Infinity;
let previousZ = Infinity,
  previousY = radius,
  previousDY = 0;
const bounces = [];
const contactOffset = new Vector3();
const contact = (gap, f) => {
  assert(gap >= -0.013 && gap <= 0.001, 'contact at ' + f + ' gap ' + gap);
  deepest = Math.min(deepest, gap);
  loosest = Math.max(loosest, gap);
};
for (let tick = 0; tick <= playFrames * samples; tick++) {
  const f = tick / samples;
  render(f);
  assert.equal(cat.seek, seek);
  assert(cat.root.matrix.equals(root));
  for (const [i, b] of cat.bones.entries()) {
    assert(b.matrixWorld.elements.every(Number.isFinite), b.name + ' at ' + f);
    assert(b.getWorldPosition(v).distanceTo(b.p) < 1e-7);
    if (!f || f === playFrames) assert(b.matrixWorld.equals(idle[i]), b.name + ' loop');
    maxStep = Math.max(maxStep, b.p.distanceTo(last[i].p) * samples);
    maxTurn = Math.max(maxTurn, b.q.angleTo(last[i].q) * samples);
    last[i].p.copy(b.p);
    last[i].q.copy(b.q);
  }
  for (const [i, l] of legs.entries()) {
    assert(l.foot.p.equals(planted[i]));
    assert(Math.abs(l.shoulder.p.distanceTo(l.elbow.p) - upperLength) < 1e-7);
    assert(Math.abs(l.elbow.p.distanceTo(l.wrist.p) - foreLength) < 1e-7);
  }
  for (let j = 1; j < tail.length; j++) {
    assert(Math.abs(tail[j].p.distanceTo(tail[j - 1].p) - tailLength / tailCount) < 1e-7);
  }
  for (const eye of cat.eyes.flat()) {
    const [lower, shut] = eye.morphTargetInfluences;
    assert(lower >= 0 && shut >= 0 && lower + shut <= 1.00001);
    if (f >= 214 && f <= 249) assert.equal(shut, 1);
  }

  const { y, z } = ball.position;
  if (!f || f === playFrames) assert(z >= 6 && !ball.visible);
  assert(ball.visible || z >= 6);
  assert(y >= radius - 1e-8 && Math.abs(y + shadow.position.y - 0.001) < 1e-8);
  assert(Math.abs(shadow.getWorldPosition(v).y - 0.001) < 1e-8);
  assert(Math.abs(snow.rotation.x * radius - (z - 1.48)) < 1e-8);
  if (f > 0) assert(Math.abs(z - previousZ) * samples < 0.08, 'ball jump ' + f);
  if (f <= 148) assert(z <= previousZ);
  if (f >= 148 && f <= 356) assert.equal(z, 1.48, 'ball moved early ' + f);
  if (f <= 356) assert.equal(y, radius);
  if (f > 356 && z < 6) assert(z > previousZ);
  const dy = y - previousY;
  if (dy > 0 && previousDY < 0) bounces.push(f);
  previousDY = dy;
  previousY = y;
  previousZ = z;
  maxHeight = Math.max(maxHeight, y - radius);

  bell.getWorldPosition(bellPoint);
  const a = clearance(near, true),
    b = clearance(far, true);
  assert(Math.min(a.pad, b.pad) < 1e-6, 'unsupported ' + f);
  assert(Math.min(a.gap, b.gap) > -0.013, 'snow pierces paw ' + f);
  assert(ball.position.distanceTo(bellPoint) > radius + 0.129);
  if ((f >= 138 && f <= 305) || (f >= 356 && f <= 362)) contact(a.gap, f);
  // The pad absorbs the incoming roll and powers the outgoing stroke.
  // Neither contact should slide while the ball is moving.
  if (f === 138 || f === 356) contactOffset.subVectors(legs[0].paw.p, ball.position);
  if ((f >= 138 && f <= 148) || (f >= 356 && f <= 362)) {
    assert(v.subVectors(legs[0].paw.p, ball.position).distanceTo(contactOffset) < 1e-7);
  }
  if (f >= 201 && f <= 279) contact(b.gap, f);
  if (f >= 186 && f <= 288) {
    const chin = clearance(cheek).gap;
    assert(chin > -0.013);
    if (f >= 214 && f <= 251) contact(chin, f);
  }
  if (f === 137 || f === 355 || f === 364) assert(a.gap > 0.007, 'early or late touch ' + f);
  if (f === 338) assert(a.gap > 0.26, 'no backswing');
  if (f === 118 || f === 340) {
    const gaze = v.set(0, 0, 1).applyQuaternion(head.q);
    assert(gaze.z > 0.79 && gaze.y < -0.3, 'lost the ball');
  }
}
assert(maxStep < 0.08 && maxTurn < 0.17);
assert(maxHeight > 0.26 && bounces.length === 2);

const dt = 0.001;
render(362 - dt);
const padVelocity = legs[0].paw.p.clone();
render(362);
padVelocity.subVectors(legs[0].paw.p, padVelocity).divideScalar(dt);
const release = ball.position.clone();
render(362 + dt);
const launchVelocity = v.subVectors(ball.position, release).divideScalar(dt);
assert(padVelocity.distanceTo(launchVelocity) < 1e-5);
assert(launchVelocity.y > 0.04 && launchVelocity.z > 0.05);

// Scrubbing across clips and the seam must give the same fractional pose.
function snapshot(f) {
  render(f);
  return [
    ...cat.bones.flatMap((b) => b.matrixWorld.toArray()),
    ...cat.gaze.flatMap((a) => a.toArray()),
    ...cat.whiskers.flat().flatMap((w) => w.quaternion.toArray()),
    ...cat.eyes.flat().flatMap((e) => e.morphTargetInfluences),
    ...cat.mouth.morphTargetInfluences,
    ...ball.position,
    ball.visible,
    snow.rotation.x,
    shadow.material.opacity,
  ];
}
for (const f of [0, 138.25, 224.5, 357.75, 363.125, 377.5, 487]) {
  const direct = snapshot(f);
  cat.seek(232);
  setSnowball(ball, 366);
  assert.deepEqual(snapshot(f - playFrames), direct);
  assert.deepEqual(snapshot(f + playFrames), direct);
}
console.log({
  playFrames,
  samples: playFrames * samples,
  deepest,
  loosest,
  maxStep,
  maxTurn,
  maxHeight,
  bounces,
});
