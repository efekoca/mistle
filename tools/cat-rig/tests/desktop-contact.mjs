import assert from 'node:assert/strict';
import { createKitten } from '../model.js';
import { desktopPlay, playTracks } from '../desktop-play.js';
import { foreLength, upperLength } from '../motion.js';
import { pose } from '../motion.js';
import { launch, rests } from '../desktop-hug.js';
import { q, rad, v } from '../shape.js';
import { right, up } from '../desktop-contact.js';

// Check the finished skin in the desktop projection, including the independent
// muzzle meshes. A test of the distance between bone centres misses the chin.
const cat = createKitten();
const { head, neck, chest, bell, tail, legs } = cat.joint;
const mesh = (name) => cat.root.getObjectByName(name);
const face = ['Ginger', 'Nose', 'Smile'].map(mesh);
const coat = mesh('Coat');
const point = v();
const world = (obj, i) => obj.getVertexPosition(i, point).applyMatrix4(obj.matrixWorld);
let minGap = Infinity;

// Desk's balls run from NEW_RADIUS to CatTiming.grasp_radius. A larger one
// stands higher and a little farther out (see the socket in cat/play.rs).
function faceGap(x, y, names, outward = 2.2) {
  let gap = Infinity;
  for (const obj of names) {
    for (let i = 0; i < obj.geometry.attributes.position.count; i++) {
      const p = world(obj, i);
      const a = p.dot(right) * 18 - x, b = -p.dot(up) * 18 - y;
      if (Math.abs(a) > 16 || Math.abs(b) > 16) continue;
      for (const extra of [0, 1, 2]) gap = Math.min(gap, Math.hypot(a - outward * extra, b + extra) - 8 - extra);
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

function checkArms(label) {
  for (const { shoulder, elbow, wrist } of legs) {
    assert(Math.abs(shoulder.p.distanceTo(elbow.p) - upperLength) < 1e-5, label + ' upper arm');
    assert(Math.abs(wrist.p.distanceTo(elbow.p) - foreLength) < 1e-5, label + ' forearm');
  }
}

for (const id of ['spring', 'swat', 'lowSwat']) {
  const swat = id.endsWith('wat');
  const last = playTracks[id] - 1;
  for (let i = 0; i <= last; i += 0.5) {
    const label = id + '/' + i;
    const play = desktopPlay(cat, id, i / last);
    checkNeck(label);
    checkArms(label);
    if (id === 'spring' && play.travel < 1 || swat && (i < 18 || i > 24)) continue;
    const gap = swat
      ? Math.min(faceGap(19, -8, face, 0), faceGap(21, -8, face, 0))
      : faceGap(...play.socket, face);
    assert(gap > 0.12, label + ' face clearance ' + gap);
    minGap = Math.min(minGap, gap);
  }
}

// The hug. Samples are 25.6 ms apart, those of the follow-through 22.2 ms.
const seconds = { cradle: 6.44, follow: 2.66, unclasp: 0.5 };
const sockets = [];
const plants = new Map();
const speeds = new Map();
let before;

// How far a mesh reaches below the snow, and into the ball.
function reach(name, ball) {
  const obj = mesh(name);
  let low = Infinity, gap = Infinity;
  for (let i = 0; i < obj.geometry.attributes.position.count; i++) {
    const p = world(obj, i);
    low = Math.min(low, p.y);
    gap = Math.min(gap, p.distanceTo(ball));
  }
  return [18 * low, 18 * gap - 8];
}

// A paw that carries weight stays where it was put down.
function planted(name, p, from, to, sample, label) {
  if (sample < from || sample > to) return;
  const key = name + from;
  if (!plants.has(key)) plants.set(key, p.clone());
  assert(18 * p.distanceTo(plants.get(key)) < 0.1, label + ' sliding ' + name);
}

for (const id of ['cradle', 'follow', 'unclasp']) {
  const last = playTracks[id] - 1;
  const step = seconds[id] / last;
  const held = id === 'cradle';
  for (let i = 0; i <= last; i++) {
    const label = id + '/' + i;
    const { point: ball, socket, az } = desktopPlay(cat, id, i / last);
    checkArms(label);
    assert(head.p.distanceTo(neck.p) < 0.54, label + ' head to collar ' + head.p.distanceTo(neck.p));
    assert(head.p.distanceTo(chest.p) < 0.72, label + ' head to chest ' + head.p.distanceTo(chest.p));

    // Nothing sinks into the snow, and the clasp only presses into it a little.
    const limits = { Coat: -2.6, SleeveR: -1.9, SleeveL: -1.9, RearBootR: -0.6, RearBootL: -0.6, BellBody: -1.2, Plume: 8 };
    for (const [name, limit] of Object.entries(limits)) {
      const [low, gap] = reach(name, ball ?? v(0, 99, 0));
      assert(low > (name === 'Plume' ? -0.5 : -0.01), label + ' below ground ' + name + ' ' + low);
      if (held) assert(gap > limit, label + ' inside the ball ' + name + ' ' + gap);
    }
    if (held) {
      const chin = Math.min(...face.map((f) => reach(f.name, ball)[1]));
      assert(chin > -1.1, label + ' face in the snow ' + chin);
      if (i >= rests[0] && i <= rests.at(-1)) assert(chin < 0, label + ' chin off the snow ' + chin);
      sockets.push(socket);
    }

    // The hips turn under the cat, so watch the joints as the viewer does.
    const facing = q(0, -az * rad);
    const now = new Map([head, chest, neck, bell, ...tail.slice(0, 21), ...legs.flatMap((l) => [l.paw, l.elbow, l.foot, l.knee])]
      .map((b) => [b.name, b.p.clone().applyQuaternion(facing)]));
    const sample = held ? i : id === 'follow' ? playTracks.cradle - 1 + i : -1;
    const [near, far] = legs.map(({ foot }) => now.get(foot.name));
    planted('near foot', near, 0, 20, sample, label);
    planted('near paw', now.get(legs[0].paw.name), 306, 372, sample, label);
    planted('far foot', far, 0, 34, sample, label);
    planted('far foot', far, 304, 372, sample, label);
    planted('near foot', near, 322, 372, sample, label);

    // No joint jumps between two samples. Only the push may be sudden.
    if (i ? before : id === 'follow') {
      for (const [name, p] of now) {
        const speed = p.clone().sub(before.get(name)).multiplyScalar(18 / step);
        if (i) {
          const change = speeds.has(name) ? speed.distanceTo(speeds.get(name)) : 0;
          const [push, quiet] = id === 'unclasp' ? [0, 90] : [held ? i > 238 : i < 3, 30];
          assert(change < (push ? 85 : quiet), label + ' jerk ' + name + ' ' + change.toFixed(1));
        }
        speeds.set(name, speed);
      }
    } else speeds.clear();
    before = now;
  }
}

const same = (a, b, label, slack = 1e-5) => {
  const read = ([id, u]) => {
    let az;
    if (id === 'rest') pose(cat, 0);
    else ({ az } = desktopPlay(cat, id, u));
    return [
      az ?? -63,
      ...cat.bones.flatMap((bone) => [...bone.p.toArray(), ...bone.q.toArray().map((x) => x * Math.sign(bone.q.w || 1))]),
      ...cat.mouth.morphTargetInfluences,
    ];
  };
  const [x, y] = [read(a), read(b)];
  assert(x.every((n, i) => Math.abs(n - y[i]) < slack), label);
};
const last = playTracks.cradle - 1;
same(['spring', 1], ['cradle', 0], 'catch joins the hug');
same(['cradle', 1], ['follow', 0], 'hug joins the follow-through');
for (const rest of rests) same(['cradle', rest / last], ['unclasp', 0], 'letting go starts at rest ' + rest, 3e-3);
same(['unclasp', 1], ['rest'], 'letting go ends seated');
same(['follow', 1], ['rest'], 'follow-through ends seated');

assert.deepEqual(sockets[0], [24, -8]);
for (let i = 1; i <= last; i++) {
  const [x, y] = sockets[i], [prevX] = sockets[i - 1];
  assert(y === -8, 'ball leaves the ground at ' + i);
  if (i <= last - 7) assert(Math.abs(x - prevX) < 0.7, 'ball jumps at ' + i + ' ' + (x - prevX));
}
// Backward derivative at detachment must agree with the native launch impulse.
for (const [axis, velocity] of launch.entries()) {
  const [a, b, c] = sockets.slice(-3).map((p) => p[axis]);
  const speed = (3 * c - 4 * b + a) * last / (2 * seconds.cradle);
  assert(Math.abs(speed - velocity) < 0.01, 'launch ' + speed);
}
console.log('Desktop contact passed. Min face gap', minGap.toFixed(2), 'pt');
