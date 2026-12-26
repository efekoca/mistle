import assert from 'node:assert/strict';
import { affectionPose } from '../affection.js';
import { asleepAt, curlPose } from '../curl-pose.js';
import { breatheSeated } from '../desktop-idle.js';
import { desktopPurr, inhale, lungs, purrTracks } from '../desktop-purr.js';
import { createKitten } from '../model.js';
import { pose, tailCount, tailLength } from '../motion.js';
import { snapshot } from '../pose-bridge.js';

const cat = createKitten();
const { hips, lumbar, ribs, chest, neck, head, ears, legs, tail } = cat.joint;
const paws = legs.flatMap(({ paw, foot }) => [paw, foot]);
const same = (a, b, label) => {
  for (const [i, [p, q]] of a.bones.entries())
    assert(p.distanceTo(b.bones[i][0]) < 1e-9 && q.angleTo(b.bones[i][1]) < 1e-6, label + ' ' + cat.bones[i].name);
};

/** Every pose of a track with what must not move in any of them. */
function* poses(id, fixed) {
  const last = purrTracks[id] - 1;
  let held;
  for (let i = 0; i <= last; i++) {
    desktopPurr(cat, id, i / last);
    held ??= fixed.map(({ p }) => p.clone());
    fixed.forEach(({ p, name }, j) => assert(p.distanceTo(held[j]) < 1e-9, [id, i, name].join(' ')));
    for (let j = 1; j <= tailCount; j++)
      assert(Math.abs(tail[j].p.distanceTo(tail[j - 1].p) - tailLength / tailCount) < 1e-7, id + ' tail');
    assert(cat.eyes.flat().every((e) => e.morphTargetInfluences[1] === 1), id + ' keeps its eyes shut');
    // Only the trunk swells. What it carries keeps its size and its place.
    for (const b of cat.bones) {
      const size = b.matrixWorld.getMaxScaleOnAxis();
      assert([hips, lumbar, ribs, chest].includes(b) ? size >= 1 - 1e-9 && size < 1.05 : Math.abs(size - 1) < 1e-9, b.name + size);
      assert(b.getWorldPosition(b.p.clone()).distanceTo(b.p) < 1e-9, b.name);
    }
    yield i / last;
  }
}

/** How far each part of the trunk rises in points, and how many it moves in a second. */
function motion(seconds, draw, frames = 72) {
  return Object.entries({ lumbar, ribs, chest, head }).map(([name, { p }]) => {
    const path = Array.from({ length: frames + 1 }, (_, i) => (draw(i / frames), p.clone().multiplyScalar(18)));
    const heights = path.map((at) => at.y);
    const steps = path.slice(1).map((at, i) => at.distanceTo(path[i]));
    return { name, rise: Math.max(...heights) - Math.min(...heights), pace: (Math.max(...steps) * frames) / seconds };
  });
}

// In the seat both breaths begin and end with the pose that a stroke leads to.
affectionPose(cat, { pet: 1, side: -0.4 });
const petted = snapshot(cat);
for (const u of poses('purr', [...paws, tail[0]])) if (Number.isInteger(2 * u)) same(snapshot(cat), petted, 'purr at ' + u);

// Asleep it begins and ends as empty as a plain breath.
curlPose(cat, asleepAt, { nesting: true, restTime: 281 });
const empty = snapshot(cat);
for (const u of poses('purrAsleep', [...paws, ...tail, neck, head, ...ears])) if (Number.isInteger(u)) same(snapshot(cat), empty, 'asleep at ' + u);

// A purr takes its breaths twice as fast as a cat at rest does, 1.53 s each, but none of them is deeper.
const rest = {
  purr: (u) => (pose(cat, 0), breatheSeated(cat, u)),
  purrAsleep: (u) => curlPose(cat, asleepAt, { nesting: true, restTime: 192 * (1 + u) }),
};
for (const [id, breathe] of Object.entries(rest)) {
  const plain = motion(3.2, breathe);
  const purr = motion(id === 'purr' ? 3.06 : 1.53, (u) => desktopPurr(cat, id, u));
  for (const [i, { name, rise, pace }] of purr.entries())
    assert(Math.abs(rise - plain[i].rise) < 0.01 && pace < 2.2, [id, name, rise, plain[i].rise, pace].join(' '));
}
assert(lungs(0) === 0 && Math.abs(lungs(inhale) - 1) < 1e-12 && Math.abs(lungs(1)) < 1e-12);
console.log('purr in the seat and asleep, joins, paws, eyes, size and pace passed');
