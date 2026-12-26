import assert from 'node:assert/strict';
import { stockings, unfolded } from '../carry-fur.js';
import { asleepAt, curlPose } from '../curl-pose.js';
import { cushion, place } from '../desktop-box.js';
import { at, burstTracks, desktopBurst, path } from '../desktop-burst.js';
import { desktopFlee } from '../desktop-flee.js';
import { desktopRouse, rouseTracks } from '../desktop-rouse.js';
import { createKitten } from '../model.js';
import { foreLength, tailCount, tailLength, upperLength } from '../motion.js';
import { snapshot } from '../pose-bridge.js';
import { over, touching } from './box-walls.js';

const cat = createKitten();
const { legs, tail } = cat.joint;
const paws = legs.flatMap(({ paw, foot }) => [paw, foot]);
const socks = stockings(cat);
const ground = 0.1173;
const now = () => {
  socks(legs.map(unfolded), true);
  cat.root.updateMatrixWorld(true);
  return snapshot(cat);
};
const show = (id, u) => {
  if (id === 'burst') desktopBurst(cat, u);
  else if (Object.hasOwn(rouseTracks, id)) desktopRouse(cat, id, u);
  else if (id === 'sleep') curlPose(cat, asleepAt, { nesting: true, restTime: 192 });
  else if (id === 'loaf') curlPose(cat, 110, { nesting: true, restTime: 192 });
  else desktopFlee(cat, id, u);
  return now();
};

// Out of its sleep and out of a loaf into the coil, out of that over the rim and on in the run.
for (const [a, end, b] of [['sleep', 0, 'jolt'], ['loaf', 0, 'perk'], ['jolt', 1, 'burst'], ['perk', 1, 'burst'], ['alarm', 1, 'burst'], ['burst', 1, 'dash']]) {
  const from = show(a, end), to = show(b, 0);
  for (const [i, [p, q]] of from.bones.entries())
    assert(p.distanceTo(to.bones[i][0]) < 0.01 && q.angleTo(to.bones[i][1]) < 0.02, [a, 'does not meet', b, cat.bones[i].name].join(' '));
}

const seat = [...place.seat, cushion];
const swap = 285;
// The most that a joint may move and turn in a second. The paws and the tail go fastest.
const pace = { jolt: [16.5, 40], perk: [15, 12], burst: [23.5, 60] };
const length = { jolt: 1, perk: 0.65, burst: at.end / 1000 };
let poses = 0;
for (const [id, count] of Object.entries({ ...rouseTracks, ...burstTracks })) {
  const steps = 2 * (count - 1);
  let last, room = Infinity;
  for (let i = 0; i <= steps; i++) {
    const ms = (1000 * length[id] * i) / steps, label = id + ' at ' + ms.toFixed(0) + ' ms';
    const shown = show(id, i / steps);
    for (const { shoulder, elbow, wrist } of legs) {
      assert(Math.abs(shoulder.p.distanceTo(elbow.p) - upperLength) < 0.04, label + ' upper leg');
      assert(Math.abs(elbow.p.distanceTo(wrist.p) - foreLength) < 0.04, label + ' foreleg');
    }
    for (let j = 1; j <= tailCount; j++)
      assert(Math.abs(tail[j].p.distanceTo(tail[j - 1].p) - tailLength / tailCount) < 0.01, label + ' tail');
    if (id !== 'burst' || ms < at.off || ms > at.touch)
      for (const [j, { p }] of paws.entries()) assert(p.y > ground - 2e-3, label + ' paw ' + j + ' sank');
    if (last)
      for (const [k, [p, q]] of shown.bones.entries()) {
        const s = length[id] / steps, speed = p.distanceTo(last.bones[k][0]) / s, spin = q.angleTo(last.bones[k][1]) / s;
        assert(speed < pace[id][0] && spin < pace[id][1], [label, cat.bones[k].name, speed.toFixed(1), spin.toFixed(1)].join(' '));
      }
    last = shown;
    const flown = id === 'burst' ? Math.max(0, Math.min(1, (ms - at.off) / (at.touch - at.off))) : 0;
    // The desktop stretches the run to where it leads.
    for (const by of id === 'burst' ? [0.72, 1, 1.3] : [1]) {
      const [x, y] = id === 'burst' ? path(ms) : [0, seat[1]];
      const spot = [seat[0] + by * x, y, y - (seat[1] - cushion) * (1 - flown)];
      const { into, where } = touching(cat, spot);
      assert(into < 1.3, [label, by, where, into.toFixed(2)].join(' '));
      // The front of the box changes sides with it within one frame of the desktop.
      if (id === 'burst' && Math.abs(ms - swap) < 34) room = Math.min(room, over(cat, [spot[0], y, 0]));
    }
    poses++;
  }
  if (id === 'burst') assert(room > 5, 'only ' + room.toFixed(1) + ' over the rim');
}
console.log(poses, 'poses on the way out of the box, joins and walls passed');
