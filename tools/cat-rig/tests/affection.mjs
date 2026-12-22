import assert from 'node:assert/strict';
import { Raycaster } from 'three';
import { affectionPose } from '../affection.js';
import { createKitten } from '../model.js';
import { fps, pose, tailCount, tailLength } from '../motion.js';
import { v, rad } from '../shape.js';

const cat = createKitten();
const { head, ribs, ears, bell, legs, tail } = cat.joint;
const right = v(Math.cos(-63 * rad), 0, -Math.sin(-63 * rad));
const forward = () => v(0, 0, 1).applyQuaternion(head.q);
const rest = { p: head.p.clone(), q: head.q.clone(), look: forward(), tip: tail.at(-1).p.clone() };
const earRest = ears[0].quaternion.clone();
const whisker = cat.whiskers[0][0];
const whiskerRest = whisker.quaternion.clone();
const sockets = ears.map((ear) => ear.position.clone());
const paws = legs.flatMap(({ paw, foot }) => [paw, foot]);
const plants = () => paws.map((p) => p.matrixWorld.clone());
const sitting = plants();
const band = bell.position.clone();
const vertex = v();
const mesh = (name) => cat.root.getObjectByName(name);

function snapshot() {
  return [
    ...cat.bones.flatMap((b) => b.matrixWorld.toArray()),
    ...cat.rig.boneMatrices,
    ...cat.gaze.flatMap((g) => g.toArray()),
    ...cat.eyes.flat().flatMap((e) => [...e.position, ...e.morphTargetInfluences]),
    ...cat.whiskers.flat().flatMap((w) => w.quaternion.toArray()),
    ...cat.mouth.morphTargetInfluences,
  ];
}

const initial = snapshot();
pose(cat, 232);
const sleeping = plants();
const chin = head.matrixWorld.clone();
const sleepRibs = ribs.p.y;
const asleep = snapshot();
affectionPose(cat);
assert.deepEqual(snapshot(), initial);
affectionPose(cat, { time: 8, aimX: 1, aimY: -1, asleep: true });
assert.deepEqual(snapshot(), asleep);
for (const options of [
  { time: 4.913, aimX: -0.5, aimY: 0.3 },
  { time: 2.51, aimY: 1, pet: 0.36, side: -0.72 },
  { time: 2.21, aimX: -1, aimY: 1 },
  { time: 6.75, pet: 1, side: 1 },
  { time: 0.67, pet: 1, side: 1, asleep: true },
]) {
  affectionPose(cat, options);
  const direct = snapshot();
  cat.seek(128.75);
  affectionPose(cat, options);
  assert.deepEqual(snapshot(), direct);
  affectionPose(cat, { ...options, reduced: true });
  const held = snapshot();
  checkPose(options);
  if (!options.asleep) assert(head.q.angleTo(rest.q) < 0.09);
  affectionPose(cat, { ...options, time: 123.456, reduced: true });
  assert.deepEqual(snapshot(), held);
}
affectionPose(cat, { time: 7.12, reduced: true });
assert.deepEqual(snapshot(), initial);

function checkPose({ asleep, pet }) {
  for (const b of cat.bones) assert(b.getWorldPosition(vertex).distanceTo(b.p) < 1e-8, b.name);
  for (const [i, p] of paws.entries()) {
    const plant = (asleep ? sleeping : sitting)[i];
    assert(
      p.matrixWorld.elements.every((x, j) => Math.abs(x - plant.elements[j]) < 1e-8),
      p.name,
    );
  }
  for (const [i, ear] of ears.entries()) {
    assert(ear.position.distanceTo(sockets[i]) < 1e-8, ear.name + ' pivot');
    assert(cat.gaze[i].length() < 0.072);
    for (const eye of cat.eyes[i]) {
      const [drowsy, shut] = eye.morphTargetInfluences;
      assert(drowsy >= 0 && shut >= 0 && drowsy + shut <= 1.000001);
      if (asleep || pet === 1) {
        assert.equal(shut, 1);
        assert.equal(cat.gaze[i].length(), 0);
      }
    }
  }
  const smile = cat.mouth.morphTargetInfluences[0];
  assert(smile >= 0 && smile <= 1);
  if (pet === 1) assert(smile > 0.9);
  for (let i = 1; i <= tailCount; i++) {
    assert(Math.abs(tail[i].p.distanceTo(tail[i - 1].p) - tailLength / tailCount) < 1e-8);
  }
  if (asleep) {
    assert(head.matrixWorld.elements.every((x, j) => Math.abs(x - chin.elements[j]) < 1e-8));
    assert(Math.abs(ribs.p.y - sleepRibs) < 0.015);
  } else assert(bell.position.distanceTo(band) < 1e-8);
}

// Measure the skinned pads, not just the bone targets.
function checkFloor() {
  for (const name of ['SleeveR', 'SleeveL', 'RearBootR', 'RearBootL', 'Plume', 'Coat']) {
    const obj = mesh(name);
    let low = Infinity;
    for (let j = 0; j < obj.geometry.attributes.position.count; j++) {
      obj.getVertexPosition(j, vertex).applyMatrix4(obj.matrixWorld);
      low = Math.min(low, vertex.y);
    }
    assert(low >= -1e-6, name + ' below floor');
    if (name !== 'Plume' && name !== 'Coat') assert(low < 1e-6, name + ' lifted');
  }
}

function checkChin() {
  const { x, z } = legs[0].paw.p;
  const up = new Raycaster(v(x, 0, z + 0.048), v(0, 1, 0));
  const down = new Raycaster(v(x, 0.43, z + 0.048), v(0, -1, 0));
  const sleeve = mesh('SleeveR');
  sleeve.computeBoundingSphere();
  const jaw = up.intersectObject(mesh('Ginger'), false)[0];
  const pad = down.intersectObject(sleeve, false)[0];
  const gap = jaw.point.y - pad.point.y;
  assert(gap >= -0.023 && gap <= 0.003, 'chin clearance ' + gap);
}

for (const side of [-1, 1]) {
  affectionPose(cat, { aimX: side, aimY: side });
  assert((forward().dot(right) - rest.look.dot(right)) * side > 0.15);
  assert((forward().y - rest.look.y) * side > 0.15);
  for (const g of cat.gaze) assert(g.x * side > 0 && g.y * side > 0);
  const turn = head.q.angleTo(rest.q);
  const gaze = cat.gaze[0].clone();
  affectionPose(cat);
  const origin = cat.gaze[0].clone();
  affectionPose(cat, { aimX: side / 2, aimY: side / 2 });
  assert(head.q.angleTo(rest.q) < 0.5 * turn);
  assert(cat.gaze[0].distanceTo(origin) > 0.5 * gaze.distanceTo(origin));
  for (const asleep of [false, true]) {
    for (const pet of [0, 0.25, 0.5, 0.75, 1]) {
      const options = { time: 0.62, side, aimX: -side, aimY: side, asleep, pet };
      affectionPose(cat, options);
      checkPose(options);
      checkFloor();
      if (asleep) {
        checkChin();
        if (pet) assert(ribs.p.y > sleepRibs);
      } else if (pet === 1) {
        assert((head.p.dot(right) - rest.p.dot(right)) * side > 0.06);
        assert(v(0, 1, 0).applyQuaternion(head.q).dot(right) * side > 0.09);
        assert(forward().y > rest.look.y);
      }
    }
  }
}

// Cross the staggered blinks, isolated ear flicks and tail cycle boundaries.
let closed = false,
  blinks = 0,
  maxCurl = 0,
  maxFlick = 0,
  maxFan = 0,
  minRibs = Infinity,
  maxRibs = -Infinity;
const last = rest.q.clone();
const tip = rest.tip.clone();
for (let frame = 0; frame <= 16 * fps; frame++) {
  const options = { time: frame / fps };
  affectionPose(cat, options);
  checkPose(options);
  assert(head.q.angleTo(last) < 0.01);
  assert(tail.at(-1).p.distanceTo(tip) < 0.012);
  last.copy(head.q);
  tip.copy(tail.at(-1).p);
  maxCurl = Math.max(maxCurl, tip.distanceTo(rest.tip));
  maxFlick = Math.max(maxFlick, earRest.angleTo(ears[0].quaternion));
  maxFan = Math.max(maxFan, whiskerRest.angleTo(whisker.quaternion));
  minRibs = Math.min(minRibs, ribs.p.y);
  maxRibs = Math.max(maxRibs, ribs.p.y);
  const shut = cat.eyes.every(([eye]) => eye.morphTargetInfluences[1] === 1);
  if (shut && !closed) blinks++;
  closed = shut;
  if (frame % fps === 0) checkFloor();
}
assert(blinks >= 2 && blinks <= 5);
assert(maxCurl > 0.05 && maxCurl < 0.28);
assert(maxFlick > 0.08 && maxFlick < 0.3);
assert(maxFan > 0.01 && maxFan < 0.08);
assert(maxRibs - minRibs > 0.02 && maxRibs - minRibs < 0.04);
console.log({ blinks, maxCurl, maxFlick, maxFan });
