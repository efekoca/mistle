import assert from 'node:assert/strict';
import { DoubleSide, Raycaster, Scene } from 'three';
import { createKitten } from '../model.js';
import { fps, upperLength, foreLength, tailCount, tailLength } from '../motion.js';
import { createSnowball, placeSnowball, snowball, playFrames } from '../play.js';
import { rad, v } from '../shape.js';
import { FlungSnow } from '../pounce-snow.js';
import { pounceFur } from '../pounce.js';
import { rollIn, pounceView } from '../pounce-film.js';
import { huntView } from '../pounce-player.js';
import { hugShot } from '../hug-film.js';
import { Snuggle, turnBall } from '../hug.js';
import { hugPose, hugFur, catchTime, hugFrames, holdAt, embrace } from '../hug-pose.js';

const samples = process.argv.includes('--subframes') ? 4 : 1;
const cat = createKitten();
const ball = createSnowball();
const spray = new FlungSnow({ cat, scene: new Scene() });
const c = new Snuggle(cat, false, () => 0.32, spray);
const mesh = (name) => cat.root.getObjectByName(name);
const { legs, hips, tail, head, chest } = cat.joint;
const close = (a, b, tolerance = 1e-7) => assert(Math.abs(a - b) < tolerance, a + ' != ' + b);
const same = (a, b) => close(a.distanceTo(b), 0);
const end = holdAt + embrace;
assert.equal(hugFrames, 744);
assert.equal(hugFrames / fps, 12.4);

function seek(f) {
  const base = catchTime(f);
  const incoming = rollIn(base);
  const grasp = hugPose(cat, f, incoming);
  if (grasp) hugFur(c.stockings, f);
  else pounceFur(c.stockings, base);
  placeSnowball(ball, grasp?.point ?? incoming);
  if (grasp) turnBall(ball, grasp);
  ball.updateMatrixWorld(true);
  spray.update(base);
}

function snapshot() {
  return [
    ...cat.bones.flatMap((b) => b.matrixWorld.elements),
    ...cat.whiskers.flat().flatMap((w) => w.quaternion.toArray()),
    ...cat.eyes.flat().flatMap((e) => e.morphTargetInfluences),
    ...cat.gaze.flatMap((g) => g.toArray()),
    ...cat.mouth.morphTargetInfluences,
    ...ball.position,
    ...ball.children[0].quaternion.toArray(),
    spray.grains.count,
    ...legs.flatMap(({ suffix }) => {
      const cuff = mesh('Cuff' + suffix);
      return cuff.visible ? [1, ...cuff.geometry.attributes.position.array.slice(2910, 2922)] : [0];
    }),
  ];
}

function margin({ camera, cw, ch }, p, r) {
  const a = camera.az * rad;
  const x = (p.x - camera.x) * Math.cos(a) - (p.z - camera.z) * Math.sin(a);
  return cw / 2 - ((Math.abs(x) + r) * ch) / camera.height;
}
const snapshots = [];
let filmMargin = Infinity;
for (let f = 0; f < hugFrames; f++) {
  seek(f);
  const value = snapshot();
  assert(value.every(Number.isFinite), 'finite pose ' + f);
  snapshots.push(value);
  const view = hugShot(f)(cat, 'play', 1920, 1080);
  for (const part of tail) filmMargin = Math.min(filmMargin, margin(view, part.p, 0.19));
  if (f < holdAt || f > end) continue;
  assert.equal(spray.grains.count, 0, 'early spray ' + f);
  for (let az = -180; az <= 180; az += 15) {
    const review = pounceView(cat, 'play', 320, 570, false, 1, az);
    for (const part of tail) assert(margin(review, part.p, 0.19) > 7, 'tail in review ' + f);
    assert(margin(review, head.p, 0.88) > 7, 'head in review ' + f);
  }
}
assert(filmMargin > 86, 'film tail margin ' + filmMargin);
for (let f = hugFrames - 1; f >= 0; f--) {
  seek(f);
  assert.deepEqual(snapshot(), snapshots[f], 'reverse seek ' + f);
}
close(catchTime(hugFrames), playFrames);
for (const f of [holdAt, end]) {
  seek(f);
  const base = snapshot();
  for (const d of [-0.00001, 0.00001]) {
    seek(f + d);
    const next = snapshot();
    assert(
      next.every((x, i) => Math.abs(x - base[i]) < 0.00001),
      'splice ' + f + ' ' + d + ' ' + next.findIndex((x, i) => Math.abs(x - base[i]) >= 0.00001),
    );
  }
}

// The actual textured snow surface is irregular. Trace the closest part
// of each mitten back to it, rather than measuring between bone centres.
const ray = new Raycaster();
const p = v(),
  nearest = v(),
  delta = v(),
  pendant = v();
const collar = mesh('Mint');
const { radiusTop, radiusBottom, height } = collar.geometry.parameters;
const { tube } = mesh('CollarLower').geometry.parameters;
const meshes = [];
cat.root.traverse((o) => {
  if (o.isMesh) meshes.push(o);
});
const coat = mesh('Coat'),
  plume = mesh('Plume');
coat.material.side = DoubleSide;
let shallow = -Infinity,
  deep = Infinity,
  maxGap = 0;
function surfaces(f) {
  let floor = Infinity;
  mesh('BellBody').getWorldPosition(pendant);
  const toBand = collar.matrixWorld.clone().invert();
  for (const o of meshes) {
    if (!o.visible) continue;
    const arm = o.name.startsWith('Sleeve');
    const count = o.geometry.attributes.position.count;
    let dist = Infinity,
      low = Infinity,
      band = Infinity,
      bell = Infinity;
    for (let i = 0; i < count; i++) {
      o.getVertexPosition(i, p).applyMatrix4(o.matrixWorld);
      low = Math.min(low, p.y);
      const d = p.distanceToSquared(ball.position);
      if (d < dist) {
        dist = d;
        nearest.copy(p);
      }
      if (!arm) continue;
      bell = Math.min(bell, p.distanceToSquared(pendant));
      const { x, y, z } = delta.copy(p).applyMatrix4(toBand);
      const r = Math.sqrt(x * x + z * z);
      const dr = Math.max(0, radiusTop - r, r - radiusBottom);
      const dy = Math.max(0, Math.abs(y) - height / 2);
      band = Math.min(band, dr * dr + dy * dy);
    }
    const label = o.name + ' at ' + f;
    assert(low >= -1e-6, 'below snow ' + label + ' ' + low);
    floor = Math.min(floor, low);
    assert(Math.sqrt(dist) > snowball.radius - 0.016, 'snow overlap ' + label);
    if (!arm) continue;
    assert(bell > 0.129 ** 2 && band > (tube + 0.003) ** 2, 'accessory ' + label);
    delta.copy(nearest).sub(ball.position).normalize();
    ray.ray.origin.copy(ball.position).add(delta);
    ray.ray.direction.copy(delta).negate();
    const hit = ray.intersectObject(ball.children[0], false)[0];
    const gap = Math.sqrt(dist) - (1 - hit.distance);
    assert(gap < 0 && gap > -0.013, 'grip ' + label + ' ' + gap);
    deep = Math.min(deep, gap);
    shallow = Math.max(shallow, gap);
  }
  maxGap = Math.max(maxGap, floor);
  assert(floor < 0.015, 'ground contact ' + f);
}

// Cast outwards from the hips. The hidden cut end of the tail must
// remain inside the actual deformed coat, even on the return roll.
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

const fixed = legs.flatMap(({ shoulder, elbow, wrist, paw, haunch, knee, hock, foot }) => [
  [shoulder, elbow, upperLength],
  [elbow, wrist, foreLength],
  [wrist, paw, paw.position.length()],
  [haunch, knee, knee.position.length()],
  [hock, foot, foot.position.length()],
]);
for (let i = 1; i <= tailCount; i++) fixed.push([tail[i - 1], tail[i], tailLength / tailCount]);
seek(holdAt);
const last = cat.bones.map((b) => ({ p: b.p.clone(), q: b.q.clone() }));
const prev = ball.position.clone();
let peak = 0;
for (let i = 0; i <= embrace * samples; i++) {
  const f = holdAt + i / samples;
  seek(f);
  for (const [a, b, len] of fixed) close(a.p.distanceTo(b.p), len);
  for (const [j, b] of cat.bones.entries()) {
    assert(b.p.distanceTo(last[j].p) * samples < 0.1, 'jump ' + b.name + ' ' + f);
    assert(b.q.angleTo(last[j].q) * samples < 0.19, 'turn ' + b.name + ' ' + f);
    last[j].p.copy(b.p);
    last[j].q.copy(b.q);
  }
  assert(ball.position.y >= snowball.radius - 1e-9);
  assert(prev.distanceTo(ball.position) * samples < 0.085, 'ball step ' + f);
  prev.copy(ball.position);
  peak = Math.max(peak, ball.position.y);
  if (f >= holdAt + 76 && f <= holdAt + 158) {
    assert(delta.set(0, 1, 0).applyQuaternion(chest.q).y < -0.7, 'incomplete roll ' + f);
    assert(ball.position.y > 1.2);
  }
  surfaces(f);
  if ((f - holdAt) % 6 === 0) seam(f);
}
assert(peak > 1.39);
const kicks = [84, 102, 120].map((t) => {
  seek(holdAt + t);
  return legs.map((l) => l.foot.p.z);
});
assert(kicks[0][0] > kicks[0][1] + 0.17);
assert(kicks[1][1] > kicks[1][0] + 0.17);
assert(kicks[2][0] > kicks[2][1] + 0.17);
console.log({
  forwardAndReverse: hugFrames,
  intervals: embrace * samples,
  deep,
  shallow,
  peak,
  filmMargin,
  maxGap,
});

function tick(dt) {
  c.tick(dt);
  c.pose(cat, ball);
  same(c.ball, ball.position);
}
function reset(reduced = false) {
  c.reset();
  c.setMotion(reduced);
  tick(0);
}

// A carry changes both the camera and the rolling distance. Test the
// live path with time steps that don't divide the contact times evenly.
for (const hz of [24, 60, 120]) {
  for (const offset of [-1.5, 0, 0.78]) {
    reset();
    if (offset) {
      assert(c.pickUp());
      c.guide(offset, 0.76);
      for (let i = 0; i < hz; i++) tick(1 / hz);
      c.lower();
      for (let i = 0; i < hz; i++) tick(1 / hz);
      close(c.offset, offset, 0.0001);
    }
    const before = c.ball.clone();
    assert(c.hug() && c.hugging);
    assert(!c.hug() && !c.pounce() && !c.roll() && !c.take() && !c.pickUp() && !c.sleep() && !c.yawn());
    tick(0);
    same(before, c.ball);
    let air = false,
      back = false,
      returning = false;
    for (let i = 0; c.hugging && i < hz * 14; i++) {
      tick(1 / hz);
      const layout = huntView(c, cat, 'play', 320, 570, false, 1, -63);
      assert(margin(layout, c.ball, snowball.radius) > 8, 'ball clipped ' + offset + ' ' + c.frame);
      for (const part of tail)
        assert(margin(layout, part.p, 0.19) > 10, 'tail clipped ' + offset + ' ' + c.frame);
      if (c.frame > 116 && c.frame < 132) air = true;
      if (c.frame > holdAt + 80 && c.frame < holdAt + 120) {
        assert(c.grasp && c.ball.y > 1.2 && !spray.grains.count);
        back = true;
      }
      if (c.frame > embrace + snowball.releaseAt && c.ball.y > snowball.radius) returning = true;
    }
    assert(air && back && returning && c.ballReady && !c.grasp && !spray.grains.count);
    assert(legs.every((l) => !mesh('Cuff' + l.suffix).visible));
    assert(c.pounce() && !c.hugging);
  }
}
reset(true);
assert(!c.hug() && c.ballReady && c.pounce() && c.mode === 'toss');
const changes = [43, 113, 153, 200, 225, 266, 341, 436, 515];
for (const change of changes) {
  reset();
  assert(c.hug());
  for (let i = 0; i < change; i++) tick(1 / fps);
  const point = c.ball.clone(),
    face = head.p.clone();
  c.setMotion(true);
  tick(0);
  same(c.ball, point);
  same(head.p, face);
  for (let i = 0; !c.resting && i < 1100; i++) {
    tick(1 / fps);
    assert(!spray.grains.count);
    if (change < holdAt) assert(!c.grasp);
  }
  assert(c.ballReady && !c.hugging);
}
console.log({ liveHz: [24, 60, 120], offsets: 3, motionChanges: changes.length });
