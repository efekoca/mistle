import assert from 'node:assert/strict';
import { desktopTurn } from '../desktop-turn.js';
import { tracks } from '../desktop.js';
import { createKitten } from '../model.js';
import { tailCount, tailLength } from '../motion.js';
import { q, rad, v } from '../shape.js';

const cat = createKitten();
const { legs, hips, lumbar, ribs, chest, neck, head, ears, bell, tail } = cat.joint;
const ground = 0.1173;
const links = legs.flatMap(({ shoulder, elbow, wrist, paw, haunch, knee, hock, foot }) =>
  [[shoulder, elbow], [elbow, wrist], [wrist, paw], [haunch, knee], [knee, hock], [hock, foot]]);

// Put both halves back in the same physical frame, with the same paw first.
// A screen-space check alone misses a planted foot sliding in depth.
function capture(id, u) {
  const loads = [];
  const mirror = id.endsWith('Out');
  const yaw = desktopTurn(cat, id, u, loads);
  const rotation = q(0, -yaw * rad);
  const scale = v(mirror ? -1 : 1, 1, 1);
  const sideOrder = (pair) => mirror ? [pair[1], pair[0]] : pair;
  const world = (b) => b.p.clone().applyQuaternion(rotation).multiply(scale);
  const limbs = sideOrder(legs);
  const paws = limbs.flatMap(({ paw, foot }) => [world(paw), world(foot)]);
  const body = [hips, lumbar, ribs, chest, neck, head, bell, ...sideOrder(ears), ...tail];
  for (const { shoulder, elbow, wrist, haunch, knee, hock } of limbs) {
    body.push(shoulder, elbow, wrist, haunch, knee, hock);
  }
  return { paws, body: body.map(world), load: mirror ? loads.slice(2).concat(loads.slice(0, 2)) : loads };
}

for (const id of ['turn', 'sitTurn', 'front']) {
  const halves = id === 'front' ? 1 : 2;
  const n = (tracks[id] - 1) * 4;
  if (halves === 2) {
    const a = capture(id, 1);
    const b = capture(id + 'Out', 1);
    assert.deepEqual(a.load, b.load);
    for (const part of ['paws', 'body']) {
      a[part].forEach((p, j) => assert(p.distanceTo(b[part][j]) < 1e-6, [id, part, j, 'mirror seam']));
    }
  }
  let previous, lengths;
  const steps = [0, 0, 0, 0];
  for (let k = 0; k <= n * halves; k++) {
    const label = id + ' ' + k;
    const sample = k <= n ? capture(id, k / n) : capture(id + 'Out', 2 - k / n);
    const { paws, load } = sample;
    lengths ??= links.map(([a, b]) => a.p.distanceTo(b.p));
    for (const bone of cat.bones) {
      assert(bone.matrixWorld.elements.every(Number.isFinite), [label, bone.name]);
      assert(Math.abs(bone.q.length() - 1) < 1e-6, [label, bone.name, 'rotation']);
    }
    links.forEach(([a, b], j) => {
      assert(Math.abs(a.p.distanceTo(b.p) - lengths[j]) < 1e-6, [label, a.name, 'stretch']);
    });
    assert(neck.p.distanceTo(head.p) < 0.46, label + ' neck');
    for (let j = 1; j <= tailCount; j++) {
      assert(Math.abs(tail[j].p.distanceTo(tail[j - 1].p) - tailLength / tailCount) < 1e-6, label + ' tail');
      for (const leg of legs) assert(leg.hock.p.distanceTo(tail[j].p) > 0.33, label + ' hock');
    }
    assert.equal(load.length, 4);
    assert(load.filter(w => w > 0).length >= 2, label + ' support');
    for (const [i, p] of paws.entries()) {
      assert(load[i] >= 0 && load[i] <= 1 && p.y >= ground - 1e-6, [label, i, 'ground']);
      for (let j = 0; j < i; j++) assert(p.distanceTo(paws[j]) > 0.397, [label, i, j, 'overlap']);
      if (load[i] > 0) {
        assert(Math.abs(p.y - ground) < 1e-6, [label, i, 'floating']);
        if (previous?.load[i] > 0) assert(p.distanceTo(previous.paws[i]) < 1e-6, [label, i, 'slip']);
      }
      if (p.y > ground + 1e-5 && previous?.paws[i].y <= ground + 1e-5) steps[i]++;
    }
    previous = sample;
  }
  assert.deepEqual(steps, Array(4).fill(halves), id + ' missed stride');
  console.log(id, n * halves + 1, 'poses, steps per paw', steps.join('/'));
}
