import assert from 'node:assert/strict';
import { DoubleSide, Raycaster } from 'three';
import { createKitten } from '../model.js';
import { createSnowball } from '../play.js';
import { fps, upperLength, foreLength, tailLength, tailCount } from '../motion.js';
import { rad, v } from '../shape.js';
import { curlFrames, asleepAt, wakeAt, curlPose } from '../curl-pose.js';
import { curlShot, curlView } from '../curl-film.js';
import { Nester } from '../curl.js';

const samples = process.argv.includes('--subframes') ? 4 : 1;
const cat = createKitten();
const { legs, tail, hips, head, neck, chest, ribs, ears } = cat.joint;
const mesh = (name) => cat.root.getObjectByName(name);
const close = (a, b, tolerance = 1e-7) => assert(Math.abs(a - b) < tolerance, a + ' != ' + b);
assert.equal(curlFrames / fps, 14);
const pose = () => [
  ...cat.bones.flatMap((b) => b.matrixWorld.elements),
  ...cat.whiskers.flat().flatMap((w) => w.quaternion.toArray()),
  ...cat.eyes.flat().flatMap((o) => o.morphTargetInfluences),
  ...cat.gaze.flatMap((g) => g.toArray()),
  ...mesh('Coat').morphTargetInfluences,
  ...legs.flatMap(({ suffix }) => mesh('Thigh' + suffix).matrixWorld.elements),
  ...cat.mouth.morphTargetInfluences,
];
curlPose(cat, 0);
const links = legs.flatMap(({ shoulder, elbow, wrist, paw, haunch, knee, hock, foot }) => [
  [shoulder, elbow, upperLength],
  [elbow, wrist, foreLength],
  [wrist, paw, paw.position.length()],
  [haunch, knee, knee.position.length()],
  [knee, hock, hock.position.length()],
  [hock, foot, foot.position.length()],
]);
for (let i = 1; i <= tailCount; i++) links.push([tail[i - 1], tail[i], tailLength / tailCount]);
const previous = cat.bones.map((b) => ({ p: b.p.clone(), q: b.q.clone() }));
const snapshots = [];
const paws = legs.flatMap(({ paw, foot }) => [paw, foot]);
let planted;
let maxStep = 0,
  maxTurn = 0;
for (let i = 0; i <= curlFrames * samples; i++) {
  const f = i / samples;
  curlPose(cat, f);
  // The near toes stay grounded while the hock swivels and the opposite
  // hind leg folds. Check their position throughout the turn in both directions.
  if (f === 51) planted = legs[0].foot.p.clone();
  if (f >= 51 && f <= 780) {
    assert(legs[0].foot.p.distanceTo(planted) < 1e-7, 'hind pad slipped ' + f);
  }
  // The head moves sideways to rest on a paw. Limit its height over the
  // chest independently of that reach, including the first peek on waking.
  assert(head.p.y - chest.p.y < 0.50, 'head above chest ' + f);
  assert(neck.p.distanceTo(chest.p) < 0.23, 'collar to chest ' + f);
  assert(head.p.distanceTo(neck.p) < 0.54, 'head to collar ' + f);
  for (const [a, b, len] of links) close(a.p.distanceTo(b.p), len);
  assert(legs[0].paw.p.distanceTo(legs[1].paw.p) > 0.421, 'forepaws crossed ' + f);
  assert(
    legs.some(({ paw }) => paw.p.y <= 0.117301),
    'unsupported chest ' + f,
  );
  assert(
    legs.some(({ foot }) => foot.p.y <= 0.117301),
    'unsupported hip ' + f,
  );
  for (const p of paws) {
    const prev = previous[p.idIndex].p;
    if (prev.y <= 0.11730001 && p.p.y <= 0.11730001) close(prev.distanceTo(p.p), 0, 1e-6);
    for (const j of tail.slice(8)) assert(j.p.distanceTo(p.p) > 0.285, 'tail crossed ' + p.name + ' ' + f);
  }
  for (const [j, b] of cat.bones.entries()) {
    const step = b.p.distanceTo(previous[j].p) * samples,
      turn = b.q.angleTo(previous[j].q) * samples;
    assert(step < 0.061 && turn < 0.14, b.name + ' discontinuity ' + f + ' ' + step + ' ' + turn);
    maxStep = Math.max(maxStep, step);
    maxTurn = Math.max(maxTurn, turn);
    previous[j].p.copy(b.p);
    previous[j].q.copy(b.q);
  }
  if (Number.isInteger(f)) {
    const values = pose();
    assert(values.every(Number.isFinite));
    snapshots.push(values);
  }
}
console.log({ intervals: curlFrames * samples, maxStep, maxTurn });
snapshots[0].forEach((x, i) => close(x, snapshots.at(-1)[i]));
for (let f = curlFrames - 1; f >= 0; f--) {
  curlPose(cat, f);
  assert.deepEqual(pose(), snapshots[f], 'reverse seek ' + f);
}

// Cast opposing rays through the actual skinned paw and the tapered
// end of the plume. The jaw rests on fur, with space above the tail.
const skull = mesh('Ginger'),
  arm = mesh('SleeveR'),
  plume = mesh('Plume');
const up = new Raycaster(v(), v(0, 1, 0)),
  down = new Raycaster(v(), v(0, -1, 0));
function gap(o, x, z) {
  up.ray.origin.set(x, 0, z);
  down.ray.origin.set(x, 0.41, z);
  o.computeBoundingSphere();
  const bottom = up.intersectObject(skull, false)[0],
    top = down.intersectObject(o, false)[0];
  assert(bottom && top, 'missing surface ' + o.name);
  return bottom.point.y - top.point.y;
}
function support() {
  const paw = legs[0].paw.p,
    tip = tail.at(-1).p;
  const pad = gap(arm, paw.x + 0.05, paw.z - 0.05);
  const end = gap(plume, tip.x + 0.05, tip.z - 0.1);
  assert(pad >= -0.023 && pad <= 0.003, 'chin to paw ' + pad);
  assert(end >= -0.005 && end <= 0.03, 'tail to cheek ' + end);
}
for (const f of [asleepAt, 335, 388, 393, 399, 403, 410, 418, 520, wakeAt]) {
  curlPose(cat, f);
  support();
}
curlPose(cat, asleepAt, { pet: 1 });
support();

const collar = mesh('Mint'),
  coat = mesh('Coat');
const { radiusTop, radiusBottom, height } = collar.geometry.parameters;
const { tube } = mesh('CollarLower').geometry.parameters;
const p = v(),
  delta = v(),
  bell = v(),
  ray = new Raycaster();
const parts = [];
cat.root.traverse((o) => {
  if (o.isMesh && o.visible) parts.push(o);
});
coat.material.side = DoubleSide;
function seam(f) {
  coat.boundingSphere = null;
  for (let i = 0; i < 48; i += 4) {
    plume.getVertexPosition(i, p).applyMatrix4(plume.matrixWorld);
    const len = delta.copy(p).sub(hips.p).length();
    ray.set(hips.p, delta.normalize());
    const edge = ray.intersectObject(coat, false)[0];
    assert(edge && edge.distance > len + 0.006, 'tail root ' + f);
  }
}
function sides({ camera: c, cw, ch }, b, r) {
  const x = (b.p.x - c.x) * Math.cos(c.az * rad) - (b.p.z - c.z) * Math.sin(c.az * rad);
  return cw / 2 - ((Math.abs(x) + r) * ch) / c.height;
}
let minMargin = Infinity,
  minClearance = Infinity;
for (let f = 0; f < curlFrames; f++) {
  curlPose(cat, f);
  if (f % 8 === 0) seam(f);
  for (let az = -180; az < 180; az += 15) {
    const layout = curlView(cat, 'rest', 320, 568, false, 1, az);
    for (const b of tail) assert(sides(layout, b, 0.19) > 7, 'tail crop ' + f);
    assert(sides(layout, head, 0.88) > 7, 'head crop ' + f);
  }
  const { camera: c } = curlShot(f)(cat, 'rest', 1920, 1080);
  const sa = Math.sin(c.az * rad),
    ca = Math.cos(c.az * rad),
    se = Math.sin(c.el * rad),
    ce = Math.cos(c.el * rad);
  const inverse = collar.matrixWorld.clone().invert();
  mesh('BellBody').getWorldPosition(bell);
  let low = Infinity;
  for (const o of parts) {
    if (!o.visible) continue;
    const sleeve = o.name.startsWith('Sleeve');
    for (let i = 0; i < o.geometry.attributes.position.count; i++) {
      o.getVertexPosition(i, p).applyMatrix4(o.matrixWorld);
      low = Math.min(low, p.y);
      const x = p.x - c.x,
        z = p.z - c.z;
      const u = ca * x - sa * z,
        w = (p.y - c.focus) * ce - se * (sa * x + ca * z);
      minMargin = Math.min(
        minMargin,
        960 - (Math.abs(u) * 1080) / c.height,
        540 - (Math.abs(w) * 1080) / c.height,
      );
      if (sleeve || o === skull || o.name === 'Bib')
        minClearance = Math.min(minClearance, p.distanceTo(bell) - 0.129);
      if (sleeve) {
        const local = delta.copy(p).applyMatrix4(inverse);
        const r = Math.sqrt(local.x * local.x + local.z * local.z);
        const dr = Math.max(0, radiusTop - r, r - radiusBottom),
          dy = Math.max(0, Math.abs(local.y) - height / 2);
        minClearance = Math.min(minClearance, Math.sqrt(dr * dr + dy * dy) - tube);
      }
    }
  }
  assert(low >= -1e-6 && low < 1e-5, 'snow contact ' + f + ' ' + low);
  assert(minMargin > 24, 'film crop ' + f + ' ' + minMargin);
  assert(minClearance > 0, 'collar or bell ' + f + ' ' + minClearance);
}
console.log({ forwardAndReverse: curlFrames, minMargin, minClearance });

// Garden time is independent of the film. Explicit sleep must hold across
// the end of the clip, petting, frame drops and motion preference changes.
const ball = createSnowball();
const c = new Nester(cat, false, () => 0.47);
function tick(dt) {
  c.tick(dt);
  c.pose(cat, ball);
  assert(ball.visible);
  assert(c.cover >= 0 && c.cover <= 1);
}
function reset(reduced = false) {
  c.setMotion(reduced);
  c.reset();
  c.enabled = true;
  tick(0);
}
function advance(seconds, hz = fps) {
  for (let i = 0; i < Math.round(seconds * hz); i++) tick(1 / hz);
}
function until(mode, hz) {
  const start = c.clock;
  while (c.mode !== mode && c.clock - start < 8) tick(1 / hz);
  assert.equal(c.mode, mode);
  return c.clock - start;
}
const rates = [24, 60, 120];
for (const hz of rates) {
  reset();
  assert(c.curl());
  const here = c.ball.clone();
  assert(!c.curl() && !c.take() && !c.sleep() && !c.pickUp() && !c.hug());
  close(until('curled', hz), asleepAt / fps, 1 / hz + 1e-7);
  assert.deepEqual(coat.morphTargetInfluences, [0, 0, 0, 1]);
  assert(c.canPet && !c.resting);
  const chin = head.p.clone(),
    ear = ears[1].q.clone();
  // Compare the extremes over one whole breath. Two samples at similar
  // heights on opposite sides of an exhale don't measure its amplitude.
  let highest = -Infinity,
    lowest = Infinity,
    twitch = 0;
  for (let i = 0; i < Math.ceil(3.2 * hz); i++) {
    tick(1 / hz);
    highest = Math.max(highest, ribs.p.y);
    lowest = Math.min(lowest, ribs.p.y);
    twitch = Math.max(twitch, ears[1].q.angleTo(ear));
    close(chin.distanceTo(head.p), 0);
  }
  close(highest - lowest, 0.048, 0.0002);
  assert(twitch > 0.1 && twitch < 0.27);
  advance(19, hz);
  assert.equal(c.cover, 1);
  assert.equal(c.mode, 'curled');
  assert(c.stroke());
  advance(0.38, hz);
  assert(c.pet > 0.75);
  support();
  assert(c.curl());
  assert(!c.curl() && !c.stroke());
  close(until('awake', hz), (curlFrames - wakeAt) / fps, 1 / hz + 1e-7);
  close(here.distanceTo(c.ball), 0);
  assert(c.cover < 0.001);
  advance(0.8, hz);
  assert.equal(c.mode, 'yawn');
}
reset(true);
assert(c.curl());
until('curled', fps);
advance(0.6);
assert(!c.moving);
const held = pose();
advance(3);
assert.deepEqual(pose(), held);
assert(c.stroke());
advance(2);
assert(!c.moving);
assert(c.curl());
until('awake', fps);
assert(c.sleep());
assert(!c.curl());

for (const f of [29, 187, 245, 393, 610, 678, 778]) {
  reset();
  assert(c.curl());
  if (f >= wakeAt) {
    until('curled', fps);
    assert(c.curl());
    advance((f - wakeAt) / fps);
  } else advance(f / fps);
  const point = head.p.clone();
  c.setMotion(true);
  tick(0);
  close(point.distanceTo(head.p), 0);
  if (f < wakeAt) {
    until('curled', fps);
    advance(0.6);
    assert(!c.moving);
    assert(c.curl());
  }
  advance(0.12);
  c.setMotion(false);
  until('awake', fps);
  assert.deepEqual(coat.morphTargetInfluences, [0, 0, 0, 0]);
  for (const { suffix } of legs) {
    const thigh = mesh('Thigh' + suffix);
    close(thigh.position.length(), 0);
    close(thigh.scale.distanceTo(v(1, 1, 1)), 0);
  }
  assert(c.hug());
}
console.log({ liveHz: rates, heldSleep: true, reduced: true, restored: true });
