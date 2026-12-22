import assert from 'node:assert/strict';
import { createKitten } from '../model.js';
import { foreLength, fps, pose, tailCount, tailLength, upperLength } from '../motion.js';
import { q, rad, v } from '../shape.js';
import { yawnFrames, yawnPose } from '../yawn-pose.js';

assert.equal(yawnFrames, 126);
assert.equal(yawnFrames / fps, 2.1);
const samples = process.argv.includes('--subframes') ? 4 : 2;
const cat = createKitten();
const { hips, legs, head, ears, chest, bell, tail } = cat.joint;
const mesh = (name) => cat.root.getObjectByName(name);
const forward = () => v(0, 0, 1).applyQuaternion(head.q);
const look = forward();
const seat = head.p.clone();
const chestY = chest.p.y;
const anchor = bell.position.clone();
const hang = bell.q.clone();
const tip = tail.at(-1).p.clone();
const sockets = ears.map((ear) => ear.position.clone());
const upright = ears.map((ear) => ear.quaternion.clone());
const whisker = cat.whiskers[0][0];
const fan = whisker.quaternion.clone();
const smile = cat.mouth.morphTargetInfluences[0];
const planted = [hips, ...legs.flatMap(({ paw, foot }) => [paw, foot]), ...tail.slice(0, 6)];
const rest = planted.map((b) => b.matrixWorld.clone());

function snapshot() {
  return [
    ...cat.bones.map((b) => b.matrixWorld.toArray()),
    ...cat.rig.boneMatrices,
    ...cat.gaze.map((g) => g.toArray()),
    ...cat.whiskers.flat().map((w) => w.quaternion.toArray()),
    ...[cat.mouth, ...cat.eyes.flat()].map((eye) => [...eye.position, ...eye.morphTargetInfluences]),
  ];
}

const seated = snapshot();
for (const calm of [0, 0.375, 1]) {
  for (const f of [-1.25, 0, 13.2, 37.125, 55.2, 95.75, 108.25, yawnFrames, yawnFrames + 8]) {
    const jaw = yawnPose(cat, f, calm);
    const direct = snapshot();
    if (f <= 0 || f >= yawnFrames) {
      assert.equal(jaw, 0);
      assert.deepEqual(direct, seated);
    }
    pose(cat, 232);
    assert.equal(yawnPose(cat, f, calm), jaw);
    assert.deepEqual(snapshot(), direct, 'seek at ' + f);
  }
}

// Check the actual skinned soles, including the toes on the shared sleeves.
// Measure the chin against the exposed band in the collar's moving frame.
const surfaces = ['SleeveR', 'SleeveL', 'RearBootR', 'RearBootL', 'Plume', 'Coat', 'Bib', 'Ginger'].map(mesh);
const pendant = mesh('BellBody');
const rim = mesh('BellRim').geometry.parameters;
const center = v();
const p = v();
let minBellGap = Infinity;
function checkSurfaces(f) {
  pendant.getWorldPosition(center);
  const band = mesh('Mint').matrixWorld.clone().invert();
  for (const obj of surfaces) {
    const pos = obj.geometry.attributes.position;
    const boot = obj.name.startsWith('RearBoot');
    const sleeve = obj.name.startsWith('Sleeve');
    let low = Infinity;
    let pad = Infinity;
    let distance = Infinity;
    for (let i = 0; i < pos.count; i++) {
      obj.getVertexPosition(i, p).applyMatrix4(obj.matrixWorld);
      low = Math.min(low, p.y);
      if (boot || (sleeve && pos.getZ(i) >= upperLength + foreLength)) pad = Math.min(pad, p.y);
      distance = Math.min(distance, p.distanceToSquared(center));
      if (obj.name === 'Ginger') {
        assert(p.distanceToSquared(bell.p) > 0.063 ** 2, 'chin touches bail at ' + f);
        p.applyMatrix4(band);
        const r2 = p.x ** 2 + p.z ** 2;
        if (r2 > 0.435 ** 2 && r2 < 0.478 ** 2) assert(p.y > 0.034, 'cheek over band at ' + f);
      }
    }
    assert(low >= -1e-6, obj.name + ' below ground at ' + f);
    if (sleeve || boot) assert(pad < 1e-6, obj.name + ' lifted at ' + f);
    minBellGap = Math.min(minBellGap, Math.sqrt(distance) - rim.radius - rim.tube);
    assert(minBellGap > 0, 'bell touches ' + obj.name + ' at ' + f);
  }
}

const peak = 0.92 * fps;
assert.equal(yawnPose(cat, peak), 1);
const calmJaw = yawnPose(cat, peak, 1);
assert(calmJaw > 0.7 && calmJaw < 1);
assert.equal(yawnPose(cat, 0.24 * fps), 0);
assert.equal(yawnPose(cat, 1.77 * fps), 0);
let maxStep = 0;
let maxTurn = 0;
let maxJawStep = 0;
let maxLidStep = 0;
for (const calm of [0, 0.5, 1]) {
  pose(cat, 0);
  const last = cat.bones.map((b) => ({ p: b.p.clone(), q: b.q.clone(), velocity: v(), spin: q() }));
  const lids = cat.eyes.map(([eye]) => [...eye.morphTargetInfluences]);
  let jaw = 0;
  let velocity = 0;
  let curl = 0;
  let swing = 0;
  let curlFrame = 0;
  let swingFrame = 0;
  for (let tick = 0; tick <= yawnFrames * samples; tick++) {
    const f = tick / samples;
    const aperture = yawnPose(cat, f, calm);
    assert(typeof aperture === 'number' && aperture >= 0 && aperture <= 1);
    if (f <= 0.24 * fps || f >= 1.77 * fps) assert.equal(aperture, 0);
    else assert(aperture > 0);
    const change = (aperture - jaw) * samples;
    if (f <= peak) assert(change >= 0);
    if (f - 1 / samples >= peak) assert(change <= 0);
    assert(Math.abs(change - velocity) * samples < 0.009, 'jaw acceleration at ' + f);
    maxJawStep = Math.max(maxJawStep, Math.abs(change));
    jaw = aperture;
    velocity = change;

    for (const [i, b] of cat.bones.entries()) {
      const prev = last[i];
      assert(b.getWorldPosition(p).distanceTo(b.p) < 1e-8, b.name + ' sync at ' + f);
      assert(Math.abs(b.q.length() - 1) < 1e-8);
      const speed = p.subVectors(b.p, prev.p).multiplyScalar(samples);
      const spin = b.q.clone().multiply(prev.q.clone().invert());
      maxStep = Math.max(maxStep, speed.length());
      maxTurn = Math.max(maxTurn, b.q.angleTo(prev.q) * samples);
      assert(speed.distanceTo(prev.velocity) * samples < 0.003, b.name + ' acceleration at ' + f);
      assert(spin.angleTo(prev.spin) * samples ** 2 < 0.005, b.name + ' angular acceleration at ' + f);
      prev.velocity.copy(speed);
      prev.spin.copy(spin);
      prev.p.copy(b.p);
      prev.q.copy(b.q);
    }
    for (const [i, b] of planted.entries()) {
      assert(
        b.matrixWorld.elements.every((x, j) => Math.abs(x - rest[i].elements[j]) < 1e-8),
        b.name,
      );
    }
    for (let i = 1; i <= tailCount; i++) {
      assert(Math.abs(tail[i].p.distanceTo(tail[i - 1].p) - tailLength / tailCount) < 1e-8);
    }
    assert(bell.position.distanceTo(anchor) < 1e-8);
    if (hang.angleTo(bell.q) > swing) {
      swing = hang.angleTo(bell.q);
      swingFrame = f;
    }
    if (tip.distanceTo(tail.at(-1).p) > curl) {
      curl = tip.distanceTo(tail.at(-1).p);
      curlFrame = f;
    }
    for (const [i, ear] of ears.entries()) {
      assert(ear.position.distanceTo(sockets[i]) < 1e-8);
      assert(cat.gaze[i].length() < 0.04);
      for (const eye of cat.eyes[i]) {
        const [half, shut] = eye.morphTargetInfluences;
        assert(half >= 0 && shut >= 0 && half + shut <= 1.000001);
        const delta = Math.max(Math.abs(half - lids[i][0]), Math.abs(shut - lids[i][1]));
        maxLidStep = Math.max(maxLidStep, delta * samples);
        if (f === 13) assert(half > 0.5 && shut === 0);
        if (f >= 40 && f <= 103) assert(shut === 1 && cat.gaze[i].length() === 0);
        if (f === 107) assert(shut > 0.9);
      }
      lids[i] = [...cat.eyes[i][0].morphTargetInfluences];
    }
    if (f <= 1.77 * fps) assert.equal(cat.mouth.morphTargetInfluences[0], smile);
    if (f === 112) assert(cat.mouth.morphTargetInfluences[0] > smile);
    if (f === 13) assert(head.p.y < seat.y && forward().y < look.y);
    if (f === 55) {
      const dir = forward();
      const lift = (Math.asin(dir.y) - Math.asin(look.y)) / rad;
      assert(Math.abs(lift - (12 - 5 * calm)) < 0.2);
      assert(Math.atan2(dir.x, dir.z) < Math.atan2(look.x, look.z) - 3 * rad);
      assert(head.p.y > seat.y && head.p.z < seat.z && chest.p.y > chestY);
      assert(whisker.quaternion.angleTo(fan) > 0.03);
      for (const [i, ear] of ears.entries()) {
        const fold = upright[i].angleTo(ear.quaternion);
        assert(fold > 0.14 && fold < 0.32);
      }
    }
    if (tick % samples === 0) checkSurfaces(f);
  }
  if (calm === 0) {
    assert(swing > 0.06 && swing < 0.13 && curl > 0.06 && curl < 0.1);
    assert(peak < swingFrame && swingFrame < curlFrame && curlFrame < 78);
  }
  if (calm === 1) assert(swing < 1e-7 && curl < 0.04);
}

// Change the preference in place, including during the closing nod.
for (const f of [13.2, peak, 98.375, 109.75]) {
  let jaw = yawnPose(cat, f);
  let previous = snapshot().flat();
  for (let i = 1; i <= 50; i++) {
    const next = yawnPose(cat, f, i / 50);
    const current = snapshot().flat();
    assert(Math.abs(next - jaw) < 0.005);
    assert(
      current.every((x, j) => Math.abs(x - previous[j]) < 0.01),
      'calm jump at ' + f,
    );
    previous = current;
    jaw = next;
  }
}
assert(maxStep < 0.011 && maxTurn < 0.032 && maxJawStep < 0.05 && maxLidStep < 0.22);
console.log({ yawnFrames, samples, maxStep, maxTurn, maxJawStep, maxLidStep, minBellGap });
