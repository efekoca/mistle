import assert from 'node:assert/strict';
import { stockings, unfolded } from '../carry-fur.js';
import { desktopShy, shyTime, shyTracks } from '../desktop-shy.js';
import { desktopWalk } from '../desktop-walk.js';
import { createKitten } from '../model.js';
import { foreLength, pose, tailCount, tailLength, upperLength } from '../motion.js';
import { snapshot } from '../pose-bridge.js';
import { v } from '../shape.js';

const cat = createKitten();
const { legs, tail } = cat.joint;
const paws = legs.flatMap(({ paw, foot }) => [paw, foot]);
desktopWalk(cat, 'stand', 0);
const socks = stockings(cat);
const stand = snapshot(cat);
const planted = () => paws.map((b) => b.p.clone());
const down = planted();
pose(cat, 0);
const seat = snapshot(cat);
const off = planted();
desktopShy(cat, 1);
assert.deepEqual(snapshot(cat), stand);
desktopShy(cat, 0);
assert.deepEqual(snapshot(cat), seat);

const pt = v();
const subdivisions = process.argv.includes('--subframes') ? 4 : 1;
const steps = (shyTracks.shy - 1) * subdivisions;
let last = seat;
for (let i = 0; i <= steps; i++) {
  const ms = shyTime.end * i / steps;
  desktopShy(cat, i / steps);
  socks(legs.map(unfolded), true);
  cat.root.updateMatrixWorld(true);
  const label = 'shy at ' + ms + ' ms';
  for (const [k, b] of cat.bones.entries()) {
    const [p, q] = last.bones[k];
    assert(b.p.distanceTo(p) < 0.55 / subdivisions, label + ' jump ' + b.name);
    assert(b.q.angleTo(q) < 0.7 / subdivisions, label + ' twist ' + b.name);
  }
  last = snapshot(cat);
  // Only the joins blend two solved skeletons.
  const give = ms < 80 || ms > 2250 ? 0.011 : 1e-6;
  for (const { shoulder, elbow, wrist } of legs) {
    assert(Math.abs(shoulder.p.distanceTo(elbow.p) - upperLength) < give, label + ' upper leg');
    assert(Math.abs(elbow.p.distanceTo(wrist.p) - foreLength) < give, label + ' foreleg');
  }
  for (let j = 1; j <= tailCount; j++)
    assert(Math.abs(tail[j].p.distanceTo(tail[j - 1].p) - tailLength / tailCount) < 1e-6, label + ' tail');
  for (const [j, { p }] of paws.entries()) {
    const hind = j % 2;
    if (ms <= (hind ? shyTime.off : 70)) assert(p.distanceTo(off[j]) < 1e-6, label + ' slipped');
    if (ms >= (hind ? shyTime.down : 490)) assert(p.distanceTo(down[j]) < 1e-6, label + ' slid');
    if (ms > shyTime.off && ms < shyTime.down) assert(p.y > 0.1173, label + ' grounded');
  }
  cat.root.traverseVisible((mesh) => {
    if (!mesh.isMesh) return;
    let bottom = Infinity;
    for (let j = 0; j < mesh.geometry.attributes.position.count; j++) {
      mesh.getVertexPosition(j, pt).applyMatrix4(mesh.matrixWorld);
      bottom = Math.min(bottom, pt.y);
    }
    assert(bottom >= -1e-6, label + ' ' + mesh.name + ' sank to ' + bottom);
  });
}
console.log(steps + 1, 'poses in the backward hop, planted paws and joins passed');
