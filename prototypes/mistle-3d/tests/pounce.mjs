import assert from 'node:assert/strict';
import { Scene } from 'three';
import { createKitten } from '../model.js';
import { snowOpacity } from '../clips.js';
import { createSnowball, snowball, playFrames } from '../play.js';
import { fps } from '../motion.js';
import { rad, v } from '../shape.js';
import { toss } from '../throw.js';
import { Hunter, pounceFur } from '../pounce.js';
import { pouncePose } from '../pounce-pose.js';
import { FlungSnow } from '../pounce-snow.js';
import { huntView } from '../pounce-player.js';
import { rollIn, filmTime, pounceFilmFrames, shot, pounceView } from '../pounce-film.js';

const cat = createKitten();
const ball = createSnowball();
const spray = new FlungSnow({ cat, scene: new Scene() });
const c = new Hunter(cat, false, () => 0.38, spray);
const { radius, lane, catchAt, stopAt, hitAt, releaseAt } = snowball;
const mesh = (name) => cat.root.getObjectByName(name);
const point = v();
const boot = cat.joint.legs.map(({ suffix }) =>
  ['Cuff', 'Heel', 'RearBoot'].map((name) => mesh(name + suffix)),
);
const head = mesh('Ginger');
const bell = mesh('BellBody');
const chin = v();
const close = (x, y, tol = 1e-7) => assert(Math.abs(x - y) < tol, x + ' != ' + y);
const same = (a, b) => close(a.distanceTo(b), 0);
function tick(dt) {
  c.tick(dt);
  c.pose(cat, ball);
  same(ball.position, c.ball);
}
function reset(reduced = false) {
  c.reset();
  c.setMotion(reduced);
  tick(0);
}
function framePoint(f) {
  const p = rollIn(f);
  pouncePose(cat, f, p);
  pounceFur(c.stockings, f);
  spray.update(f);
  return p;
}
function project(layout, p, size) {
  const { camera, ch, cw } = layout;
  const angle = camera.az * rad;
  const x = (p.x - camera.x) * Math.cos(angle) - (p.z - camera.z) * Math.sin(angle);
  return cw / 2 - ((Math.abs(x) + size) * ch) / camera.height;
}
function margin(layout) {
  return Math.min(...cat.joint.tail.map((b) => project(layout, b.p, 0.19)));
}
function sample(f) {
  const p = framePoint(f);
  const grains = spray.grains;
  const values = [
    ...(snowOpacity({ position: p }) ? p : []),
    ...cat.bones.flatMap((b) => b.matrixWorld.elements),
    ...cat.gaze.flatMap((g) => g.toArray()),
    grains.count,
  ];
  for (const [cuff, heel, pad] of boot) {
    values.push(+cuff.visible, heel.scale.x, pad.scale.x);
    if (cuff.visible) {
      const xyz = cuff.geometry.attributes.position.array;
      for (let i = 0; i < xyz.length; i += 65) values.push(xyz[i]);
    }
  }
  if (grains.count) values.push(...grains.instanceMatrix.array.subarray(0, grains.count * 16));
  return values;
}
const snapshots = [];
let minTail = Infinity,
  maxGrains = 0;
for (let i = 0; i < playFrames; i++) {
  snapshots.push(sample(i));
  assert(snapshots[i].every(Number.isFinite));
  maxGrains = Math.max(spray.grains.count, maxGrains);
  if (spray.grains.count)
    assert((i > 115 && i <= 164) || (i > hitAt && i < 420), 'unexpected powder at ' + i);
  if ([123, 136, hitAt + 4, 381].includes(i)) assert(spray.grains.count > 0, 'no powder at ' + i);
  if (i > 140) continue;
  for (let az = -180; az <= 180; az += 15) {
    const view = pounceView(cat, 'play', 320, 570, false, 1, az);
    assert(margin(view) > 7, 'tail in review ' + i);
  }
}
for (let i = playFrames - 1; i >= 0; i--) assert.deepEqual(sample(i), snapshots[i], 'reverse at ' + i);
assert(maxGrains > 35);
assert.deepEqual(sample(playFrames), snapshots[0], 'loop');
assert.equal(pounceFilmFrames, 600);
close(filmTime(600), playFrames);
for (let i = 0; i < pounceFilmFrames; i++) {
  const f = filmTime(i);
  assert(filmTime(i + 1) - f >= 0.25 && filmTime(i + 1) - f <= 1.00000001);
  if (f >= 116 && f < 132) close(filmTime(i + 1) - f, 0.25);
  if (f >= hitAt && f < releaseAt) close(filmTime(i + 1) - f, 0.5);
  framePoint(f);
  minTail = Math.min(minTail, margin(shot(f)(cat, 'play', 1920, 1080)));
}
assert(minTail > 75);
for (const f of [catchAt, stopAt, hitAt, releaseAt]) same(rollIn(f), snowball.point(f));
const epsilon = 0.0001;
close(
  (rollIn(catchAt + epsilon).z + rollIn(catchAt - epsilon).z - 2 * rollIn(catchAt).z) / epsilon,
  0,
  0.00001,
);

// Both hind paws clear the snow even on the subframes where the heel
// starts to unfold or the ankle is about to disappear under the fur.
let maxLift = 0;
for (let i = 0; i <= catchAt * 4; i++) {
  const f = i / 4;
  framePoint(f);
  for (const [j, parts] of boot.entries()) {
    let low = Infinity;
    for (const m of parts) {
      if (!m.visible) continue;
      for (let k = 0; k < m.geometry.attributes.position.count; k++) {
        m.getVertexPosition(k, point).applyMatrix4(m.matrixWorld);
        low = Math.min(low, point.y);
      }
    }
    assert(low >= -1e-6, 'ankle below snow ' + f);
    if (cat.joint.legs[j].foot.p.y <= 0.11730001) close(low, 0, 1e-6);
    else assert(low > 0, 'toe caught in snow ' + f);
    maxLift = Math.max(maxLift, low);
  }
}
assert(maxLift > 0.13);

// Follow the actual interactive ball, especially on the shortest roll.
// Check the shaped chin and the bell, not just their joint positions.
let chinGap = Infinity;
const drop = snowball.point(releaseAt).y - radius;
const impactSpeed = Math.sqrt(snowball.vz ** 2 + snowball.vy ** 2 + 2 * snowball.gravity * drop);
for (const z of [2.18, 2.98, 3.41, 4.91]) {
  const origin = v(lane, radius, z);
  const path = toss(origin, { vz: -0.9, pounce: true, limit: z });
  same(origin, path.at(0).point);
  close(path.contact, catchAt / fps);
  const { contact } = path;
  same(path.at(contact).point, snowball.point(catchAt));
  close(
    (path.at(contact + epsilon).point.z + path.at(contact - epsilon).point.z - 2 * path.at(contact).point.z) /
      epsilon,
    0,
    0.0007,
  );
  let last = origin;
  for (let i = 0; i <= Math.ceil(path.duration * 240); i++) {
    const { point: p, frame: f } = path.at(Math.min(i / 240, path.duration));
    if (f < hitAt) assert(p.z <= last.z + 1e-9, 'reversal before the bat');
    else assert(p.z >= last.z - 1e-9);
    if (f >= stopAt && f <= hitAt) same(p, snowball.point(stopAt));
    if (f <= hitAt) close(p.y, radius);
    assert(p.y >= radius - 1e-8 && last.distanceTo(p) <= impactSpeed / 4 + 1e-8, 'ball speed at ' + f);
    last = p;
    if (f < 21 || f >= catchAt || i % 2) continue;
    pouncePose(cat, f, p);
    const h = cat.joint.head;
    assert(cat.gaze.every((g) => g.length() < 0.072));
    if (f >= 31)
      assert(point.set(0, 0, 1).applyQuaternion(h.q).angleTo(p.clone().sub(h.p)) < 0.425, 'gaze ' + f);
    head.worldToLocal(bell.getWorldPosition(chin));
    for (let k = 0; k < head.geometry.attributes.position.count; k++) {
      head.getVertexPosition(k, point);
      chinGap = Math.min(chinGap, point.distanceToSquared(chin));
    }
  }
}
assert(chinGap > 0.129 ** 2, 'chin on bell');
for (const hz of [24, 60, 120]) {
  for (const off of [-1.5, 0, 0.78]) {
    reset();
    if (off) {
      assert(c.pickUp());
      c.guide(off, 0.76);
      for (let k = 0; k < hz; k++) tick(1 / hz);
      c.lower();
      for (let k = 0; k < hz; k++) tick(1 / hz);
      close(c.offset, off, 1e-4);
    }
    const before = c.ball.clone();
    assert(c.pounce());
    assert(
      !c.pounce() &&
        !c.roll() &&
        !c.walk() &&
        !c.stroke() &&
        !c.take() &&
        !c.pickUp() &&
        !c.yawn() &&
        !c.sleep(),
    );
    tick(0);
    same(before, c.ball);
    let leap = false,
      bat = false;
    while (c.mode === 'pounce' && c.elapsed < 10) {
      tick(1 / hz);
      const layout = huntView(c, cat, 'play', 320, 570, false, 1, -63);
      assert(margin(layout) > 10 && project(layout, c.ball, 0.3) > 8, 'garden edge ' + off + ' ' + c.frame);
      if (c.frame > 116 && c.frame < 132) leap = true;
      if (c.frame > releaseAt && c.ball.y > radius) bat = true;
    }
    assert(leap && bat && c.ballReady);
    assert(!spray.grains.count && boot.every(([cuff]) => !cuff.visible));
    assert.equal(c.next, 'stroll');
  }
}
for (const [gesture, height, mode] of [
  [{ vz: -0.7 }, radius, 'pounce'],
  [{ vz: -1.6 }, radius + 0.04, 'pounce'],
  [{ vz: -2.2 }, radius, 'toss'],
  [{ vz: -1, vy: 1 }, radius, 'toss'],
  [{ vz: -0.8 }, 0.66, 'toss'],
  [{ tap: true }, radius, 'toss'],
  [{ vz: -0.7, cancel: true }, radius, 'drop'],
]) {
  reset();
  c.take();
  c.drag(2.6, height);
  assert(!c.pounce() && c.release(gesture));
  assert.equal(c.mode, mode);
}
reset();
assert(c.roll() && c.mode === 'toss');
for (const change of [-1, 48, 102, 112, 126, 141, 228]) {
  reset(change < 0);
  c.pounce();
  if (change < 0) assert.equal(c.mode, 'toss');
  else {
    for (let k = 0; k < change; k++) tick(1 / fps);
    const p = c.ball.clone();
    const h = cat.joint.head.p.clone();
    c.setMotion(true);
    tick(0);
    same(c.ball, p);
    same(h, cat.joint.head.p);
  }
  for (let k = 0; k < 800 && !c.resting; k++) {
    tick(1 / fps);
    if (change < stopAt) close(c.ball.y, radius);
    if (change < 105) assert.notEqual(c.mode, 'pounce');
    assert(!spray.grains.count);
  }
  assert(c.ballReady);
}
console.log({
  forwardAndReverse: playFrames,
  film: pounceFilmFrames,
  minTail,
  maxLift,
  chinGap: Math.sqrt(chinGap),
  maxGrains,
  hz: [24, 60, 120],
});
