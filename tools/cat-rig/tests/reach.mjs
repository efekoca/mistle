import assert from 'node:assert/strict';
import { Raycaster, Scene, Vector3 } from 'three';
import { createKitten } from '../model.js';
import { foreLength, fps, pose, tailCount, tailLength, upperLength } from '../motion.js';
import { desktopReach, meltFrame, reachFrames, reachPose as reach, soakFrame, thawFrame, touchFrame } from '../reach.js';
import { q, rad, v } from '../shape.js';
import { SnowScene } from '../snow-scene.js';

assert.equal(fps, 60);
assert.equal(thawFrame - touchFrame, 26);
assert.equal(meltFrame - thawFrame, 3 * fps);
assert.equal(reachFrames - meltFrame, 105);
const samples = process.argv.includes('--subframes') ? 4 : 1;
const desktop = process.argv.includes('--desktop');
const reachPose = (cat, f) => reach(cat, f, null, desktop ? desktopReach : undefined);
const cat = createKitten();
const snow = desktop ? new SnowScene({ cat, scene: new Scene() }, { desktop }) : null;
const { legs, head, ears, chest, tail, bell, neck } = cat.joint;
const near = legs.find((leg) => leg.s < 0);
const { paw } = near;
const mesh = (name) => cat.root.getObjectByName(name);
const sleeve = mesh('Sleeve' + near.suffix);
const pendant = mesh('BellBody');
const root = cat.root.matrix.clone();
const seek = cat.seek;
const sockets = ears.map((ear) => ear.position.clone());
const planted = [legs.find((leg) => leg.s > 0).paw, ...legs.map((leg) => leg.foot)];
const plants = planted.map((bone) => bone.matrixWorld.clone());
const rest = paw.matrixWorld.clone();
const links = legs.flatMap(({ shoulder, elbow, wrist, paw, haunch, knee, hock, foot }) => [
  [shoulder, elbow, upperLength],
  [elbow, wrist, foreLength],
  [wrist, paw, wrist.p.distanceTo(paw.p)],
  [haunch, knee, haunch.p.distanceTo(knee.p)],
  [knee, hock, knee.p.distanceTo(hock.p)],
  [hock, foot, hock.p.distanceTo(foot.p)],
]);
for (let i = 1; i <= tailCount; i++) links.push([tail[i - 1], tail[i], tailLength / tailCount]);

function snapshot() {
  return [
    ...cat.bones.flatMap((b) => b.matrixWorld.toArray()),
    ...cat.rig.boneMatrices,
    ...cat.gaze.flatMap((g) => g.toArray()),
    ...cat.whiskers.flat().flatMap((w) => w.quaternion.toArray()),
    ...[cat.mouth, ...cat.eyes.flat()].flatMap((e) => [...e.position, ...e.morphTargetInfluences]),
  ];
}
const idle = snapshot();
const seeks = [0, 69.75, 146.5, touchFrame - 0.125, touchFrame, 257.5, meltFrame, 324.25];
for (const f of [...seeks, reachFrames - 1, reachFrames]) {
  const point = reachPose(cat, f);
  const direct = snapshot();
  if (!f || f >= reachFrames - 1) assert.deepEqual(direct, idle);
  pose(cat, 232);
  assert.deepEqual(reachPose(cat, f), point);
  assert.deepEqual(snapshot(), direct, 'seek at ' + f);
}

// The eyes find the flake before the head and ears turn. Neither paw
// should have left the ground yet.
const restingHead = head.q.clone();
const restingEar = ears[0].quaternion.clone();
reachPose(cat, 9);
assert(cat.gaze.every((g) => g.x > 0 && g.y > 0.02));
assert(head.q.angleTo(restingHead) < 1e-6);
reachPose(cat, 46);
assert(head.q.angleTo(restingHead) > (desktop ? 0.15 : 0.3) && ears[0].quaternion.angleTo(restingEar) > 0.09);
assert(paw.p.y === 0.1173);
pose(cat, 0);

const camera = q((desktop ? -2 : -8) * rad, -63 * rad);
const right = v(1, 0, 0).applyQuaternion(camera);
const up = v(0, 1, 0).applyQuaternion(camera);
const face = [mesh('Ginger'), mesh('Nose'), ...cat.whiskers.flat()];
const surfaces = ['SleeveR', 'SleeveL', 'RearBootR', 'RearBootL', 'Plume', 'Coat'].map(mesh);
const vertex = v();
const bellCenter = v();
const lane = v(-0.12, 0.29, 2.18);
let bellGap = Infinity;
let screenGap = Infinity;
let laneGap = Infinity;
let lastTop = Infinity;
let lastArea = Infinity;
let lastShine = Infinity;

function checkThaw(f) {
  const { ice, water } = snow;
  const { drop, normal, contact } = water;
  assert.equal(ice.visible, f < meltFrame);
  if (f < thawFrame || f >= soakFrame) {
    assert(!water.visible || !drop.visible);
    return;
  }
  const volume = snow.released(f);
  const delta = volume - snow.released(f - 1 / samples);
  assert(delta >= 0 && delta * samples < 0.012 * snow.released(meltFrame), 'uneven melt at ' + f);
  if (f === thawFrame) return;
  // Measure the remaining ice relative to the moving paw, including
  // the uppermost twig. The wrist can lift, but the ice cannot grow back.
  if (f >= thawFrame + fps && f < meltFrame) {
    snow.layer.updateMatrixWorld(true);
    const local = paw.matrixWorld.clone().invert().multiply(ice.matrixWorld);
    let top = -Infinity;
    for (let i = 0; i < ice.geometry.attributes.position.count; i++) {
      ice.getVertexPosition(i, vertex).applyMatrix4(local).sub(contact);
      top = Math.max(top, vertex.dot(normal));
    }
    assert(top <= lastTop + 1e-6, 'ice rising at ' + f);
    lastTop = top;
  }
  const { x, y, z } = drop.scale;
  assert(drop.visible && y < 0.045 && y < 0.8 * x, 'bulging water at ' + f);
  assert((2 / 3) * Math.PI * x * y * z <= volume, 'excess water at ' + f);
  if (f < meltFrame) return;
  const shine = drop.material.uniforms.shine.value;
  if (f === meltFrame) assert(y > 0.02 && shine > 0.5, 'water vanished with the ice');
  assert(x * z <= lastArea && shine <= lastShine, 'water swelling or flashing at ' + f);
  lastArea = x * z;
  lastShine = shine;
}

function checkSurfaces(f, point, lifted) {
  pendant.getWorldPosition(bellCenter);
  const collar = neck.q.clone().invert();
  const local = v();
  for (const obj of surfaces) {
    const fore = obj.name.startsWith('Sleeve');
    const pos = obj.geometry.attributes.position;
    let sole = Infinity;
    let low = Infinity;
    let band = Infinity;
    let closest = Infinity;
    for (let i = 0; i < pos.count; i++) {
      obj.getVertexPosition(i, vertex).applyMatrix4(obj.matrixWorld);
      low = Math.min(low, vertex.y);
      lane.z = Math.max(2.18, vertex.z);
      closest = Math.min(closest, vertex.distanceToSquared(lane));
      if (fore) {
        if (pos.getZ(i) >= upperLength + foreLength) sole = Math.min(sole, vertex.y);
        bellGap = Math.min(bellGap, vertex.distanceTo(bellCenter) - 0.129);
        if (obj === sleeve) {
          const { x, y, z } = local.subVectors(vertex, neck.p).applyQuaternion(collar);
          const dr = Math.sqrt(x * x + z * z) - 0.457;
          band = Math.min(band, dr ** 2 + Math.max(0, Math.abs(y) - 0.057) ** 2);
        }
      }
    }
    laneGap = Math.min(laneGap, Math.sqrt(closest) - 0.29);
    assert(low >= -1e-6, obj.name + ' below floor at ' + f);
    if (obj.name.startsWith('RearBoot')) assert(low < 1e-6);
    if (fore) {
      assert(band > 0.017 ** 2, 'collar touches sleeve at ' + f);
      if (lifted && obj === sleeve) assert(sole > 0, 'dragging toes at ' + f);
      else assert(sole < 1e-6, 'floating pad at ' + f);
    }
  }
  // Project the actual muzzle and whiskers in the active camera. Also
  // keep the dipping chin clear of the bell and the loop above it.
  if (snow) {
    snow.update({ mode: 'reach', actionFrame: f, crystal: point });
    checkThaw(f);
  }
  const center = snow?.ice.position ?? point;
  const px = center.dot(right);
  const py = center.dot(up);
  let faceGap = Infinity;
  let loop = Infinity;
  for (const obj of face) {
    for (let i = 0; i < obj.geometry.attributes.position.count; i++) {
      obj.getVertexPosition(i, vertex).applyMatrix4(obj.matrixWorld);
      loop = Math.min(loop, vertex.distanceToSquared(bell.p));
      if (f <= meltFrame) {
        const dx = vertex.dot(right) - px;
        const dy = vertex.dot(up) - py;
        faceGap = Math.min(faceGap, dx * dx + dy * dy);
      }
    }
  }
  screenGap = Math.min(screenGap, Math.sqrt(faceGap) - (snow?.ice.scale.x ?? 0.07));
  assert(loop > 0.063 ** 2, 'bail touches chin at ' + f);
}

const last = cat.bones.map((b) => ({ p: b.p.clone(), q: b.q.clone(), speed: v() }));
const previous = v();
let caughtAt, noseDistance;
const nose = mesh('Nose');
// The nose's origin is the head joint. Follow its frontmost vertex.
const noseVertices = nose.geometry.attributes.position;
let tip = 0;
for (let i = 1; i < noseVertices.count; i++) {
  if (noseVertices.getZ(i) > noseVertices.getZ(tip)) tip = i;
}
const noseTip = () => nose.getVertexPosition(tip, v()).applyMatrix4(nose.matrixWorld);
const drift = v();
const ray = new Raycaster(v(), v(0, -1, 0));
const contact = v();
let maxStep = 0,
  maxTurn = 0,
  maxAcceleration = 0;
let lowGap = Infinity,
  highGap = 0;
let lifts = 0,
  offFloor = false;
for (let tick = 0; tick <= (reachFrames - 1) * samples; tick++) {
  const f = tick / samples;
  const point = reachPose(cat, f);
  assert(point instanceof Vector3 && point.toArray().every(Number.isFinite));
  assert.equal(cat.seek, seek);
  assert(cat.root.matrix.equals(root));
  for (const [i, bone] of cat.bones.entries()) {
    assert(bone.getWorldPosition(vertex).distanceTo(bone.p) < 1e-8, bone.name + ' sync at ' + f);
    assert(Math.abs(bone.q.length() - 1) < 1e-8);
    const prev = last[i];
    const speed = vertex.subVectors(bone.p, prev.p).multiplyScalar(samples);
    maxStep = Math.max(maxStep, speed.length());
    maxTurn = Math.max(maxTurn, bone.q.angleTo(prev.q) * samples);
    maxAcceleration = Math.max(maxAcceleration, speed.distanceTo(prev.speed) * samples);
    prev.p.copy(bone.p);
    prev.q.copy(bone.q);
    prev.speed.copy(speed);
  }
  for (const [a, b, length] of links) {
    assert(Math.abs(a.p.distanceTo(b.p) - length) < 1e-8, b.name + ' length at ' + f);
  }
  for (const { shoulder, wrist } of legs) {
    assert(shoulder.p.distanceTo(wrist.p) < upperLength + foreLength - 0.005);
  }
  for (const [i, b] of planted.entries()) {
    assert(b.matrixWorld.elements.every((n, j) => Math.abs(n - plants[i].elements[j]) < 1e-8));
  }
  const lifted = paw.p.y > 0.1173 + 1e-9;
  if (!lifted) assert(paw.matrixWorld.elements.every((n, i) => Math.abs(n - rest.elements[i]) < 1e-8));
  if (lifted && !offFloor) {
    assert(chest.p.x > 0.04, 'weight transfer must lead lift');
    lifts++;
  }
  offFloor = lifted;
  for (const [i, ear] of ears.entries()) {
    assert(ear.position.distanceTo(sockets[i]) < 1e-8);
    assert(cat.gaze[i].length() < 0.072);
  }
  for (const eye of cat.eyes.flat()) {
    const [half, shut] = eye.morphTargetInfluences;
    assert(half >= 0 && shut >= 0 && half + shut <= 1.000001);
    if (f >= touchFrame && f <= meltFrame) assert(shut === 0 && half < 0.2);
  }
  const smile = cat.mouth.morphTargetInfluences[0];
  assert(smile >= 0 && smile <= 1);
  if (!tick) {
    assert(Math.abs(point.y - (desktop ? desktopReach.height : 3.2)) < 0.1 && point.z > 1.6 && point.z < 2.3);
  } else {
    const speed = vertex.subVectors(point, previous).multiplyScalar(samples);
    assert(speed.length() < 0.04);
    if (tick > 1) assert(speed.distanceTo(drift) * samples < 0.008, 'flake jump at ' + f);
    drift.copy(speed);
    if (f <= touchFrame) assert(point.y < previous.y, 'flake rose at ' + f);
  }
  previous.copy(point);
  if (f >= 46 && f <= meltFrame) {
    const aim = v(0, 0, 1).applyQuaternion(head.q);
    assert(aim.dot(vertex.subVectors(point, head.p).normalize()) > 0.95, 'lost the flake at ' + f);
  }
  if (f === touchFrame) {
    contact.copy(paw.worldToLocal(point.clone()));
    caughtAt = paw.p.clone();
    noseDistance = noseTip().distanceTo(point);
  }
  if (f === touchFrame + 59) {
    assert(paw.p.z < caughtAt.z - 0.09 && paw.p.y > caughtAt.y + 0.03);
    assert(noseTip().distanceTo(point) < noseDistance - 0.15);
  }
  if (f >= touchFrame) assert(paw.worldToLocal(point.clone()).distanceTo(contact) < 1e-8);
  if (f >= touchFrame && f <= meltFrame) {
    assert(noseTip().distanceTo(point) > 0.26);
    assert(
      cat.gaze.every((g) => g.y < -0.03),
      'looking away from paw at ' + f,
    );
    assert(paw.p.y > (desktop ? 0.63 : 0.8) && paw.p.z > head.p.z + 0.7);
    // Cast down through the actual skinned toe to measure the star's
    // centre height independently of the authored local offset.
    sleeve.computeBoundingSphere();
    ray.ray.origin.copy(point);
    const hit = ray.intersectObject(sleeve, false)[0];
    assert(hit && paw.worldToLocal(hit.point).z > 0.09, 'missed toes at ' + f);
    lowGap = Math.min(lowGap, hit.distance);
    highGap = Math.max(highGap, hit.distance);
  }
  checkSurfaces(f, point, lifted);
}
assert.deepEqual(snapshot(), idle);
assert.equal(lifts, 1);
assert(lowGap > 0.04 && highGap < 0.05);
assert(bellGap > 0 && screenGap > (desktop ? 0 : 0.03) && laneGap > 0.1);
assert(maxStep < 0.04 && maxTurn < 0.09 && maxAcceleration < 0.008);

const landing = reachPose(cat, touchFrame);
assert(reachPose(cat, touchFrame - 6).y > landing.y + 0.035, 'flake stalls above the fur');
for (const dt of [-0.001, 0.001]) {
  assert(reachPose(cat, touchFrame + dt).distanceTo(landing) / Math.abs(dt) < 1e-6);
}

// The crystal is returned in world space even if the kitten has been moved.
const mid = touchFrame + 19.25;
const point = reachPose(cat, mid);
cat.root.position.set(0.4, 0.2, -0.72);
cat.root.rotation.y = 0.33;
assert(reachPose(cat, mid).distanceTo(point.applyMatrix4(cat.root.matrixWorld)) < 1e-8);
console.log({
  reachFrames,
  touchFrame,
  meltFrame,
  samples,
  lowGap,
  highGap,
  bellGap,
  screenGap,
  laneGap,
  maxStep,
  maxTurn,
  maxAcceleration,
});
