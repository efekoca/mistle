import assert from 'node:assert/strict';
import { stockings, unfolded } from '../carry-fur.js';
import { curlFrames, curlPose } from '../curl-pose.js';
import { boxTime, boxTracks, cushion, desktopBox, flights, place } from '../desktop-box.js';
import { desktopWalk } from '../desktop-walk.js';
import { createKitten } from '../model.js';
import { foreLength, pose, tailCount, tailLength, upperLength } from '../motion.js';
import { snapshot } from '../pose-bridge.js';
import { over as clear, touching } from './box-walls.js';

const cat = createKitten();
const { head, legs, tail } = cat.joint;
const socks = stockings(cat);
const paws = legs.flatMap(({ paw, foot }) => [paw, foot]);
const ground = 0.1173;
const show = (id, u) => {
  const { path = [0, 0] } = desktopBox(cat, id, u);
  socks(legs.map(unfolded), true);
  cat.root.updateMatrixWorld(true);
  return path;
};

desktopWalk(cat, 'stand', 0);
const stand = snapshot(cat);
pose(cat, 0);
const seat = snapshot(cat);

// Every track starts where the one before it ended.
const same = (a, b, label) => {
  for (const [i, [p, q]] of a.bones.entries())
    assert(p.distanceTo(b.bones[i][0]) < 1e-3 && q.angleTo(b.bones[i][1]) < 0.02, label + ' ' + cat.bones[i].name);
};
const ends = Object.fromEntries(Object.keys(boxTracks).map((id) => [id, [0, 1].map((u) => (show(id, u), snapshot(cat)))]));
same(ends.peer[0], stand, 'stand to peer');
same(ends.hop[0], ends.peer[1], 'peer to hop');
same(ends.settle[0], ends.hop[1], 'hop to settle');
same(ends.settle[1], seat, 'settle to rest');
same(ends.hopOut[0], seat, 'rest to hopOut');
same(ends.hopOut[1], stand, 'hopOut to stand');

const [before, sitting, after] = [place.before, place.seat, place.after];
const from = { peer: before, hop: before, settle: sitting, hopOut: sitting };
// How high over the ground of the box she is: the cushion, or the air on the way there and back.
const lift = (id, [x, y]) => {
  if (id === 'peer') return 0;
  if (id === 'settle') return cushion;
  const share = x / ((id === 'hop' ? sitting : after)[0] - from[id][0]);
  return from[id][1] + y - (sitting[1] - cushion) * (id === 'hop' ? share : 1 - share);
};

// The most that a joint may move and turn in a second. Only the leaps are quick.
const pace = { peer: [3, 4.5], hop: [17.5, 36], settle: [1.2, 1.8], hopOut: [17.5, 36] };
// The desktop stretches the leaps to where the cat stands and to the room beside the box.
const stretch = { hop: [0.85, 1, 1.15], settle: [1], hopOut: [0.7, 0.85, 1] };
const spots = (id, [x, y]) => stretch[id].map((by) => {
  const across = id === 'hop' ? sitting[0] - by * (sitting[0] - before[0] - x) : from[id][0] + by * x;
  return [across, from[id][1] + y];
});
let poses = 0;
for (const [id, count] of Object.entries(boxTracks)) {
  const steps = count - 1, flight = flights[id];
  let last, over;
  for (let i = 0; i <= steps; i++) {
    const t = boxTime(id, i / steps), label = id + ' at ' + t.toFixed(3) + ' s';
    const path = show(id, i / steps);
    const flying = flight && t > flight.off && t < flight.touch;
    for (const { shoulder, elbow, wrist } of legs) {
      // The joins with the desktop's own poses blend two solved skeletons.
      const give = id === 'hop' ? 1e-6 : 0.04;
      assert(Math.abs(shoulder.p.distanceTo(elbow.p) - upperLength) < give, label + ' upper leg');
      assert(Math.abs(elbow.p.distanceTo(wrist.p) - foreLength) < give, label + ' foreleg');
    }
    for (let j = 1; j <= tailCount; j++)
      assert(Math.abs(tail[j].p.distanceTo(tail[j - 1].p) - tailLength / tailCount) < 1e-6, label + ' tail');
    for (const [j, { p }] of paws.entries()) {
      if (flying && t > flight.off + 0.03 && t < flight.touch - 0.03) assert(p.y > ground, label + ' paw ' + j + ' on the ground');
      if (!flying) assert(p.y > ground - 2e-3, label + ' paw ' + j + ' sank');
    }
    const now = snapshot(cat);
    if (last) {
      const step = t - boxTime(id, (i - 1) / steps);
      for (const [k, [p, q]] of now.bones.entries()) {
        const speed = p.distanceTo(last.bones[k][0]) / step, spin = q.angleTo(last.bones[k][1]) / step;
        assert(speed < pace[id][0] && spin < pace[id][1], [label, cat.bones[k].name, speed, spin].join(' '));
      }
    }
    last = now;
    for (const spot of id === 'peer' ? [] : spots(id, path)) {
      const { into, where } = touching(cat, [...spot, lift(id, path)]);
      assert(into < 0.8, [label, spot[0].toFixed(1), where, into.toFixed(2)].join(' '));
    }
    // The front of the box changes sides with her within one frame of the desktop.
    if (flight && Math.abs(t - flight.swap) < 0.034) {
      const room = Math.min(...spots(id, path).map((spot) => clear(cat, [...spot, 0])));
      assert(room > 12, [label, 'only', room.toFixed(1), 'over the rim'].join(' '));
      over = true;
    }
    poses++;
  }
  assert(!flight || over, id + ' over the rim');
}

// She also sits and sleeps clear of the walls.
const inside = (label) => {
  cat.root.updateMatrixWorld(true);
  const { into, where } = touching(cat, [...sitting, cushion]);
  assert(into < 0.8, [label, where, into.toFixed(2)].join(' '));
  poses++;
};
pose(cat, 0);
inside('rest');
for (let f = 0; f <= curlFrames; f += 6) {
  curlPose(cat, f, { nesting: true });
  inside('curl ' + f);
}
console.log(poses, 'poses at the box, joins and walls passed');
