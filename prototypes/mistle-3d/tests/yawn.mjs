import assert from 'node:assert/strict';
import { createKitten } from '../model.js';
import { createSnowball } from '../play.js';
import { rad, v } from '../shape.js';
import { Dawn } from '../yawn.js';
import { dolly, morning, yawnAt, yawnFilmFrames } from '../yawn-film.js';
import { yawnFrames } from '../yawn-pose.js';

const cat = createKitten(),
  ball = createSnowball();
const c = new Dawn(cat, false, () => 0.25);
const mesh = (name) => cat.root.getObjectByName(name);
const head = mesh('Ginger'),
  mouth = mesh('Yawn'),
  tongue = mesh('Tongue');
const eyes = cat.eyes.flat();
const parts = [head, mouth, tongue, cat.mouth, ...eyes];
const jaw = () => head.morphTargetInfluences[0];
const point = v();
function closed() {
  assert.equal(jaw(), 0);
  assert(!mouth.visible && !tongue.visible);
  assert.equal(cat.mouth.morphTargetInfluences[1], 0);
  for (const eye of eyes) assert.equal(eye.morphTargetInfluences[2], 0);
}
function snapshot() {
  return [
    ...cat.bones.flatMap((b) => b.matrixWorld.toArray()),
    ...cat.gaze.flatMap((g) => g.toArray()),
    ...cat.whiskers.flat().flatMap((w) => w.quaternion.toArray()),
    ...parts.flatMap((obj) => [+obj.visible, ...obj.morphTargetInfluences]),
  ];
}

// Check the deformed chin against the collar. The tongue should stay
// between the lips, even at the very beginning and end of the yawn.
const band = mesh('Mint').matrixWorld.clone();
function bounds(o) {
  let lo = Infinity,
    hi = -Infinity;
  for (let i = 0; i < o.geometry.attributes.position.count; i++) {
    o.getVertexPosition(i, point);
    lo = Math.min(lo, point.y);
    hi = Math.max(hi, point.y);
    if (o === head) {
      point.applyMatrix4(band);
      const r = Math.hypot(point.x, point.z);
      if (r > 0.435 && r < 0.478) assert(point.y > 0.034, 'chin touches collar');
    }
  }
  return [lo, hi];
}
const samples = [];
let maxStep = 0,
  leftEdge = Infinity,
  rightEdge = -Infinity,
  last;
for (let f = 0; f < yawnFilmFrames; f++) {
  const phase = morning(cat, c.jaw, f);
  if (f < yawnAt || f >= yawnAt + yawnFrames) closed();
  else {
    assert.equal(phase, 'Esneme');
    for (const o of parts) {
      const weights = o.morphTargetInfluences;
      assert(weights.every((x) => x >= 0 && x <= 1));
      assert(weights.reduce((a, b) => a + b, 0) <= 1.000001);
    }
    assert.equal(mouth.visible, jaw() > 0);
    assert.equal(tongue.visible, jaw() > 0.125);
    band.copy(mesh('Mint').matrixWorld).invert().multiply(head.matrixWorld);
    const [chin] = bounds(head);
    if (mouth.visible) {
      const [lo, hi] = bounds(mouth);
      assert(chin < lo && hi < -0.18);
      if (tongue.visible) {
        const [bottom, top] = bounds(tongue);
        assert(bottom >= lo - 1e-6 && top < hi);
      }
      if (f === yawnAt + 55) {
        assert(jaw() > 0.999 && hi - lo > 0.24 && chin < -0.48);
        assert(eyes.every((eye) => eye.morphTargetInfluences[2] === 1));
      }
    }
  }
  // Bound the entire tail, including its fur, in the moving film camera.
  const { camera } = dolly(f)(cat, 'rest', 1920, 1080);
  const a = camera.az * rad;
  for (const { p } of cat.joint.tail) {
    const x = (p.x - camera.x) * Math.cos(a) - (p.z - camera.z) * Math.sin(a);
    leftEdge = Math.min(leftEdge, ((x - 0.19) * 1080) / camera.height);
    rightEdge = Math.max(rightEdge, ((x + 0.19) * 1080) / camera.height);
  }
  if (last) {
    const step = Math.max(...cat.bones.map((b, i) => b.p.distanceTo(last[i])));
    if ([yawnAt, yawnAt + yawnFrames].includes(f)) assert(step < 0.004);
    maxStep = Math.max(step, maxStep);
  }
  last = cat.bones.map((b) => b.p.clone());
  samples.push(snapshot());
}
assert(leftEdge > -936 && rightEdge < 936, 'tail clipped ' + leftEdge);
assert(maxStep < 0.04);
for (let f = yawnFilmFrames; f >= 0; f--) {
  morning(cat, c.jaw, f);
  const ref = samples[f % yawnFilmFrames];
  assert(
    snapshot().every((x, i) => Math.abs(x - ref[i]) < 1e-8),
    'reverse seek ' + f,
  );
}

function step(dt) {
  c.tick(dt);
  c.pose(cat, ball);
}
for (const hz of [24, 60, 120])
  for (const reduced of [false, true]) {
    c.setMotion(reduced);
    c.reset();
    step(0);
    assert(c.yawn());
    assert(!c.roll() && !c.take() && !c.sleep() && !c.walk() && !c.yawn());
    assert(!c.pickUp() && !c.stroke() && !c.stretch() && !c.catchFlake() && !c.shake());
    let peak = 0,
      n = 0;
    while (c.mode === 'yawn' && n < hz * 3) {
      const prev = jaw();
      step(1 / hz);
      assert(Math.abs(jaw() - prev) < 3 / hz);
      peak = Math.max(peak, jaw());
      n++;
    }
    assert.equal(n, Math.ceil(hz * (reduced ? 2.6 : 2.1)));
    assert(Math.abs(peak - (reduced ? 0.85 : 1)) < 0.002);
    assert.equal(c.mode, 'awake');
    assert.equal(c.next, 'stroll');
    closed();
  }

c.setMotion(false);
c.reset();
assert(c.take() && !c.yawn());
c.reset();
assert(c.pickUp() && !c.yawn());
c.reset();
assert(c.yawn());
for (let i = 0; i < 170; i++) {
  if (i === 46 || i === 93) c.setMotion(!c.reduced);
  const prev = jaw();
  step(1 / 60);
  assert(Math.abs(jaw() - prev) < 0.055);
}
closed();
c.reset();
if (c.auto) c.toggleAuto();
for (let i = 0; i < 300; i++) step(1 / 60);
assert.equal(c.mode, 'awake');
c.toggleAuto();
assert(c.sleep());
for (let i = 0; i < 400; i++) c.tick(0.1);
assert.equal(c.mode, 'sleep', 'explicit sleep must not end on its own');
assert(!c.yawn() && c.sleep());
const sequence = [];
for (let i = 0; i < 15 * 60; i++) {
  step(1 / 60);
  if (c.mode !== 'awake' && c.mode !== sequence.at(-1)) sequence.push(c.mode);
}
assert.deepEqual(sequence, ['up', 'shake', 'yawn', 'stretch']);
c.reset();
c.setSnow(false);
for (let i = 0; i < 190; i++) step(1 / 60);
assert.equal(c.mode, 'yawn');
for (let i = 0; i < 34; i++) step(1 / 60);
assert(tongue.visible);
c.reset();
step(0);
closed();
console.log({ frames: samples.length, maxStep, leftEdge, rightEdge, reverse: true, sequence });
