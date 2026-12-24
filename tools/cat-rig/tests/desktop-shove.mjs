import assert from 'node:assert/strict';
import { desktopShove, shoveTime, shoveTracks, strain } from '../desktop-shove.js';
import { createKitten } from '../model.js';
import { foreLength, pose, tailCount, tailLength, upperLength } from '../motion.js';

const cat = createKitten();
const { legs, tail } = cat.joint;
const ground = 0.1173;
const forepaws = legs.map((l) => l.paw);
const feet = legs.map((l) => l.foot);
const points = () => cat.bones.map((b) => b.p.toArray());
const gap = (a, b) => Math.max(...a.map((p, i) => Math.hypot(...p.map((n, k) => n - b[i][k]))));

pose(cat, 0);
const rest = points();
const planted = feet.map((f) => f.p.clone());

const { end, touch, down } = shoveTime;
let poses = 0;
for (const [id, count] of Object.entries(shoveTracks)) {
  const n = 4 * (count - 1);
  const reach = [];
  let last;
  for (let i = 0; i <= n; i++) {
    const ms = (i / n) * end;
    const label = [id, Math.round(ms), 'ms'].join(' ');
    desktopShove(cat, id, i / n);
    for (const b of cat.bones) assert(Number.isFinite(b.p.length() + b.q.length()), label);
    for (const { shoulder, elbow, wrist } of legs) {
      // Out of the pose she sits in and back into it, two solved poses blend.
      const give = ms < 260 || ms > 5000 ? 0.035 : 1e-6;
      assert(Math.abs(shoulder.p.distanceTo(elbow.p) - upperLength) < give, label + ' upper leg');
      assert(Math.abs(wrist.p.distanceTo(elbow.p) - foreLength) < give, label + ' foreleg');
    }
    for (let j = 1; j < tail.length; j++) {
      assert(Math.abs(tail[j].p.distanceTo(tail[j - 1].p) - tailLength / tailCount) < 1e-6, label + ' tail');
      assert(tail[j].p.y > ground - 1e-6, label + ' tail sank');
    }
    for (const { p } of [...forepaws, ...feet]) assert(p.y > ground - 1e-6, label + ' paw sank');
    for (const [k, f] of feet.entries()) assert(f.p.distanceTo(planted[k]) < 1e-6, label + ' hind paw slid');
    const now = points();
    if (last) assert(gap(now, last) < 0.05, [label, 'jumped', gap(now, last)].join(' '));
    last = now;
    poses++;
    if (ms >= touch && ms <= down) reach.push({ force: strain(ms), z: Math.min(...forepaws.map((f) => f.p.z)) });
  }

  for (const u of [0, 1]) {
    desktopShove(cat, id, u);
    assert.equal(gap(points(), rest), 0, id + ' does not start and end the way she sits');
  }
  // The harder she pushes, the further the paws follow the ball.
  const at = (force) => reach.filter((r) => Math.abs(r.force - force) < 0.02).map((r) => r.z);
  const [idle, half, full] = [0, 0.5, 1].map(at);
  assert(Math.max(...idle) < Math.min(...half) && Math.max(...half) < Math.min(...full), id + ': the paws do not follow the push');
  assert(Math.min(...full) - Math.max(...idle) > 0.15, id + ': the push does not show');
}
console.log(poses, 'poses against a big snowball passed');
