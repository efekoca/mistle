import assert from 'node:assert/strict';
import { createKitten } from '../model.js';
import { desktopWalk } from '../desktop-walk.js';
import { desktopTurn } from '../desktop-turn.js';
import { desktopFlee, fleeTracks } from '../desktop-flee.js';
import { desktopWall, wallTracks } from '../desktop-wall.js';
import { clearLife, desktopLife } from '../life.js';
import { asleepAt, curlFrames, curlPose, wakeAt } from '../curl-pose.js';
import { upperLength, foreLength, pose, tailLength, tailCount } from '../motion.js';
import { fallEntry, fallTracks } from '../desktop-fall.js';
import { brace, openInAir } from '../desktop-landing.js';

const cat = createKitten();
const { legs, tail } = cat.joint;
let n = 0;
for (const [track, count] of Object.entries(fallTracks)) {
  for (let i = 0; i < count; i++) {
    const label = track + '/' + i;
    const entry = fallEntry(track, i);
    if (entry) {
      const { id, phase: f, t } = entry;
      if (id === 'rest') pose(cat, 0);
      else if (id === 'loaf') curlPose(cat, 110 * f, { nesting: true });
      else if (id === 'curl') curlPose(cat, 110 + (asleepAt - 110) * f, { nesting: true });
      else if (id === 'wake') curlPose(cat, wakeAt + (curlFrames - wakeAt) * f, { nesting: true });
      else if (id === 'sleep') curlPose(cat, asleepAt, { nesting: true });
      else if (track === 'reachLife') {
        desktopLife(cat, id, f);
        clearLife(cat);
      } else if (Object.hasOwn(fleeTracks, id)) desktopFlee(cat, id, f);
      else if (Object.hasOwn(wallTracks, id)) desktopWall(cat, id, f);
      else if (track === 'reachTurn' || track === 'reachPivot') desktopTurn(cat, id, f);
      else desktopWalk(cat, id, f);
      openInAir(cat, t);
    } else brace(cat, i / (count - 1));
    for (const b of cat.bones) assert(Number.isFinite(b.p.length() + b.q.length()), label);
    for (const { shoulder, elbow, wrist } of legs) {
      assert(Math.abs(shoulder.p.distanceTo(elbow.p) - upperLength) < 1e-6, label);
      assert(Math.abs(wrist.p.distanceTo(elbow.p) - foreLength) < 1e-6, label);
    }
    for (let j = 1; j < tail.length; j++)
      assert(Math.abs(tail[j].p.distanceTo(tail[j - 1].p) - tailLength / tailCount) < 1e-6, label);
    n++;
  }
}
console.log(n, 'airborne poses passed');
