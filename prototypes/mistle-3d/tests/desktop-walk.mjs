import assert from 'node:assert/strict';
import { Vector3 } from 'three';
import { createKitten } from '../model.js';
import { pose, foreLength, upperLength, tailCount, tailLength } from '../motion.js';
import { walkPose } from '../walk.js';
import { stretchPose } from '../stretch.js';
import { unfolded } from '../carry-fur.js';
import { desktopPlant, desktopWalk, desktopWalkClips, desktopWalkStride, plants, plantSamples } from '../desktop-walk.js';

const PAW_Y = 0.1173;
const MAX_SUPPORT_Y = PAW_Y + 0.04;
const AZIMUTH = (-63 * Math.PI) / 180;
const SCALE = 18;
const WALK_DISTANCE_PT = 32;
// Independent copy of the live scheduler's screen-space distance.
const ramp = (t) => 8 * (2 * t ** 3 - t ** 4);
const travel = (id, t) => {
  if (id === 'start') return ramp(t);
  if (id === 'walk') return WALK_DISTANCE_PT * t;
  if (id === 'stop') return 8 - ramp(1 - t);
  return 0;
};

const cat = createKitten();
const { legs, hips, lumbar, ribs, chest, head, ears, tail } = cat.joint;
const earOffsets = ears.map((ear) => ear.position.clone());
const rootMatrix = cat.root.matrix.clone();
const seek = cat.seek;
const paws = legs.flatMap(({ paw, foot }) => [paw, foot]);

const surfaces = [];
cat.root.traverse((mesh) => {
  if (mesh.isMesh && /^(Sleeve|RearBoot|Heel|Thigh|Coat|Plume)/.test(mesh.name)) surfaces.push(mesh);
});
const bell = cat.root.getObjectByName('BellBody');
const bellCenter = new Vector3();
const vertex = new Vector3();

function snapshot() {
  return [
    ...cat.bones.map((b) => b.matrixWorld.toArray()),
    ...cat.whiskers.flat().map((w) => w.quaternion.toArray()),
    ...cat.gaze.map((g) => g.toArray()),
    ...[cat.mouth, ...cat.eyes.flat()].map((m) => [...m.position.toArray(), ...m.morphTargetInfluences]),
  ];
}

function captureBones() {
  return cat.bones.map((b) => ({ name: b.name, p: b.p.clone(), q: b.q.clone() }));
}

function compareBones(a, b) {
  let maxP = 0;
  let maxQ = 0;
  let worstP = '';
  let worstQ = '';
  for (let i = 0; i < a.length; i++) {
    const dp = a[i].p.distanceTo(b[i].p);
    const dq = a[i].q.angleTo(b[i].q);
    if (dp > maxP) {
      maxP = dp;
      worstP = a[i].name;
    }
    if (dq > maxQ) {
      maxQ = dq;
      worstQ = a[i].name;
    }
  }
  return { maxP, maxQ, worstP, worstQ };
}

function compareSnapshots(a, b) {
  assert.equal(a.length, b.length);
  let maxDiff = 0;
  for (let i = 0; i < a.length; i++) {
    assert.equal(a[i].length, b[i].length);
    for (let j = 0; j < a[i].length; j++) {
      const diff = Math.abs(a[i][j] - b[i][j]);
      assert(Number.isFinite(diff), `non-finite value at [${i}][${j}]`);
      if (diff > maxDiff) maxDiff = diff;
    }
  }
  return maxDiff;
}

function assertFinitePose(label) {
  for (const b of cat.bones) {
    for (const n of [...b.p.toArray(), ...b.q.toArray(), ...b.matrixWorld.elements]) {
      assert(Number.isFinite(n), `NaN/Inf in bone ${b.name} at ${label}`);
    }
    assert(b.getWorldPosition(vertex).distanceTo(b.p) < 1e-8, `bone sync ${b.name} at ${label}`);
    assert(Math.abs(b.q.length() - 1) < 1e-8, `unnormalized quat ${b.name} at ${label}`);
  }
  for (const w of cat.whiskers.flat()) {
    for (const n of w.quaternion.toArray()) assert(Number.isFinite(n), `non-finite whisker at ${label}`);
  }
  for (const g of cat.gaze) {
    assert(Number.isFinite(g.x) && Number.isFinite(g.y), `non-finite gaze at ${label}`);
  }
  for (const eye of cat.eyes.flat()) {
    for (const n of [...eye.position.toArray(), ...eye.morphTargetInfluences]) {
      assert(Number.isFinite(n), `non-finite eye at ${label}`);
    }
    const [half, shut] = eye.morphTargetInfluences;
    assert(half >= 0 && shut >= 0 && half + shut <= 1.00001, `invalid eye weights at ${label}`);
  }
  const smile = cat.mouth.morphTargetInfluences[0];
  assert(Number.isFinite(smile) && smile >= 0 && smile <= 1, `invalid mouth weight at ${label}`);
}

function thighRadius(local) {
  const h = local.y / 0.52;
  return Math.hypot(local.x / 0.32, h, (local.z + 0.037 * h) / 0.517);
}

function checkSurfaces(label, moving) {
  let front = Infinity;
  let rear = Infinity;
  let clearance = Infinity;
  bell.getWorldPosition(bellCenter);
  for (const mesh of surfaces) {
    const sleeve = mesh.name.startsWith('Sleeve');
    const thigh = moving && sleeve && legs.find((leg) => mesh.name === 'Sleeve' + leg.suffix).haunch;
    const inverse = thigh && thigh.matrixWorld.clone().invert();
    const pos = mesh.geometry.attributes.position;
    let lowest = Infinity;
    for (let j = 0; j < pos.count; j++) {
      mesh.getVertexPosition(j, vertex).applyMatrix4(mesh.matrixWorld);
      lowest = Math.min(lowest, vertex.y);
      if (sleeve) {
        clearance = Math.min(clearance, vertex.distanceToSquared(bellCenter));
        if (pos.getZ(j) >= upperLength + foreLength) front = Math.min(front, vertex.y);
        if (inverse && thighRadius(vertex.applyMatrix4(inverse)) < 1) {
          assert.fail(`${mesh.name} crosses hind leg at ${label}`);
        }
      }
    }
    if (mesh.name.startsWith('RearBoot')) rear = Math.min(rear, lowest);
    assert(lowest >= -1e-6, `${mesh.name} below floor (${lowest.toFixed(5)}) at ${label}`);
  }
  assert(front < 1e-6 && rear < 1e-6, `missing ground contact (front=${front}, rear=${rear}) at ${label}`);
  assert(clearance > 0.129 ** 2, `bell touches sleeve (${Math.sqrt(clearance).toFixed(4)}) at ${label}`);
}

function checkAnatomy(label, moving) {
  assert.equal(cat.seek, seek);
  assert(cat.root.matrix.equals(rootMatrix), `cat.root moved at ${label}`);
  assertFinitePose(label);

  const minPawY = Math.min(...paws.map((p) => p.p.y));
  assert(minPawY <= MAX_SUPPORT_Y, `floating paws (min y=${minPawY.toFixed(4)}) at ${label}`);
  assert(
    legs.some(({ paw }) => paw.p.y <= PAW_Y + 1e-9) && legs.some(({ foot }) => foot.p.y <= PAW_Y + 1e-9),
    `need at least one planted fore and hind paw at ${label}`,
  );

  for (const [i, ear] of ears.entries()) {
    assert(ear.position.distanceTo(earOffsets[i]) < 1e-7, `ear pivot moved at ${label}`);
  }
  for (const { shoulder, elbow, wrist, paw, haunch, knee, hock, foot } of legs) {
    assert(Math.abs(shoulder.p.distanceTo(elbow.p) - upperLength) < 1e-7, `upper arm length at ${label}`);
    assert(Math.abs(elbow.p.distanceTo(wrist.p) - foreLength) < 1e-7, `forearm length at ${label}`);
    assert(shoulder.p.distanceTo(wrist.p) < upperLength + foreLength - 0.005, `locked elbow at ${label}`);
    assert(hock.p.distanceTo(foot.p) > 0.48, `collapsed hock at ${label}`);
    assert(paw.p.distanceTo(foot.p) > 0.46, `paws collide at ${label}`);
    if (moving) {
      assert(Math.abs(haunch.p.distanceTo(knee.p) - thighLength) < 1e-7, `thigh length at ${label}`);
      assert(Math.abs(knee.p.distanceTo(hock.p) - shinLength) < 1e-7, `shin length at ${label}`);
    }
    // Verify heel stays seated in thigh ellipsoid and boot stays attached to heel.
    const local = haunch.worldToLocal(vertex.copy(hock.p));
    assert(thighRadius(local) < 1.02, `detached heel at ${label}`);
    const toe = vertex.set(0, 0, 0.522).applyMatrix4(hock.matrixWorld);
    assert(toe.distanceTo(foot.p) < 0.12, `detached boot at ${label}`);
    for (const b of tail) assert(b.p.distanceTo(foot.p) > 0.41, `tail hits foot at ${label}`);
  }
  if (moving) {
    assert(Math.abs(tail[0].p.y - hips.p.y - tailHeight) < 1e-8, `tail root drifts at ${label}`);
  }
  for (let i = 1; i <= tailCount; i++) {
    assert(
      Math.abs(tail[i].p.distanceTo(tail[i - 1].p) - tailLength / tailCount) < 1e-8,
      `tail length at ${label}`,
    );
  }
  assert(head.p.distanceTo(chest.p) < 0.7, `head detached from chest at ${label}`);
}

// 1. Guard invalid clip IDs and non-finite t.
assert.throws(() => desktopWalk(cat, 'fly', 0), RangeError);
assert.throws(() => desktopWalk(cat, 'walk', Number.NaN), RangeError);
assert.throws(() => desktopWalk(cat, 'walk', Number.POSITIVE_INFINITY), RangeError);

// 2. Capture canonical poses and verify every chain seam to tight tolerance.
pose(cat, 0);
const seatedSnap = snapshot();

function snapAt(id, t) {
  desktopWalk(cat, id, t);
  return snapshot();
}

const stand0 = snapAt('stand', 0);
const thighLength = legs[0].haunch.p.distanceTo(legs[0].knee.p);
const shinLength = legs[0].knee.p.distanceTo(legs[0].hock.p);
const tailHeight = tail[0].p.y - hips.p.y;
const stand1 = snapAt('stand', 1);
const walk0 = snapAt('walk', 0);
const walk1 = snapAt('walk', 1);

const seams = [
  ['pose(0) -> rise(0)', seatedSnap, snapAt('rise', 0)],
  ['rise(1) -> stand(0)', snapAt('rise', 1), stand0],
  ['stand(0) -> stand(1)', stand0, stand1],
  ['stand(1) -> start(0)', stand1, snapAt('start', 0)],
  ['start(1) -> walk(0)', snapAt('start', 1), walk0],
  ['walk(1) -> walk(0)', walk1, walk0],
  ['walk(1) -> stop(0)', walk1, snapAt('stop', 0)],
  ['stop(1) -> stand(0)', snapAt('stop', 1), stand0],
  ['stand(1) -> sit(0)', stand1, snapAt('sit', 0)],
  ['sit(1) -> pose(0)', snapAt('sit', 1), seatedSnap],
  ['stand(1) -> stretch(0)', stand1, snapAt('stretch', 0)],
  ['stretch(1) -> stand(0)', snapAt('stretch', 1), stand0],
];
for (const [name, a, b] of seams) {
  const diff = compareSnapshots(a, b);
  assert(diff < 1e-12, `seam break at ${name}: max diff = ${diff}`);
}

// A hind leg wears its sock whenever it stands, and tucks it away to sit.
for (const id of ['start', 'walk', 'stop', 'stretch']) {
  for (let i = 0; i <= 80; i++) {
    desktopWalk(cat, id, i / 80);
    assert(legs.every((leg) => unfolded(leg) === 0.16), `bare ankle at ${id} ${i}`);
  }
}
pose(cat, 0);
assert(legs.every((leg) => unfolded(leg) === 0), 'sock shows while sitting');

// An interrupted step may arrive at any of the resident's gait samples.
// Check all the paths into the smaller bank of recovery poses as well as
// the exact frame where the planted pair hands off to the reaching pair.
for (const [id, count] of Object.entries(plants)) {
  const gait = id.slice(5).toLowerCase();
  const samples = gait === 'walk' ? 80 : 40;
  const entries = count / plantSamples;
  for (let i = 0; i < count; i++) {
    desktopPlant(cat, id, i);
    checkAnatomy(id + '/' + i, true);
    checkSurfaces(id + '/' + i, true);
  }
  for (let i = 0; i <= samples; i++) {
    const t = i / samples;
    desktopWalk(cat, gait, t);
    const entry = Math.min(entries - 1, Math.floor(t * entries));
    let before = paws.map(b => b.p.clone());
    for (let j = 0; j <= plantSamples; j++) {
      if (j === plantSamples) desktopWalk(cat, 'stand', 0);
      else desktopPlant(cat, id, entry * plantSamples + j);
      const now = paws.map(b => b.p.clone());
      for (const [p, toe] of now.entries()) {
        const delta = toe.clone().sub(before[p]);
        const dx = delta.x * Math.cos(AZIMUTH) - delta.z * Math.sin(AZIMUTH);
        assert(Math.hypot(dx, delta.y) * SCALE < 2.1, [id, i, j, p, 'abrupt step']);
        if (j && toe.y <= PAW_Y + 1e-8 && before[p].y <= PAW_Y + 1e-8) {
          assert(delta.length() < 1e-6, [id, i, j, p, 'slip']);
        }
      }
      before = now;
    }
  }
}

// 3. Verify random-access determinism after arbitrary external poses.
for (const id of desktopWalkClips) {
  for (const t of [0, 0.17, 0.5, 0.83, 1]) {
    desktopWalk(cat, id, t);
    const expected = snapshot();
    pose(cat, 273);
    walkPose(cat, 211);
    stretchPose(cat, 155);
    desktopWalk(cat, id, t);
    assert.equal(compareSnapshots(snapshot(), expected), 0, `non-deterministic ${id}@${t}`);
  }
}

// 4. Verify C1 smoothness at walk loop wrap and all rest/gait seams.
const eps = 1e-4;
function boneVelocity(id, t0, t1) {
  desktopWalk(cat, id, t0);
  const a = captureBones();
  desktopWalk(cat, id, t1);
  const b = captureBones();
  const dt = t1 - t0;
  return a.map((bone, i) => b[i].p.clone().sub(bone.p).divideScalar(dt));
}
const walkVelIn = boneVelocity('walk', 1 - eps, 1);
const walkVelOut = boneVelocity('walk', 0, eps);
const maxLoopVelDiff = Math.max(...walkVelIn.map((v, i) => v.distanceTo(walkVelOut[i])));
assert(maxLoopVelDiff < 0.05, `walk loop velocity kink: ${maxLoopVelDiff}`);

// start(1)->walk(0) and walk(1)->stop(0) share exact phase-space tangents.
const startVelEnd = boneVelocity('start', 1 - eps, 1);
const stopVelStart = boneVelocity('stop', 0, eps);
const startRatio = 0.5;
const stopRatio = 0.5;
const maxStartTangentDiff = Math.max(
  ...startVelEnd.map((v, i) => v.distanceTo(walkVelOut[i].clone().multiplyScalar(startRatio))),
);
const maxStopTangentDiff = Math.max(
  ...stopVelStart.map((v, i) => v.distanceTo(walkVelIn[i].clone().multiplyScalar(stopRatio))),
);
assert(maxStartTangentDiff < 0.05, `start->walk tangent kink: ${maxStartTangentDiff}`);
assert(maxStopTangentDiff < 0.05, `walk->stop tangent kink: ${maxStopTangentDiff}`);

// Rest and stand boundary velocities vanish smoothly (C1 rest joins).
for (const [label, id, t0, t1] of [
  ['rise(0)', 'rise', 0, eps],
  ['rise(1)', 'rise', 1 - eps, 1],
  ['stand(0)', 'stand', 0, eps],
  ['stand(1)', 'stand', 1 - eps, 1],
  ['start(0)', 'start', 0, eps],
  ['stop(1)', 'stop', 1 - eps, 1],
  ['sit(0)', 'sit', 0, eps],
  ['sit(1)', 'sit', 1 - eps, 1],
  ['stretch(0)', 'stretch', 0, eps],
  ['stretch(1)', 'stretch', 1 - eps, 1],
]) {
  const peak = Math.max(...boneVelocity(id, t0, t1).map((v) => v.length()));
  assert(peak < 0.01, `non-zero rest velocity at ${label}: ${peak}`);
}

// 5. Dense sweep over all 7 clips checking anatomy, surfaces, smoothness, slip, and bow.
const STEPS = process.argv.includes('--subframes') ? 240 : 120;
const screenXPt = (p) => SCALE * (p.x * Math.cos(AZIMUTH) - p.z * Math.sin(AZIMUTH));
const summary = {};

for (const id of desktopWalkClips) {
  let prev = null;
  const moving = ['start', 'walk', 'stop'].includes(id);
  let threePaws = 0;
  let prevVel = null;
  let maxStep = 0;
  let maxTurn = 0;
  let maxVelJump = 0;
  let maxSlipPt = 0;
  let minSupportY = Infinity;
  let maxSupportY = -Infinity;
  let stretchBowSamples = 0;
  const stance = new Map();
  const stepCounts = new Map(paws.map((p) => [p, 0]));

  for (let i = 0; i <= STEPS; i++) {
    const t = i / STEPS;
    const label = `${id}@${t.toFixed(4)}`;
    desktopWalk(cat, id, t);
    checkAnatomy(label, moving);
    if (paws.filter((paw) => paw.p.y <= PAW_Y + 1e-9).length >= 3) threePaws++;
    // Run full deformed-vertex surface check across the entire clip.
    if (i % (STEPS >= 240 ? 4 : 2) === 0 || i === STEPS) checkSurfaces(label, moving);

    const lowestPaw = Math.min(...paws.map((p) => p.p.y));
    minSupportY = Math.min(minSupportY, lowestPaw);
    maxSupportY = Math.max(maxSupportY, lowestPaw);

    const cur = captureBones();
    if (prev) {
      const { maxP, maxQ } = compareBones(prev, cur);
      maxStep = Math.max(maxStep, maxP * STEPS);
      maxTurn = Math.max(maxTurn, maxQ * STEPS);
      const curVel = cur.map((b, j) => b.p.clone().sub(prev[j].p).multiplyScalar(STEPS));
      if (prevVel) {
        for (let j = 0; j < curVel.length; j++) {
          maxVelJump = Math.max(maxVelJump, curVel[j].distanceTo(prevVel[j]));
        }
      }
      prevVel = curVel;
    }
    prev = cur;

    for (const paw of paws) {
      const contact = stance.get(paw);
      if (paw.p.y > PAW_Y + 1e-9) {
        if (contact) stepCounts.set(paw, stepCounts.get(paw) + 1);
        stance.delete(paw);
      } else {
        const deskX = travel(id, t) + screenXPt(paw.p);
        if (contact) {
          if (moving) {
            maxSlipPt = Math.max(maxSlipPt, Math.abs(deskX - contact.deskX));
          } else if (id === 'stand' || id === 'rise' || id === 'sit' || id === 'stretch') {
            const worldSlipPt = SCALE * paw.p.distanceTo(contact.p);
            maxSlipPt = Math.max(maxSlipPt, worldSlipPt);
          }
          assert(paw.q.angleTo(contact.q) < 1e-6, `planted sole twists at ${label}`);
        } else {
          stance.set(paw, { p: paw.p.clone(), q: paw.q.clone(), deskX });
        }
      }
    }

    if (id === 'stretch' && hips.p.y - chest.p.y > 0.45 && head.p.y < 0.95) {
      assert(hips.p.y > lumbar.p.y && lumbar.p.y > ribs.p.y && ribs.p.y > chest.p.y);
      assert(tail.at(-1).p.y > 1.9, `stretch tail not raised at ${label}`);
      assert(cat.eyes.flat().every((e) => e.morphTargetInfluences[1] > 0.95), `stretch eyes open at ${label}`);
      assert(cat.mouth.morphTargetInfluences[0] > 0.9, `stretch missing smile at ${label}`);
      stretchBowSamples++;
    }
  }

  assert(maxSupportY <= MAX_SUPPORT_Y, `${id} support exceeded bound: ${maxSupportY}`);
  assert(maxSlipPt < 1e-6, `${id} planted-foot slip too large: ${maxSlipPt} pt`);
  if (id === 'walk') {
    assert(threePaws / STEPS > 0.36, 'insufficient time on three supporting paws');
    // 2 full stride cycles => every paw takes exactly 2 steps in t in [0, 1].
    for (const paw of paws) {
      assert.equal(stepCounts.get(paw), 2, `walk expected 2 full strides for ${paw.name}, got ${stepCounts.get(paw)}`);
    }
  }
  if (id === 'stretch') {
    assert(stretchBowSamples >= Math.floor(STEPS * 0.12), `stretch bow too brief: ${stretchBowSamples}`);
  }
  // Measure the three gait segments per second. Each end is half as long
  // as the loop and a normalized derivative alone hides rushed transitions.
  const seconds = { start: 0.667, walk: 1.334, stop: 0.667 }[id] ?? 1;
  const stepLimit = id === 'stretch' ? 9 : 5.5;
  const turnLimit = id === 'stretch' ? 18 : 8;
  assert(
    maxStep / seconds < stepLimit && maxTurn / seconds < turnLimit && maxVelJump / seconds < 3,
    `${id} discontinuous motion: step=${maxStep}, turn=${maxTurn}, velJump=${maxVelJump}`,
  );

  summary[id] = {
    maxSupportY: +maxSupportY.toFixed(4),
    maxSlipPt: +maxSlipPt.toFixed(6),
    maxStepRate: +(maxStep / seconds).toFixed(3),
    maxTurnRate: +(maxTurn / seconds).toFixed(3),
    maxVelJump: +(maxVelJump / seconds).toFixed(3),
    steps: id === 'walk' ? Object.fromEntries(paws.map((p) => [p.name, stepCounts.get(p)])) : undefined,
  };
}

// 6. Verify projected 2-stride distance agrees with the desktop schedule.
const projectedWalkPt = 2 * desktopWalkStride * Math.sin(-AZIMUTH) * SCALE;
assert(Math.abs(projectedWalkPt - WALK_DISTANCE_PT) < 1e-12, `projected walk pt = ${projectedWalkPt}`);

console.log({
  stride: +desktopWalkStride.toFixed(6),
  projectedWalkPt: +projectedWalkPt.toFixed(6),
  seamsChecked: seams.length,
  maxLoopVelDiff: +maxLoopVelDiff.toExponential(2),
  maxStartTangentDiff: +maxStartTangentDiff.toExponential(2),
  maxStopTangentDiff: +maxStopTangentDiff.toExponential(2),
  clips: summary,
});
