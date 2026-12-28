// One line runs from the rump to the nape. No joint of the spine may show as a corner in it.
import assert from 'node:assert/strict';
import { affectionPose } from '../affection.js';
import { burstTracks, desktopBurst } from '../desktop-burst.js';
import { desktopFlee, fleeTracks } from '../desktop-flee.js';
import { breatheSeated } from '../desktop-idle.js';
import { desktopPurr, purrTracks } from '../desktop-purr.js';
import { desktopShy, shyTracks } from '../desktop-shy.js';
import { createKitten } from '../model.js';
import { pose } from '../motion.js';
import { rad, v } from '../shape.js';

const cat = createKitten();
const coat = cat.root.getObjectByName('Coat');
const { uv } = coat.geometry.attributes;
const crest = [];
for (let i = 0; i < uv.count; i++)
  if (Math.abs(uv.getX(i) - 0.5) < 1e-6 && uv.getY(i) > 0.1 && uv.getY(i) < 0.6) crest.push(i);

/** The most degrees by which the back turns up again on its way to the nape. */
function corner() {
  const line = crest.map((i) => coat.getVertexPosition(i, v()).applyMatrix4(coat.matrixWorld));
  const climb = line.slice(1).map((p, i) => Math.atan2(p.y - line[i].y, p.z - line[i].z) / rad);
  return Math.max(...climb.map((angle, i) => angle - Math.min(...climb.slice(0, i + 1))));
}

const poses = {
  rest: [41, (u) => (pose(cat, 0), breatheSeated(cat, u))],
  pet: [17, (u) => affectionPose(cat, { pet: u, side: -0.4 })],
  purr: [purrTracks.purr, (u) => desktopPurr(cat, 'purr', u)],
  shy: [shyTracks.shy, (u) => desktopShy(cat, u)],
  alarm: [fleeTracks.alarm, (u) => desktopFlee(cat, 'alarm', u)],
  burst: [burstTracks.burst, (u) => desktopBurst(cat, u)],
};
let total = 0;
for (const [id, [count, put]] of Object.entries(poses))
  for (let i = 0; i < count; i++, total++) {
    put(i / (count - 1));
    assert(corner() < 5, [id, i, corner()].join(' '));
  }
console.log(total, 'poses with an even back passed');
