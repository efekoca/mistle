import assert from 'node:assert/strict';
import { bound, desktopFlee, fleeTracks, from, reach, stroke } from '../desktop-flee.js';
import { desktopWalk } from '../desktop-walk.js';
import { desktopWall, wallTracks } from '../desktop-wall.js';
import { createKitten } from '../model.js';
import { foreLength, tailCount, tailLength, upperLength } from '../motion.js';

const cat = createKitten();
const { legs, tail } = cat.joint;
const ground = 0.1173;
const paws = legs.flatMap(({ paw, foot }) => [paw, foot]);

// How far the root has moved along the ground or up the wall, in model units.
const still = () => 0;
const slipped = (_, { travel }) => -stroke * travel;
const way = {
  bolt: (u) => bound * (1 - from) * u,
  dash: (u) => bound * u,
  leap: (_, { travel }) => (18 / reach) * travel,
  climb: (_, { travel }) => stroke * travel,
  settleOut: still, settleIn: still, alight: still, alightOut: still,
  clingOut: slipped, clingIn: slipped, passIn: slipped, passOut: slipped,
};

function sample(id, u) {
  const shown = (Object.hasOwn(fleeTracks, id) ? desktopFlee : desktopWall)(cat, id, u);
  const travel = way[id]?.(u, shown) ?? 0;
  return {
    bones: cat.bones.map((b) => b.p.toArray()),
    paws: paws.map(({ p }) => [p.x, p.y, p.z + travel]),
  };
}

const gap = (a, b) => Math.max(...a.map((p, i) => Math.hypot(...p.map((n, k) => n - b[i][k]))));
let poses = 0;
for (const [id, count] of Object.entries({ ...fleeTracks, ...wallTracks })) {
  const n = 4 * (count - 1);
  const holds = [0, 0, 0, 0];
  // Only the ways into the coil and out of the landing blend two solved poses.
  const give = id.startsWith('alarm') || id === 'alightOut' ? 0.035 : 1e-6;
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
      if (!way[id]) continue;
      // Claws can give way on the wall, but only downwards.
      const slid = p[2] - last.paws[k][2];
      assert(slid < 0.01 && slid > (way[id] === slipped ? -0.04 : -0.01), [label, 'paw', k, 'slid', slid].join(' '));
    }
    // A quarter of a frame lasts four milliseconds.
    if (last) assert(gap(now.bones, last.bones) < 0.2, [label, 'jumped', gap(now.bones, last.bones)].join(' '));
    last = now;
    poses++;
  }
  if (way[id]) assert(holds.slice(id === 'leap' ? 1 : 0).some((h) => h > 3), id + ' never touches down');
}

for (const s of [
  'alarm spin< bolt dash dash leap climb climb settleOut clingOut clingOut passIn slideIn alight', 'alarmStand spinOut< bolt', 'alarmStand bolt',
  'climb settleIn clingIn clingIn passOut slideOut alight', 'settleOut passIn', 'settleIn passOut', 'clingOut slideOut', 'clingIn slideIn',
]) {
  const chain = s.split(' ');
  for (let i = 1; i < chain.length; i++) {
    const [a, b] = [chain[i - 1], chain[i]].map((id) => id.replace('<', ''));
    const end = sample(a, chain[i - 1].endsWith('<') ? 0 : 1).bones;
    assert(gap(end, sample(b, 0).bones) < 0.01, [a, 'does not meet', b, gap(end, sample(b, 0).bones)].join(' '));
  }
}

// Once the plow is out of sight she lets go, and joins the whole slide halfway down.
for (const [early, pass, frame, slide] of [
  ['slideIn45', 'passIn', 38, 'slideIn'], ['slideIn62', 'passIn', 52, 'slideIn'], ['slideIn79', 'passIn', 66, 'slideIn'],
  ['slideOut86', 'passOut', 72, 'slideOut'],
]) {
  assert(gap(sample(pass, frame / (wallTracks[pass] - 1)).bones, sample(early, 0).bones) < 1e-6, early + ' starts elsewhere');
  assert(gap(sample(early, 1).bones, sample(slide, 0.5).bones) < 1e-6, early + ' does not meet ' + slide);
}

// The picture is mirrored at the top of the hop, so that pose has to be its own reflection.
const top = sample('spin', 1);
assert(gap(top.bones, sample('spinOut', 1).bones) < 1e-6, 'the hop comes apart at the top');
for (let i = 0; i < 2; i++) assert(gap([top.paws[i]], [[-top.paws[i + 2][0], ...top.paws[i + 2].slice(1)]]) < 1e-6, 'crooked at the top');
for (const b of cat.joint.tail) assert(Math.abs(b.p.x) < 1e-6, 'the tail leans at the top');

// And off the wall she faces the viewer halfway through the turn.
const mirrored = ([x, ...rest]) => [-x, ...rest];
const before = sample('alight', 1), nose = cat.joint.head.q.toArray();
const after = sample('alightOut', 0);
for (let i = 0; i < 2; i++) assert(gap([before.paws[i]], [mirrored(after.paws[i + 2])]) < 1e-6, 'the jump comes apart at the turn');
const [x, y, z, w] = cat.joint.head.q.toArray();
assert(Math.abs(nose[0] * x - nose[1] * y - nose[2] * z + nose[3] * w) > 1 - 1e-6, 'the head jumps at the turn');
const landed = sample('alightOut', 1).bones;
desktopWalk(cat, 'stand', 0);
assert(gap(landed, cat.bones.map((b) => b.p.toArray())) < 0.01, 'she does not land on her feet');
console.log(poses, 'poses on the run, planted paws and joins passed');
