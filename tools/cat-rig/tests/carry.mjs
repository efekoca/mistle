import assert from 'node:assert/strict';
import { createKitten } from '../model.js';
import { createSnowball } from '../play.js';
import { carryView } from '../carry-player.js';
import { actor, carryFrames, direct, rehearsal } from '../carry-film.js';
import { Tracks } from '../garden-scene.js';
import { hitTest } from '../gesture.js';
import { liftHeight } from '../carry.js';
import { v, rad } from '../shape.js';

const cat = createKitten(),
  ball = createSnowball(),
  c = actor(cat);
const { head, hips, legs } = cat.joint;
const feet = legs.flatMap(({ paw, foot }) => [paw, foot]);
const cuffs = legs.map(({ hock, suffix }) => hock.getObjectByName('Cuff' + suffix));
const render = () => c.pose(cat, ball);
const tick = (dt) => {
  c.tick(dt);
  render();
};
const close = (a, b, tol = 1e-7) => assert(Math.abs(a - b) < tol, a + ' != ' + b);
const snapshot = () => [
  ...cat.bones.flatMap((b) => b.matrixWorld.toArray()),
  ...cat.gaze.flatMap((g) => g.toArray()),
  ...cat.eyes.flat().flatMap((eye) => eye.morphTargetInfluences),
  ...ball.position.toArray(),
  ball.children[0].rotation.x,
];
const point = v();
let minY = Infinity,
  peak = 0,
  blink = false;
const floor = () => {
  for (const mesh of cuffs) {
    if (!mesh.visible) continue;
    const position = mesh.geometry.attributes.position;
    for (let i = 0; i < position.count; i++) {
      point.fromBufferAttribute(position, i).applyMatrix4(mesh.matrixWorld);
      minY = Math.min(minY, point.y);
      assert(point.y >= -1e-6, 'cuff below snow');
    }
  }
};
let seam;
const forward = [];
for (let i = 0; i <= carryFrames; i++) {
  const f = i % carryFrames;
  direct(c, f);
  render();
  floor();
  if (i < carryFrames) forward.push(snapshot());
  close(ball.position.z + c.offset, 2.98);
  if (c.mode === 'carry' && cat.eyes[0][0].morphTargetInfluences[1] > 0.95) blink = true;
  for (const bone of cat.bones) {
    const pos = bone.p.clone();
    pos.z += c.offset;
    if (bone.previous) peak = Math.max(peak, bone.previous.distanceTo(pos));
    bone.previous = pos;
  }
  if (f === 0) {
    const snap = snapshot();
    if (seam) snap.forEach((n, j) => close(n, seam[j]));
    seam = snap;
  }
}
assert(peak < 0.075 && blink && Number.isFinite(minY));
const seek = rehearsal(cat, c.stockings);
for (let f = carryFrames - 1; f >= 0; f--) {
  seek(f).pose(cat, ball);
  snapshot().forEach((n, j) => close(n, forward[f][j]));
}

// A single finger can lift from the body even at desktop scale, without
// taking a stroke on the head or a tap on the snowball away from the user.
function view(w, h, wide, offset = c.offset) {
  const { camera, base, ch } = carryView(offset, cat, 'play', w, h, wide, 1, -63);
  const scale = ch / camera.height;
  const ca = Math.cos(camera.az * rad),
    sa = Math.sin(camera.az * rad),
    el = camera.el * rad;
  const project = (p) => {
    const x = p.x - camera.x,
      z = p.z - camera.z;
    return {
      x: w / 2 + scale * (ca * x - sa * z),
      y: base + scale * (Math.sin(el) * (sa * x + ca * z) - p.y * Math.cos(el)),
    };
  };
  return { scale, project };
}
let paths = 0;
for (const hz of [24, 60, 120])
  for (const reduced of [true, false])
    for (const z of [-12, 12]) {
      c.reset();
      c.setMotion(reduced);
      c.enabled = false;
      tick(0);
      const step = 1 / hz,
        originalZ = c.ball.z,
        originalSpin = ball.children[0].rotation.x;
      const camera = view(390, 680, false);
      const origin = camera.project(c.ball);
      for (const [w, h, wide] of [
        [1280, 710, true],
        [320, 400, false],
        [1280, 710, false],
      ]) {
        const v = view(w, h, wide);
        const pad = Math.max(8, 16 - 0.29 * v.scale);
        assert.equal(hitTest(v, v.project(hips.p), c, pad), 'body');
        assert.equal(hitTest(v, v.project(head.p), c, pad), 'pet');
        assert.equal(hitTest(v, v.project(c.ball), c, pad), 'ball');
      }
      assert(c.pickUp());
      assert(
        !c.take() &&
          !c.roll() &&
          !c.stroke() &&
          !c.stretch() &&
          !c.walk() &&
          !c.sleep() &&
          !c.catchFlake() &&
          !c.shake() &&
          !c.pickUp(),
      );
      c.guide(z, 4);
      for (let i = 0; i < 2 * hz; i++) {
        tick(step);
        assert(c.lift.height <= liftHeight && Math.abs(c.lift.swing) <= (reduced ? 4 * rad : 0.2) + 1e-8);
        if (i < hz / 2) assert(c.lift.swing * z >= -1e-5 || !reduced);
        close(c.ball.z + c.offset, originalZ);
        close(ball.children[0].rotation.x, originalSpin);
        const projected = view(390, 680, false).project(c.ball);
        close(projected.x, origin.x);
        close(projected.y, origin.y);
        assert(c.ball.z >= 2.18 - 1e-7);
      }
      close(c.offset, z > 0 ? 0.78 : -1.5);
      close(c.lift.height, liftHeight);
      assert(cuffs.every((mesh) => mesh.visible));
      const held = c.offset;
      assert(c.lower());
      assert(!c.lower() && !c.pickUp() && !c.catchFlake());
      let previous = liftHeight,
        contacted = false;
      for (let i = 0; i < 2 * hz; i++) {
        tick(step);
        close(c.offset, held);
        const height = c.lift?.height ?? 0;
        assert(height <= previous);
        previous = height;
        if (c.lift && !height) {
          contacted = true;
          feet.forEach((p) => close(p.p.y, 0.1173));
        }
      }
      assert(contacted && c.ballReady);
      assert(cuffs.every((mesh) => !mesh.visible));
      assert(c.take());
      c.drag(c.ball.z, 0.29);
      close(c.ball.z + held, originalZ);
      c.drag(10, 0.29);
      const start = c.ball.clone();
      assert(c.release({ tap: true }));
      close(c.path.at(0).point.distanceTo(start), 0);
      let last = 0;
      for (let i = 0; i < 20 * hz && c.path; i++) {
        c.tick(step);
        assert(c.frame >= last || reduced || !c.path);
        last = c.frame;
        assert(c.ball.z + held <= 4.19 + 1e-6);
      }
      assert(c.ballReady);
      paths++;
    }

c.reset();
c.enabled = false;
c.setMotion(false);
tick(0);
assert(c.pickUp());
c.guide(-0.89, 1);
assert(c.lower());
for (let f = 0; f < 122; f++) tick(1 / 60);
assert(c.offset < -0.8 && c.ballReady);
const before = c.offset;
assert(c.pickUp());
c.guide(0.71, 1);
c.lower(true);
for (let i = 0; i < 60; i++) tick(1 / 60);
close(c.offset, before);
assert(c.ballReady);
assert(c.pickUp());
for (let i = 0; i < 70; i++) tick(1 / 60);
c.lower();
let lastHeight = c.lift.height;
for (let f = 0; f < 120; f++) {
  if (f === 8 || f === 19) c.setMotion(!c.reduced);
  tick(1 / 60);
  const h = c.lift?.height ?? 0;
  assert(h <= lastHeight);
  lastHeight = h;
}
assert(c.ballReady && c.walk());
const tracks = new Tracks();
for (let f = 0; f < 1200 && c.mode === 'stroll'; f++) {
  tick(1 / 60);
  tracks.sample(c);
}
assert(c.ballReady && tracks.steps.length);
const print = tracks.steps.at(-1);
const onScreen = () => view(1200, 800, false).project(v(print.x, 0, print.z - tracks.offset));
const saved = onScreen();
assert(c.pickUp());
c.guide(0.51, 1);
for (let i = 0; i < 48; i++) {
  tick(1 / 60);
  tracks.sample(c);
  close(onScreen().x, saved.x);
  close(onScreen().y, saved.y);
}
c.lower();
for (let f = 0; f < 90; f++) tick(1 / 60);
assert(c.catchFlake() && !c.pickUp());
console.log({
  carryFrames,
  peak,
  minY,
  paths,
  prints: tracks.steps.length,
  blink,
  seam: true,
  reverse: true,
});
