import assert from 'node:assert/strict';
import { Raycaster } from 'three';
import { createKitten } from '../model.js';
import { foreLength, fps, tailCount, tailLength, upperLength } from '../motion.js';
import { createSnowball, playPose, setSnowball, snowball } from '../play.js';
import { pouncePose } from '../pounce-pose.js';
import { v } from '../shape.js';

const samples = process.argv.includes('--subframes') ? 4 : 1;
const cat = createKitten();
const ball = createSnowball();
const snow = ball.children[0];
const { legs, hips, lumbar, ribs, chest, head, ears, tail, bell } = cat.joint;
const [near, far] = legs;
const seek = cat.seek;
const root = cat.root.matrix.clone();
const earOffsets = ears.map((e) => e.position.clone());
const pendant = cat.root.getObjectByName('BellBody');
const collar = cat.root.getObjectByName('Mint');
const { radiusTop, radiusBottom, height } = collar.geometry.parameters;
const { tube } = cat.root.getObjectByName('CollarLower').geometry.parameters;
const fixed = legs.flatMap(({ shoulder, elbow, wrist, paw, haunch, knee, hock, foot }) => [
  [shoulder, elbow, upperLength],
  [elbow, wrist, foreLength],
  [wrist, paw, paw.position.length()],
  [haunch, knee, knee.position.length()],
  [hock, foot, foot.position.length()],
]);
for (let i = 1; i <= tailCount; i++) fixed.push([tail[i - 1], tail[i], tailLength / tailCount]);
assert.equal(fps, 60);
assert.equal(snowball.catchAt, 138);
assert(snowball.point(138).distanceTo(v(-0.12, 0.29, 1.68)) < 1e-9);

function snapshot() {
  return [
    ...cat.bones.flatMap((b) => b.matrixWorld.toArray()),
    ...cat.whiskers.flat().flatMap((w) => w.quaternion.toArray()),
    ...cat.gaze.flatMap((g) => g.toArray()),
    ...[...cat.eyes.flat(), cat.mouth].flatMap((m) => [...m.position, ...m.morphTargetInfluences]),
  ];
}

// Exercise both sides of the edit, including the face channels that are
// not part of the skeleton, and seek back from unrelated poses.
for (const f of [0, 138, 138.25, 148, 219.5, 356, 504]) {
  playPose(cat, f);
  const reference = snapshot();
  cat.seek(232);
  pouncePose(cat, f);
  assert.deepEqual(snapshot(), reference, 'play handoff at ' + f);
  if (f === 0 || f === 138) {
    pouncePose(cat, f ? f - 1e-5 : 1e-5);
    assert(
      snapshot().every((x, i) => Math.abs(x - reference[i]) < 1e-6),
      'pop at ' + f,
    );
  }
}
for (const f of [9.5, 34.125, 65.75, 89, 114.25, 123.75, 137.875]) {
  pouncePose(cat, f);
  const direct = snapshot();
  cat.seek(238);
  pouncePose(cat, f);
  assert.deepEqual(snapshot(), direct, 'seek at ' + f);
}

const airborne = new Map([
  [
    near.paw,
    [
      [50, 65],
      [107, Infinity],
    ],
  ],
  [
    far.paw,
    [
      [34, 49],
      [109, 132],
    ],
  ],
  [
    near.foot,
    [
      [29, 41],
      [53, 65],
      [116, 136],
    ],
  ],
  [
    far.foot,
    [
      [17, 29],
      [41, 53],
      [115, 134],
    ],
  ],
]);
const planted = new Map();
const pads = new Map();
for (const { suffix, paw, foot } of legs) {
  pads.set('Sleeve' + suffix, paw);
  pads.set('RearBoot' + suffix, foot);
}
const meshes = [];
cat.root.traverse((o) => {
  if (o.isMesh) meshes.push(o);
});
const count = Math.max(...meshes.map((o) => o.geometry.attributes.position.count));
const vertices = Array.from({ length: count }, () => v());
const ray = new Raycaster();
const bellCenter = v();
const closest = v();
const point = v();

// Resolve small clearances against the actual rotating snow relief.
function sampleSurface(mesh) {
  const pos = mesh.geometry.attributes.position;
  let distance = Infinity;
  for (let i = 0; i < pos.count; i++) {
    const p = mesh.getVertexPosition(i, vertices[i]).applyMatrix4(mesh.matrixWorld);
    const d = p.distanceToSquared(ball.position);
    if (d < distance) {
      distance = d;
      closest.copy(p);
    }
  }
  distance = Math.sqrt(distance);
  if (distance > snowball.radius + 0.04) return distance - snowball.radius;
  const normal = closest.sub(ball.position).normalize();
  ray.ray.origin.copy(ball.position).add(normal);
  ray.ray.direction.copy(normal).negate();
  const hit = ray.intersectObject(snow, false)[0];
  return distance - (1 - hit.distance);
}

// The existing catch compresses the soft paw by about 0.007. In
// the last quarter-frame, never press into the ball earlier than Play.
const mitten = cat.root.getObjectByName('Sleeve' + near.suffix);
for (let f = 137.75; f < 138; f += 1 / 64) {
  setSnowball(ball, f);
  ball.updateMatrixWorld(true);
  playPose(cat, f);
  const reference = sampleSurface(mitten);
  pouncePose(cat, f);
  assert(sampleSurface(mitten) >= reference - 1e-7, 'premature compression ' + f);
}

let approach = Infinity;
let compression;
function surfaces(f) {
  setSnowball(ball, f);
  ball.updateMatrixWorld(true);
  pendant.getWorldPosition(bellCenter);
  const toCollar = collar.matrixWorld.clone().invert();
  for (const mesh of meshes) {
    const pos = mesh.geometry.attributes.position;
    const paw = pads.get(mesh.name);
    const sleeve = mesh.name.startsWith('Sleeve');
    let floor = Infinity;
    let pad = Infinity;
    const gap = sampleSurface(mesh);
    let clearance = Infinity;
    let band = Infinity;
    for (let i = 0; i < pos.count; i++) {
      const p = vertices[i];
      floor = Math.min(floor, p.y);
      if (paw && (!sleeve || pos.getZ(i) >= upperLength + foreLength)) pad = Math.min(pad, p.y);
      if (sleeve || mesh.name === 'Ginger') clearance = Math.min(clearance, p.distanceToSquared(bellCenter));
      if (sleeve) {
        // Bound the tapered band in its own frame, including both rolled edges.
        const { x, y, z } = point.copy(p).applyMatrix4(toCollar);
        const r = Math.sqrt(x * x + z * z);
        const dr = Math.max(0, radiusTop - r, r - radiusBottom);
        const dy = Math.max(0, Math.abs(y) - height / 2);
        band = Math.min(band, dr * dr + dy * dy);
      }
    }
    const label = mesh.name + ' at ' + f;
    assert(floor >= -1e-6, 'below snow ' + label);
    if (paw) assert(planted.has(paw) ? Math.abs(pad) < 1e-6 : pad > 1e-6, 'pad ' + label);
    assert(clearance > 0.129 ** 2, 'bell hits ' + label);
    assert(band > (tube + 0.003) ** 2, 'collar hits ' + label);
    if (paw === near.paw && f === 138) {
      compression = -gap;
      assert(compression > 0 && compression < 0.013, 'missed catch');
    } else {
      approach = Math.min(approach, gap);
      assert(gap > 0.001, 'early contact ' + label);
    }
    // Bound the actual posed triangles across the sleeve, back and
    // tail joints. The saddle has larger triangles at its poles.
    if (mesh.isSkinnedMesh) {
      const indices = mesh.geometry.index.array;
      const limit = (mesh.name === 'Coat' ? 0.17 : 0.06) ** 2;
      let longest = 0;
      for (let i = 0; i < indices.length; i += 3) {
        const a = vertices[indices[i]];
        const b = vertices[indices[i + 1]];
        const c = vertices[indices[i + 2]];
        longest = Math.max(longest, a.distanceToSquared(b), a.distanceToSquared(c), b.distanceToSquared(c));
      }
      assert(longest < limit, 'stretched skin ' + label);
    }
  }
}

pouncePose(cat, 0);
const last = cat.bones.map((b) => ({ p: b.p.clone(), q: b.q.clone(), velocity: v() }));
let maxStep = 0;
let maxTurn = 0;
let maxAcceleration = 0;
let start;
let apex = 0;
let apexFrame;
const flight = [];
let previousCenter;
let previousRise;
for (let tick = 0; tick <= 138 * samples; tick++) {
  const f = tick / samples;
  // Play shortens the shin as the haunch settles. Keep its exact
  // length at each sample through the change of pose.
  playPose(cat, f);
  const shins = legs.map(({ hock }) => hock.position.length());
  pouncePose(cat, f);
  assert.equal(cat.seek, seek);
  assert(cat.root.matrix.equals(root));
  for (const [i, b] of cat.bones.entries()) {
    const prev = last[i];
    assert(b.getWorldPosition(point).distanceTo(b.p) < 1e-8, b.name + ' sync at ' + f);
    assert(Math.abs(b.q.length() - 1) < 1e-8, b.name);
    const velocity = point.subVectors(b.p, prev.p).multiplyScalar(samples);
    maxStep = Math.max(maxStep, velocity.length());
    maxAcceleration = Math.max(maxAcceleration, velocity.distanceTo(prev.velocity) * samples);
    maxTurn = Math.max(maxTurn, b.q.angleTo(prev.q) * samples);
    prev.p.copy(b.p);
    prev.q.copy(b.q);
    prev.velocity.copy(velocity);
  }
  for (const [a, b, length] of fixed) {
    assert(Math.abs(a.p.distanceTo(b.p) - length) < 1e-8, b.name + ' length at ' + f);
  }
  for (const [i, { haunch, knee, hock, foot, shoulder, wrist, paw }] of legs.entries()) {
    assert(Math.abs(knee.p.distanceTo(hock.p) - shins[i]) < 1e-8);
    const local = haunch.worldToLocal(point.copy(hock.p));
    const h = local.y / 0.52;
    assert(Math.hypot(local.x / 0.32, h, (local.z + 0.037 * h) / 0.517) < 1, 'loose heel ' + f);
    assert(point.set(0, 0, 0.522).applyMatrix4(hock.matrixWorld).distanceTo(foot.p) < 0.1);
    assert(haunch.p.distanceTo(hips.p) < 0.5 && shoulder.p.distanceTo(chest.p) < 0.38);
    assert(shoulder.p.distanceTo(wrist.p) < upperLength + foreLength - 0.01);
    assert(paw.p.distanceTo(foot.p) > 0.46);
    assert(ears[i].position.distanceTo(earOffsets[i]) < 1e-8);
    assert(cat.gaze[i].length() < 0.072);
  }
  assert(tail[0].p.distanceTo(hips.p) < 0.46 && tail.at(-1).p.distanceTo(hips.p) > 1);
  assert(Math.abs(Math.hypot(bell.position.x, bell.position.z) - 0.482) < 1e-8);
  assert(Math.abs(bell.position.y + 0.026) < 1e-8);
  assert(head.p.distanceTo(chest.p) < 0.65);
  assert(cat.eyes.flat().every((eye) => eye.morphTargetInfluences.slice(0, 2).every((x) => x === 0)));
  assert(cat.mouth.morphTargetInfluences[0] >= 0 && cat.mouth.morphTargetInfluences[0] <= 1);
  if (f >= 31) {
    const target = snowball.point(f).sub(head.p);
    const gaze = point.set(0, 0, 1).applyQuaternion(head.q);
    assert(gaze.angleTo(target) < 0.41 && gaze.y < -0.13, 'lost the ball ' + f);
  }
  for (const [paw, steps] of airborne) {
    if (steps.some(([a, b]) => f > a && f < b)) planted.delete(paw);
    else if (planted.has(paw)) {
      const stance = planted.get(paw);
      assert(
        paw.matrixWorld.elements.every((x, i) => Math.abs(x - stance.elements[i]) < 1e-8),
        'skid ' + f,
      );
    } else planted.set(paw, paw.matrixWorld.clone());
  }
  assert.equal(!planted.size, f > 116 && f < 132);
  if (!planted.size && Number.isInteger(f)) flight.push(f);
  if (f >= 66 && f <= 100) {
    assert(hips.p.y > lumbar.p.y && lumbar.p.y > ribs.p.y && ribs.p.y > chest.p.y);
    assert(head.p.y < 1.04 && Math.abs(head.p.x + 0.034) < 0.013);
  }
  if (f === 70 || f === 97) assert(hips.p.x < -0.08);
  if (f === 84) assert(hips.p.x > 0.1);
  if (f === 107) start = chest.p.clone();
  if (f >= 108 && chest.p.y > apex) {
    apex = chest.p.y;
    apexFrame = f;
  }
  if (f >= 117 && f <= 130) {
    const center = lumbar.p.clone().lerp(ribs.p, 0.5);
    if (previousCenter) {
      const rise = (center.y - previousCenter.y) * samples;
      if (previousRise !== undefined) {
        const gravity = (previousRise - rise) * samples;
        assert(gravity > 0.007 && gravity < 0.013, 'flight arc ' + f);
      }
      assert((center.z - previousCenter.z) * samples > 0.032, 'stalled leap ' + f);
      previousRise = rise;
    }
    previousCenter = center;
  }
  if (f === 123) {
    assert(Math.abs(chest.p.y - hips.p.y) < 0.05);
    assert(legs.every(({ paw, foot }) => paw.p.z > head.p.z + 0.25 && foot.p.z < hips.p.z + 0.4));
  }
  surfaces(f);
}
const forward = chest.p.z - start.z;
assert(forward > 0.8 && apex - start.y > 0.55 && apexFrame >= 121 && apexFrame <= 125);
assert(maxStep < 0.13 && maxTurn < 0.16 && maxAcceleration < 0.04);
console.log({
  samples,
  airborne: [flight[0], flight.at(-1)],
  forward,
  apexFrame,
  approach,
  compression,
  maxStep,
  maxTurn,
  maxAcceleration,
});
