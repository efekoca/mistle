import assert from 'node:assert/strict';
import { bound, desktopFlee, fleeTracks, from, reach, stroke } from '../desktop-flee.js';
import { createKitten } from '../model.js';
import { foreLength, tailCount, tailLength, upperLength } from '../motion.js';

const cat = createKitten();
const { legs, tail } = cat.joint;
const ground = 0.1173;
const paws = legs.flatMap(({ paw, foot }) => [paw, foot]);

// How far the root has moved along the ground or up the wall, in model units.
const way = {
  bolt: (u) => bound * (1 - from) * u,
  dash: (u) => bound * u,
  leap: (_, { travel }) => (18 / reach) * travel,
  climb: (_, { travel }) => stroke * travel,
};

function sample(id, u) {
  const shown = desktopFlee(cat, id, u);
  const travel = way[id]?.(u, shown) ?? 0;
  return {
    bones: cat.bones.map((b) => b.p.toArray()),
    paws: paws.map(({ p }) => [p.x, p.y, p.z + travel]),
  };
}

const gap = (a, b) => Math.max(...a.map((p, i) => Math.hypot(...p.map((n, k) => n - b[i][k]))));
let poses = 0;
for (const [id, count] of Object.entries(fleeTracks)) {
  const n = 4 * (count - 1);
  const holds = [0, 0, 0, 0];
  // Only the way into the coil blends two solved poses.
  const give = id.startsWith('alarm') ? 0.035 : 1e-6;
  let last;
  for (let i = 0; i <= n; i++) {
    const label = id + ' ' + i / 4;
    const now = sample(id, i / n);
    for (const b of cat.bones) assert(Number.isFinite(b.p.length() + b.q.length()), label);
    for (const { shoulder, elbow, wrist } of legs) {
      assert(Math.abs(shoulder.p.distanceTo(elbow.p) - upperLength) < give, label + ' upper leg');
      assert(Math.abs(wrist.p.distanceTo(elbow.p) - foreLength) < give, label + ' foreleg');
    }
    for (let j = 1; j < tail.length; j++)
      assert(Math.abs(tail[j].p.distanceTo(tail[j - 1].p) - tailLength / tailCount) < 1e-6, label + ' tail');
    for (const [k, p] of now.paws.entries()) {
      assert(p[1] > ground - 1e-6, [label, 'paw', k, 'sank', p[1]].join(' '));
      if (!last || p[1] > ground + 1e-6 || last.paws[k][1] > ground + 1e-6) continue;
      holds[k]++;
      if (way[id]) assert(Math.abs(p[2] - last.paws[k][2]) < 0.01, [label, 'paw', k, 'slid', p[2] - last.paws[k][2]].join(' '));
    }
    // A quarter of a frame lasts four milliseconds.
    if (last) assert(gap(now.bones, last.bones) < 0.2, [label, 'jumped', gap(now.bones, last.bones)].join(' '));
    last = now;
    poses++;
  }
  if (way[id]) assert(holds.slice(id === 'leap' ? 1 : 0).some((h) => h > 3), id + ' never touches down');
}

for (const s of ['alarm spin< bolt dash dash leap climb climb settle cling cling', 'alarmStand spinOut< bolt', 'alarmStand bolt']) {
  const chain = s.split(' ');
  for (let i = 1; i < chain.length; i++) {
    const [a, b] = [chain[i - 1], chain[i]].map((id) => id.replace('<', ''));
    const end = sample(a, chain[i - 1].endsWith('<') ? 0 : 1).bones;
    assert(gap(end, sample(b, 0).bones) < 0.01, [a, 'does not meet', b, gap(end, sample(b, 0).bones)].join(' '));
  }
}

// The picture is mirrored at the top of the hop, so that pose has to be its own reflection.
const top = sample('spin', 1);
assert(gap(top.bones, sample('spinOut', 1).bones) < 1e-6, 'the hop comes apart at the top');
for (let i = 0; i < 2; i++) assert(gap([top.paws[i]], [[-top.paws[i + 2][0], ...top.paws[i + 2].slice(1)]]) < 1e-6, 'crooked at the top');
for (const b of cat.joint.tail) assert(Math.abs(b.p.x) < 1e-6, 'the tail leans at the top');
console.log(poses, 'poses on the run, planted paws and joins passed');
