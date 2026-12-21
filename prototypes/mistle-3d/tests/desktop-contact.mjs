import assert from 'node:assert/strict';
import { createKitten } from '../model.js';
import { desktopPlay, playTracks } from '../desktop-play.js';
import { foreLength, upperLength } from '../motion.js';
import { curve, rad, v } from '../shape.js';

// Check the finished skin in the desktop projection, including the independent
// muzzle meshes. A test of the distance between bone centres misses the chin.
const cat = createKitten();
const { head, neck, chest, legs } = cat.joint;
const mesh = (name) => cat.root.getObjectByName(name);
const face = ['Ginger', 'Nose', 'Smile'].map(mesh);
const coat = mesh('Coat');
const az = -63 * rad, el = 2 * rad;
const right = v(Math.cos(az), 0, -Math.sin(az));
const up = v(-Math.sin(az) * Math.sin(el), Math.cos(el), -Math.cos(az) * Math.sin(el));
const point = v();
const world = (obj, i) => obj.getVertexPosition(i, point).applyMatrix4(obj.matrixWorld);
const sockets = [];
let minGap = Infinity, maxStep = 0;

function faceGap(x, y, swat) {
  // Same range as Desk's NEW_RADIUS through CatTiming.grasp_radius. The
  // larger ball rolls higher while grounded, then settles into the same hug.
  const rise = swat ? 1 : Math.max(curve(-14, -8, y), curve(21, 24, x));
  const dx = swat ? 0 : 1.5 * rise;
  let gap = Infinity;
  for (const obj of face) {
    for (let i = 0; i < obj.geometry.attributes.position.count; i++) {
      const p = world(obj, i);
      const a = p.dot(right) * 18 - x, b = -p.dot(up) * 18 - y;
      if (Math.abs(a) > 16 || Math.abs(b) > 16) continue;
      for (const extra of [0, 1, 2]) {
        gap = Math.min(gap, Math.hypot(a - dx * extra, b + rise * extra) - 8 - extra);
      }
    }
  }
  return gap;
}

function checkNeck(label) {
  // A short head-to-collar link alone still allows the whole collar
  // to pull away from the shoulders when the ball lifts the muzzle.
  const shoulders = legs[0].shoulder.p.clone().lerp(legs[1].shoulder.p, 0.5);
  const delta = head.p.clone().sub(shoulders);
  assert(head.p.distanceTo(neck.p) < 0.54, label + ' head to collar');
  assert(neck.p.distanceTo(chest.p) < 0.21, label + ' collar to chest');
  assert(head.p.distanceTo(chest.p) < 0.71, label + ' head to chest');
  assert(Math.hypot(delta.dot(right), delta.dot(up)) < 0.81, label + ' head to shoulders on screen');

  // Check the actual fur along the neck axis. The skull and coat should
  // overlap in projection even where the white bib hides a separation.
  const axis = head.p.clone().sub(chest.p).normalize();
  let front = -Infinity, back = Infinity;
  for (let i = 0; i < coat.geometry.attributes.position.count; i++)
    front = Math.max(front, world(coat, i).dot(axis));
  for (let i = 0; i < face[0].geometry.attributes.position.count; i++)
    back = Math.min(back, world(face[0], i).dot(axis));
  assert(front - back > 0.05, label + ' exposed throat');
  assert(front - neck.p.dot(axis) > 0.14, label + ' collar outside coat');
}

const plants = new Map();
function checkContact(ball, label, sample) {
  const rising = sample >= 130 && sample <= 205;
  for (const name of ['SleeveR', 'SleeveL', 'RearBootR', 'RearBootL', 'BellBody']) {
    const obj = mesh(name);
    const sleeve = name.startsWith('Sleeve');
    let low = Infinity, gap = Infinity;
    for (let i = 0; i < obj.geometry.attributes.position.count; i++) {
      const p = world(obj, i);
      if (sleeve || rising) low = Math.min(low, p.y);
      if (!sleeve || rising) gap = Math.min(gap, p.distanceToSquared(ball));
    }
    assert(low > -0.0001, label + ' below ground ' + name + ' ' + low);
    // A little compression of the mitten is expected while gripping the snow.
    const clearance = Math.sqrt(gap) * 18 - 8;
    assert(clearance >= (sleeve ? -0.25 : 0), label + ' intersects ' + name + ' ' + clearance);
    if (name === 'SleeveR' && sample >= 130 && sample <= 176)
      assert(clearance < 0.4, label + ' dropped the ball before the roll');

    // The supporting paw must stay put until the other paw takes the load.
    if (name === 'SleeveL' && sample >= 154 && sample <= 184 ||
        name === 'SleeveR' && sample >= 184 && sample <= 191) {
      const pad = legs[name === 'SleeveL' ? 1 : 0].paw.p;
      if (!plants.has(name)) plants.set(name, pad.clone());
      assert(low < 0.005, label + ' hovering support ' + name);
      assert(pad.distanceTo(plants.get(name)) * 18 < 0.1, label + ' sliding support ' + name);
    }
    if (name === 'RearBootL' && sample >= 158 && sample <= 179) {
      const foot = legs[1].foot.p;
      if (!plants.has(name)) plants.set(name, foot.clone());
      const start = plants.get(name);
      assert(Math.hypot(foot.x - start.x, foot.z - start.z) * 18 < 0.25, label + ' sliding hind paw');
    }
  }
}

for (const id of ['spring', 'cradle', 'follow', 'swat', 'lowSwat']) {
  const swat = id.endsWith('wat');
  const last = playTracks[id] - 1;
  let previous;
  for (let i = 0; i <= last; i += 0.5) {
    const label = id + '/' + i;
    const pose = desktopPlay(cat, id, i / last);
    checkNeck(label);
    for (const { shoulder, elbow, wrist } of legs) {
      assert(Math.abs(shoulder.p.distanceTo(elbow.p) - upperLength) < 1e-5, label + ' upper arm');
      assert(Math.abs(wrist.p.distanceTo(elbow.p) - foreLength) < 1e-5, label + ' forearm');
    }
    if (id === 'cradle') {
      checkContact(pose.point, label, i);
      if (Number.isInteger(i)) {
        if (previous) {
          const d = head.p.clone().sub(previous);
          maxStep = Math.max(maxStep, 18 * Math.hypot(d.dot(right), d.dot(up)));
        }
        previous = head.p.clone();
        sockets.push(pose.socket);
      }
    }
    if (id === 'follow' && i > 0) continue;
    if (id === 'spring' && pose.travel < 1) continue;
    if (swat && (i < 18 || i > 24)) continue;
    const gap = swat
      ? Math.min(faceGap(19, -8, true), faceGap(21, -8, true))
      : faceGap(...pose.socket, false);
    assert(gap > 0.12, label + ' face clearance ' + gap);
    minGap = Math.min(minGap, gap);
  }
}
assert(maxStep < 1.25, 'head motion ' + maxStep);
assert.deepEqual(sockets[0], [24, -8]);
// No reverse scoop on the way up. Screen y increases towards the floor.
for (let i = 131; i <= 205; i++) {
  const [x, y] = sockets[i], [prevX, prevY] = sockets[i - 1];
  assert(x >= prevX - 1e-5 && x - prevX < 0.5, 'ball roll at ' + i);
  assert(y >= prevY - 1e-5 && y - prevY < 1.1 && y <= -8, 'ball descent at ' + i);
}
assert.deepEqual(sockets[205], [24, -8]);
// Backward derivative at detachment must agree with the native launch impulse.
for (const [axis, velocity] of [92, -66].entries()) {
  const [a, b, c] = sockets.slice(-3).map((p) => p[axis]);
  const speed = (3 * c - 4 * b + a) * (sockets.length - 1) / (2 * 6.44);
  assert(Math.abs(speed - velocity) < 0.01, 'launch ' + speed);
}
console.log('Desktop contact passed. Min face gap', minGap.toFixed(2), 'pt, max head step', maxStep.toFixed(2), 'pt');
