import assert from 'node:assert/strict';
import { desktopRub, rubTracks } from '../desktop-rub.js';
import { desktopWalk } from '../desktop-walk.js';
import { createKitten } from '../model.js';
import { snapshot } from '../pose-bridge.js';

const cat = createKitten();
const { head, legs } = cat.joint;
desktopWalk(cat, 'stand', 0);
const stand = snapshot(cat);
const paws = legs.flatMap(({ paw, foot }) => [paw, foot]);
const planted = paws.map(({ p }) => p.clone());
let last = stand;
for (let i = 0; i < rubTracks.rub; i++) {
  desktopRub(cat, i / (rubTracks.rub - 1));
  const now = snapshot(cat);
  if (i === 0 || i === rubTracks.rub - 1) assert.deepEqual(now, stand);
  for (const [j, { p }] of paws.entries()) {
    assert(p.distanceTo(planted[j]) < 1e-9 && p.y >= 0.1173 - 1e-9, 'paw ' + j + ' at ' + i);
  }
  for (const [j, [p, q]] of now.bones.entries()) {
    const bone = cat.bones[j];
    const speed = p.distanceTo(last.bones[j][0]) * 18 * 30;
    const spin = q.angleTo(last.bones[j][1]) * 30;
    const [move, turn] = bone === head ? [10, 1.22] : paws.includes(bone) ? [1e-8, 0.03] : [18, 1.55];
    assert(speed < move && spin < turn, [i, bone.name, speed, spin].join(' '));
  }
  last = now;
}
console.log(rubTracks.rub, 'poses at the snowman, joins and planted paws passed');
