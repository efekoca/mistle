import assert from 'node:assert/strict';
import { createKitten } from '../model.js';
import { Garden } from '../garden.js';
import { Tracks, gardenView } from '../garden-scene.js';
import { paths, Stroll, stops } from '../stroll.js';
import { createSnowball, snowball } from '../play.js';
import { fps, foreLength, upperLength, tailCount, tailLength } from '../motion.js';
import { v, rad } from '../shape.js';

const cat = createKitten(),
  ball = createSnowball();
const { head, legs, tail } = cat.joint;
const paws = legs.flatMap((l) => [l.paw, l.foot]);
const pendant = cat.root.getObjectByName('BellBody');
const history = cat.bones.map((b) => ({ p: b.p.clone(), q: b.q.clone() }));
const vtx = v(),
  bell = v();
const right = v(Math.cos(-63 * rad), 0, -Math.sin(-63 * rad)),
  near = v(-right.z, 0, right.x);
const meshes = [];
cat.root.traverse((m) => {
  if (m.isMesh) meshes.push(m);
});
const profiles = [
  [320, 442],
  [809, 441],
  [1280, 700],
  [1920, 1080],
  [576, 160, true, 2],
];
let positions = 0,
  maxStep = 0,
  maxAngle = 0,
  slip = 0,
  gap = 10,
  margin = 1,
  ground = 10,
  skinSamples = 0;

function skeleton(reset = false) {
  positions++;
  for (const [i, b] of cat.bones.entries()) {
    const prev = history[i];
    assert(b.p.distanceTo(b.getWorldPosition(vtx)) < 1e-7, b.name + ' transform');
    if (!reset) {
      const step = b.p.distanceTo(prev.p),
        angle = b.q.angleTo(prev.q);
      maxStep = Math.max(maxStep, step);
      maxAngle = Math.max(maxAngle, angle);
      assert(step < 0.16 && angle < 0.19, b.name + ' discontinuity ' + step + ' ' + angle);
      if (paws.includes(b) && prev.p.y < 0.117300001 && b.p.y < 0.117300001) {
        slip = Math.max(slip, step);
        assert(step < 1e-7 && angle < 1e-5, b.name + ' sliding ' + step);
      }
    }
    prev.p.copy(b.p);
    prev.q.copy(b.q);
  }
  for (const l of legs) {
    assert(Math.abs(l.shoulder.p.distanceTo(l.elbow.p) - upperLength) < 1e-7);
    assert(Math.abs(l.elbow.p.distanceTo(l.wrist.p) - foreLength) < 1e-7);
    assert(l.paw.p.distanceTo(l.foot.p) > 0.43);
    for (const b of tail) assert(b.p.distanceTo(l.foot.p) > 0.4);
  }
  for (let i = 1; i <= tailCount; i++)
    assert(Math.abs(tail[i].p.distanceTo(tail[i - 1].p) - tailLength / tailCount) < 1e-7);
  for (const eye of cat.eyes.flat()) {
    const [half, full] = eye.morphTargetInfluences;
    assert(half >= 0 && full >= 0 && half + full <= 1.00001);
  }
  assert(cat.gaze.every((p) => p.length() < 0.072));
}

function skin(frame) {
  const views = profiles.map(([w, h, wide, r = 1]) => {
    const { camera, cw, ch, center } = gardenView(cat, 'play', w, h, wide, r, -63, frame);
    const { x, z, height, el } = camera;
    return {
      lateral: x * right.x + z * right.z,
      depth: x * near.x + z * near.z,
      aspect: cw / ch,
      height,
      base: center / ch,
      el: el * rad,
    };
  });
  let minX = Infinity,
    maxX = -Infinity,
    front = Infinity,
    rear = Infinity;
  const top = views.map(() => -Infinity),
    bottom = views.map(() => Infinity);
  pendant.getWorldPosition(bell);
  for (const mesh of meshes) {
    const pos = mesh.geometry.attributes.position;
    const sleeve = mesh.name.startsWith('Sleeve'),
      boot = mesh.name.startsWith('RearBoot');
    const step = sleeve || boot || mesh.name.startsWith('Heel') ? 1 : 13;
    for (let j = skinSamples % step; j < pos.count; j += step) {
      mesh.getVertexPosition(j, vtx).applyMatrix4(mesh.matrixWorld);
      if (sleeve) {
        if (pos.getZ(j) >= upperLength + foreLength) front = Math.min(front, vtx.y);
        assert(vtx.distanceToSquared(bell) > 0.129 ** 2, 'bell on foreleg');
      }
      if (boot) rear = Math.min(rear, vtx.y);
      const dz = Math.max(2.18 - vtx.z, 0, vtx.z - 3.41);
      const d = (vtx.x - snowball.lane) ** 2 + (vtx.y - snowball.radius) ** 2 + dz ** 2;
      gap = Math.min(gap, d);
      ground = Math.min(ground, vtx.y);
      const x = vtx.dot(right),
        z = vtx.dot(near);
      minX = Math.min(minX, x);
      maxX = Math.max(maxX, x);
      for (const k of [0, 4]) {
        const view = views[k];
        const y = vtx.y * Math.cos(view.el) - (z - view.depth) * Math.sin(view.el);
        top[k] = Math.max(top[k], y);
        bottom[k] = Math.min(bottom[k], y);
      }
    }
  }
  for (const [i, view] of views.entries()) {
    const k = i === 4 ? 4 : 0;
    const { height, lateral, aspect, base } = view;
    margin = Math.min(
      margin,
      0.5 - Math.max(lateral - minX, maxX - lateral) / (height * aspect),
      base - top[k] / height,
      1 - base + bottom[k] / height,
    );
    assert(margin > 0.01, 'clipped at ' + frame + ' ' + profiles[i][0] + ' ' + margin);
  }
  assert(front < 1e-6 && rear < 1e-6, 'needs support');
  assert(ground >= -1e-6, 'ground collision ' + ground + ' ' + frame);
  assert(gap > (snowball.radius + 0.03) ** 2, 'crossed a parked ball');
  skinSamples++;
}

// Exercise every place a hand can ask the cat to stop, varying the
// direction of the gaze. Four planted feet must survive the entire pause.
const control = { aimX: 1, aimY: -1, eyeX: 1, eyeY: -1, reduced: false, side: 0, pet: 0 };
let pauses = 0;
for (const index of paths.keys()) {
  for (const [i, spot] of stops.entries()) {
    const trip = new Stroll(index, i, 1.2);
    trip.frame = spot.frame - 36;
    control.eyeX = control.aimX = i % 2 ? 1 : -1;
    trip.pose(cat, control);
    skeleton(true);
    let samples = 0;
    for (let tick = 0; tick < 186; tick++) {
      trip.tick(1 / fps);
      trip.pose(cat, control);
      skeleton();
      if (trip.waiting) {
        assert(paws.every((p) => Math.abs(p.p.y - 0.1173) < 1e-8));
        samples++;
      }
    }
    assert(samples >= 71 && trip.frame > spot.frame + 26);
    pauses++;
  }
}

const make = () => new Garden(cat, false, () => 0.5);
for (const index of paths.keys()) {
  const c = make(),
    tracks = new Tracks();
  c.enabled = false;
  c.trips = index;
  c.pose(cat, ball);
  skeleton(true);
  c.look(-1, 1);
  assert(c.walk());
  assert(!c.roll() && !c.sleep());
  let prints = 0,
    n = 0,
    stroked = false;
  while (c.trip) {
    if (!stroked && c.trip.waiting) {
      assert(c.stroke(-0.72));
      stroked = true;
    }
    c.tick(1 / fps);
    c.pose(cat, ball);
    skeleton();
    const frame = c.trip?.frame ?? 0;
    if (n++ % 3 === 0) skin(frame);
    tracks.sample(c);
    prints = Math.max(prints, tracks.steps.length);
    assert(ball.position.distanceTo(v(-0.12, 0.29, 2.98)) < 1e-9);
    assert(n < 1100);
  }
  assert(stroked && prints >= 40);
  c.tick(15);
  tracks.sample(c);
  assert.equal(tracks.steps.length, 0);
}
function run(c, seconds, hz = 60) {
  const states = [];
  for (let i = 0; i < seconds * hz; i++) {
    c.tick(1 / hz);
    c.pose(cat, ball);
    if (states.at(-1) !== c.mode) states.push(c.mode);
  }
  return states;
}
const expected = ['awake', 'stroll', 'awake', 'down', 'sleep', 'up', 'awake', 'stretch', 'awake', 'stroll'];
for (const hz of [24, 60, 120]) {
  const sequence = run(make(), 84, hz);
  assert.deepEqual(sequence.slice(0, expected.length), expected);
}

// A touch at takeoff or mid-stride must not close the eyes for the
// entire approach. Once the last paw plants the greeting can deepen.
for (const seconds of [0, 6, 8.2]) {
  const kitten = make();
  kitten.pose(cat, ball);
  assert(kitten.walk());
  run(kitten, seconds);
  assert(kitten.stroke(0.5));
  let closing = 0;
  for (let i = 0; !kitten.trip.waiting; i++) {
    assert(i < 3 * fps);
    run(kitten, 1 / fps);
    if (cat.eyes[0][0].morphTargetInfluences[1] > 0.9) closing++;
  }
  assert(closing < fps * 0.2, 'eyes closed through the approach');
  run(kitten, 0.3);
  assert(cat.eyes[0][0].morphTargetInfluences[1] > 0.95);
}

const c = make();
c.toggleAuto();
assert(!c.auto);
assert.deepEqual(run(c, 15), ['awake']);
c.toggleAuto();
c.sleep();
run(c, 1);
assert(c.stroke());
run(c, 4);
assert(c.pet > 0);
const chin = head.p.clone();
assert.deepEqual(run(c, 40, 30), ['sleep']);
assert(head.p.distanceTo(chin) < 0.001);
assert(c.sleep());
run(c, 3);
c.engage();
run(c, 3);
assert.equal(c.mode, 'awake');
assert(c.walk());
run(c, 4);
assert(c.walk());
run(c, 2);
assert(c.trip.waiting && c.trip.parked);
const planted = paws.map((p) => p.p.clone());
assert(c.stroke());
run(c, 0.5);
assert(c.pet > 0.99);
c.setMotion(true);
run(c, 3);
assert(paws.every((p, i) => p.p.distanceTo(planted[i]) < 1e-8));
assert(!c.moving);
assert(c.walk());
assert(c.moving);
run(c, 20);
assert.equal(c.mode, 'awake');
assert(!c.auto);
assert.deepEqual(run(c, 45, 24), ['awake']);
c.setMotion(false);
assert(c.take());
run(c, 14);
assert(c.held);
assert(c.release({ tap: true }));
run(c, 8.7);
assert(c.ballReady);
console.log({
  positions,
  skinSamples,
  pauses,
  slip,
  maxStep,
  maxAngle,
  ground,
  margin,
  ballClearance: Math.sqrt(gap) - snowball.radius,
});
