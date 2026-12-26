import assert from 'node:assert/strict';
import { affectionPose } from '../affection.js';
import { asleepAt, curlPose } from '../curl-pose.js';
import { desktopPurr, inhale, lungs, purrTracks } from '../desktop-purr.js';
import { createKitten } from '../model.js';
import { tailCount, tailLength } from '../motion.js';
import { snapshot } from '../pose-bridge.js';

const cat = createKitten();
const { ribs, lumbar, head, ears, legs, tail } = cat.joint;
const paws = legs.flatMap(({ paw, foot }) => [paw, foot]);
const step = tailLength / tailCount;
const near = (a, b, label) => {
  for (const [i, [p, q]] of a.bones.entries())
    assert(p.distanceTo(b.bones[i][0]) < 1e-9 && q.angleTo(b.bones[i][1]) < 1e-6, label + ' ' + cat.bones[i].name);
};

/** Every pose of a track with what must not move in any of them. */
function* poses(id, fixed) {
  const count = purrTracks[id];
  let held;
  for (let i = 0; i < count; i++) {
    const u = i / (count - 1);
    desktopPurr(cat, id, u);
    held ??= fixed.map(({ p }) => p.clone());
    fixed.forEach(({ p }, j) => assert(p.distanceTo(held[j]) < 1e-9, [id, i, fixed[j].name].join(' ')));
    for (let j = 1; j <= tailCount; j++) assert(Math.abs(tail[j].p.distanceTo(tail[j - 1].p) - step) < 1e-7, id + ' tail');
    assert(cat.eyes.flat().every((e) => e.morphTargetInfluences[1] === 1), id + ' keeps its eyes shut');
    yield u;
  }
}

// In the seat both breaths begin and end with the pose that a stroke leads to.
affectionPose(cat, { pet: 1, side: -0.4 });
const petted = snapshot(cat);
let last = null, high = 0;
for (const u of poses('purr', [...paws, tail[0]])) {
  const now = snapshot(cat);
  if (Number.isInteger(2 * u)) near(now, petted, 'purr at ' + u);
  if (last) {
    const pace = now.bones.map(([p], i) => p.distanceTo(last.bones[i][0]) * 18 * 24);
    assert(Math.max(...pace) < 14, 'purr rushes at ' + u);
  }
  high = Math.max(high, ribs.p.y);
  last = now;
}
const seat = high - petted.bones[cat.bones.indexOf(ribs)][0].y;
assert(seat > 0.09 && seat < 0.13, 'purr breath ' + seat);

// Asleep a pose is how full the lungs are. Below 1 it is one of the plain breaths.
const plain = (phase) => curlPose(cat, asleepAt, { nesting: true, restTime: 192 * ((phase + 1 - 103 / 192) % 1) });
plain(0);
const empty = snapshot(cat);
plain(inhale);
const full = snapshot(cat);
const seen = [];
for (const u of poses('purrAsleep', [...paws, ...tail.slice(0, 1)])) {
  if (u === 0) near(snapshot(cat), empty, 'empty lungs');
  seen.push([lumbar.p.y, ribs.p.y, head.p.clone(), ears.map((e) => e.p.clone())]);
}
desktopPurr(cat, 'purrAsleep', 2 / 5.8);
near(snapshot(cat), full, 'a full plain breath');
seen.reduce((a, b) => {
  assert(b[0] > a[0] && b[1] > a[1], 'the body only rises');
  assert(b[2].distanceTo(a[2]) < 2e-3, 'the cheek stays on the paw');
  return b;
});
assert(seen.at(-1)[0] - seen[0][0] > 0.1, 'the belly rises');
assert(lungs(0) === 0 && Math.abs(lungs(inhale) - 1) < 1e-12 && Math.abs(lungs(1)) < 1e-12);
console.log('purr in the seat and asleep, joins, paws and eyes passed');
