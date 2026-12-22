import assert from 'node:assert/strict';
import * as T from 'three';
import { createKitten } from '../model.js';
import { coats } from '../coats.js';
import { foreLength, pose, tailCount, tailLength, upperLength } from '../motion.js';
import { affectionPose } from '../affection.js';
import { shakePose } from '../shake.js';
import { desktopStartle } from '../desktop-startle.js';
import { rad, v } from '../shape.js';

const WIDTH = 224;
const HEIGHT = 144;
const FLOOR = 110;
const SCALE = 36;
const EL = 2;
const AZ = -63;
const PAW_Y = 0.1173;
const NORMAL_SEC = 0.92;
const REDUCED_SEC = 0.76;

function desktopCamera() {
  const camera = new T.OrthographicCamera();
  const h = HEIGHT / SCALE;
  const ratio = WIDTH / HEIGHT;
  Object.assign(camera, {
    left: (-h * ratio) / 2,
    right: (h * ratio) / 2,
    top: h / 2,
    bottom: -h / 2,
    near: 0.05,
    far: 40,
  });
  camera.updateProjectionMatrix();
  const focus = (FLOOR - HEIGHT / 2) / (SCALE * Math.cos(EL * rad));
  const target = v(0, focus, 0);
  camera.position
    .set(
      Math.sin(AZ * rad) * Math.cos(EL * rad),
      Math.sin(EL * rad),
      Math.cos(AZ * rad) * Math.cos(EL * rad),
    )
    .multiplyScalar(12)
    .add(target);
  camera.lookAt(target);
  camera.updateMatrixWorld(true);
  return camera;
}

const camera = desktopCamera();
const cat = createKitten();
pose(cat, 0);

const { hips, chest, neck, head, ears, bell, legs, tail } = cat.joint;
const meshByName = (name) => cat.root.getObjectByName(name);
const rootMatrix = cat.root.matrix.clone();
const seek = cat.seek;
const restHeadP = head.p.clone();
const restHeadQ = head.q.clone();
const restChestP = chest.p.clone();
const restHeadNeckDist = head.p.distanceTo(neck.p);
const restEarQ = ears.map((b) => b.quaternion.clone());
const restEarSockets = ears.map((b) => b.position.clone());
const restBellOffset = bell.position.clone();
const restTailMidP = tail[11].p.clone();
const restTailTipP = tail[tailCount].p.clone();
const restGaze = cat.gaze.map((g) => g.clone());
const restWrists = legs.map(({ wrist }) => wrist.p.clone());
const restPawOffsets = legs.map(({ wrist, paw }) => wrist.p.distanceTo(paw.p));
const restLinks = legs.flatMap(({ haunch, knee, hock, foot }) => [
  [haunch, knee, haunch.p.distanceTo(knee.p)],
  [knee, hock, knee.p.distanceTo(hock.p)],
  [hock, foot, hock.p.distanceTo(foot.p)],
]);

const planted = [
  hips,
  ...legs.flatMap(({ paw, haunch, knee, hock, foot }) => [paw, haunch, knee, hock, foot]),
  ...tail.slice(0, 6),
];
const plantedRest = planted.map((b) => b.matrixWorld.clone());
const paws = legs.flatMap(({ paw, foot }) => [paw, foot]);

const surfaces = [];
cat.root.traverse((obj) => {
  if (obj.isMesh && obj.visible) surfaces.push(obj);
});
const collar = meshByName('Mint');
const bail = meshByName('Bail');
const bellBody = meshByName('BellBody');
const rim = meshByName('BellRim').geometry.parameters;
const bellRadius = rim.radius + rim.tube;
const right = v(Math.cos(AZ * rad), 0, -Math.sin(AZ * rad));
const restLook = v(0, 0, 1).applyQuaternion(restHeadQ);

const pt = v();
const bellCenter = v();

function snapshot(target = cat) {
  return [
    ...target.bones.flatMap((b) => b.matrixWorld.toArray()),
    ...target.rig.boneMatrices,
    ...target.gaze.flatMap((g) => g.toArray()),
    ...target.whiskers.flat().flatMap((w) => w.quaternion.toArray()),
    ...[target.mouth, ...target.eyes.flat()].flatMap((o) => [...o.position, ...o.morphTargetInfluences]),
  ];
}

function maxDiff(a, b) {
  assert.equal(a.length, b.length);
  let best = 0;
  for (let i = 0; i < a.length; i++) {
    const d = Math.abs(a[i] - b[i]);
    assert(Number.isFinite(d), `non-finite diff at ${i}`);
    if (d > best) best = d;
  }
  return best;
}

const canonicalSnap = snapshot();

// 1. Input validation.
assert.throws(() => desktopStartle(cat, Number.NaN), RangeError);
assert.throws(() => desktopStartle(cat, Number.POSITIVE_INFINITY), RangeError);
assert.throws(() => desktopStartle(cat, Number.NEGATIVE_INFINITY), RangeError);
assert.throws(() => desktopStartle(cat, Number.NaN, true), RangeError);

// 2. Exact canonical endpoints (u = 0, u = 1, and out-of-range clamped values) in both modes.
for (const reduced of [false, true]) {
  for (const u of [-0.5, 0, 1, 1.5]) {
    pose(cat, 232);
    desktopStartle(cat, u, reduced);
    assert.equal(maxDiff(snapshot(), canonicalSnap), 0, `endpoint mismatch reduced=${reduced} u=${u}`);
  }
}

// 3. Stateless repeatability across arbitrary dirty states and default reduced=false.
for (const reduced of [false, true]) {
  for (const u of [0.06, 0.18, 0.34, 0.55, 0.72, 0.88]) {
    desktopStartle(cat, u, reduced);
    const expected = snapshot();
    pose(cat, 232);
    affectionPose(cat, { time: 2.3, aimX: -0.7, aimY: 0.4, pet: 0.6, side: -1 });
    shakePose(cat, 41);
    desktopStartle(cat, 0.42, !reduced);
    if (!reduced) {
      desktopStartle(cat, u);
      assert.equal(maxDiff(snapshot(), expected), 0, `default reduced arg mismatch u=${u}`);
    }
    desktopStartle(cat, u, reduced);
    assert.equal(maxDiff(snapshot(), expected), 0, `non-deterministic reduced=${reduced} u=${u}`);
  }
}

// 4. C1 smooth rest boundaries at u = 0 and u = 1.
const eps = 1e-4;
for (const reduced of [false, true]) {
  for (const [label, u0, u1] of [
    ['start', 0, eps],
    ['end', 1 - eps, 1],
  ]) {
    desktopStartle(cat, u0, reduced);
    const a = cat.bones.map((b) => b.p.clone());
    desktopStartle(cat, u1, reduced);
    const b = cat.bones.map((bone) => bone.p.clone());
    const peakVel = Math.max(...a.map((p0, i) => b[i].distanceTo(p0) / eps));
    assert(peakVel < 0.01, `non-zero boundary velocity at ${label} reduced=${reduced}: ${peakVel}`);
  }
}

function checkSurfaces(label, bounds) {
  bellBody.getWorldPosition(bellCenter);
  const toBand = collar.matrixWorld.clone().invert();
  const { height, radiusTop, radiusBottom } = collar.geometry.parameters;
  let inside = false;
  let outside = false;
  let minBellGap = Infinity;
  let minFloorY = Infinity;

  for (const obj of surfaces) {
    const pos = obj.geometry.attributes.position;
    const sleeve = obj.name.startsWith('Sleeve');
    const boot = obj.name.startsWith('RearBoot');
    let bottom = Infinity;
    let pad = Infinity;
    let gap = Infinity;

    for (let i = 0; i < pos.count; i++) {
      obj.getVertexPosition(i, pt).applyMatrix4(obj.matrixWorld);
      bottom = Math.min(bottom, pt.y);
      minFloorY = Math.min(minFloorY, pt.y);
      if (boot || (sleeve && pos.getZ(i) >= upperLength + foreLength)) pad = Math.min(pad, pt.y);
      if (obj.parent !== bell) gap = Math.min(gap, pt.distanceToSquared(bellCenter));

      if (obj === bail) {
        const local = pt.clone().applyMatrix4(toBand);
        const t = local.y / height + 0.5;
        if (t >= 0 && t <= 1) {
          if (Math.hypot(local.x, local.z) < radiusBottom + (radiusTop - radiusBottom) * t) inside = true;
          else outside = true;
        }
      }

      if (obj.name === 'Ginger') {
        assert(pt.distanceToSquared(bell.p) > 0.063 ** 2, `chin hits bail at ${label}`);
        const local = pt.clone().applyMatrix4(toBand);
        const r2 = local.x ** 2 + local.z ** 2;
        if (r2 > 0.435 ** 2 && r2 < 0.478 ** 2) {
          assert(local.y > 0.034, `cheek hits collar (y=${local.y.toFixed(4)}) at ${label}`);
        }
      }

      if (obj.name === 'Plume' && pos.getZ(i) > 0.6) {
        assert(pt.distanceToSquared(hips.p) > 0.8 ** 2, `tail hits rump at ${label}`);
        for (const { haunch, foot } of legs) {
          assert(pt.distanceToSquared(haunch.p) > 0.56 ** 2, `tail hits haunch at ${label}`);
          assert(pt.distanceToSquared(foot.p) > 0.41 ** 2, `tail hits foot at ${label}`);
        }
      }

      // Desktop 224x144 framing check (36 px/unit, az=-63, el=2, floor=110).
      pt.project(camera);
      const px = ((pt.x + 1) * WIDTH) / 2;
      const py = ((1 - pt.y) * HEIGHT) / 2;
      bounds.minX = Math.min(bounds.minX, px);
      bounds.maxX = Math.max(bounds.maxX, px);
      bounds.minY = Math.min(bounds.minY, py);
      bounds.maxY = Math.max(bounds.maxY, py);
      assert(
        px >= 2 && px < WIDTH - 2 && py >= 2 && py < HEIGHT - 2,
        `${obj.name} clipped frame (${px.toFixed(1)}, ${py.toFixed(1)}) at ${label}`,
      );
    }

    assert(bottom >= -1e-6, `${obj.name} sank below floor (${bottom}) at ${label}`);
    if (sleeve || boot) assert(pad < 1e-6, `${obj.name} lifted (${pad}) at ${label}`);
    if (obj.parent !== bell) {
      minBellGap = Math.min(minBellGap, Math.sqrt(gap) - bellRadius);
      assert(minBellGap > 0, `bell touches ${obj.name} (gap=${minBellGap.toFixed(5)}) at ${label}`);
    }
  }
  assert(inside && outside, `bail detached from collar at ${label}`);
  return { minBellGap, minFloorY };
}

// 5. Dense sweep over normal (920 ms) and reduced (760 ms) modes.
const STEPS = process.argv.includes('--subframes') ? 240 : 120;
const summary = {};

for (const reduced of [false, true]) {
  const mode = reduced ? 'reduced' : 'normal';
  const durationSec = reduced ? REDUCED_SEC : NORMAL_SEC;
  const bounds = { minX: Infinity, maxX: -Infinity, minY: Infinity, maxY: -Infinity };

  let prevP = null;
  let prevQ = null;
  let prevVel = null;
  let maxSpeed = 0;
  let maxAngSpeed = 0;
  let maxAccel = 0;
  let minBellGap = Infinity;
  let minFloorY = Infinity;
  let minElbowMargin = Infinity;

  let maxChestRecoil = 0;
  let chestRecoilPeakU = 0;
  let maxHeadDisp = 0;
  let maxHeadTurn = 0;
  let maxLookRight = 0;
  let maxEarAngle = 0;
  let earPeakU = 0;
  let maxTailMidDisp = 0;
  let tailMidPeakU = 0;
  let maxTailTipDisp = 0;
  let tailTipPeakU = 0;
  let maxGazeDelta = 0;
  let maxShut = 0;
  let maxDrowsy = 0;
  let blinkFirstU = null;
  let blinkLastU = null;
  let wideAtRecoilPeak = false;

  for (let i = 0; i <= STEPS; i++) {
    const u = i / STEPS;
    const label = `${mode}@${u.toFixed(4)}`;
    desktopStartle(cat, u, reduced);

    assert.equal(cat.seek, seek);
    assert(cat.root.matrix.equals(rootMatrix), `root moved at ${label}`);

    // Bone sync, finiteness, and unit quaternions.
    for (const b of cat.bones) {
      for (const n of [...b.p.toArray(), ...b.q.toArray(), ...b.matrixWorld.elements]) {
        assert(Number.isFinite(n), `non-finite ${b.name} at ${label}`);
      }
      assert(b.getWorldPosition(pt).distanceTo(b.p) < 1e-8, `syncBones ${b.name} at ${label}`);
      assert(Math.abs(b.q.length() - 1) < 1e-8, `unit quat ${b.name} at ${label}`);
    }

    // Planted bones remain strictly fixed.
    for (const [k, b] of planted.entries()) {
      assert(
        b.matrixWorld.elements.every((x, j) => Math.abs(x - plantedRest[k].elements[j]) < 1e-8),
        `${b.name} shifted at ${label}`,
      );
    }
    for (const paw of paws) {
      assert(Math.abs(paw.p.y - PAW_Y) < 1e-8, `${paw.name} lifted at ${label}`);
    }

    // Arm IK, wrist anchoring, elbow lock margin, hind links, tail lengths.
    for (const [k, { shoulder, elbow, wrist, paw, haunch, hock }] of legs.entries()) {
      assert(wrist.p.distanceTo(restWrists[k]) < 1e-8, `wrist shifted at ${label}`);
      assert(Math.abs(shoulder.p.distanceTo(elbow.p) - upperLength) < 1e-7, `upper arm length at ${label}`);
      assert(Math.abs(elbow.p.distanceTo(wrist.p) - foreLength) < 1e-7, `forearm length at ${label}`);
      assert(Math.abs(wrist.p.distanceTo(paw.p) - restPawOffsets[k]) < 1e-7, `paw offset at ${label}`);
      const elbowMargin = upperLength + foreLength - shoulder.p.distanceTo(wrist.p);
      minElbowMargin = Math.min(minElbowMargin, elbowMargin);
      assert(elbowMargin > 0.02, `locked elbow (margin=${elbowMargin.toFixed(4)}) at ${label}`);
      const local = haunch.worldToLocal(pt.copy(hock.p));
      const h = local.y / 0.52;
      assert(Math.hypot(local.x / 0.32, h, (local.z + 0.037 * h) / 0.517) < 1.0, `detached heel at ${label}`);
    }
    for (const [a, b, len] of restLinks) {
      assert(Math.abs(a.p.distanceTo(b.p) - len) < 1e-8, `hind link length at ${label}`);
    }
    for (let k = 1; k <= tailCount; k++) {
      assert(
        Math.abs(tail[k].p.distanceTo(tail[k - 1].p) - tailLength / tailCount) < 1e-8,
        `tail segment ${k} length at ${label}`,
      );
    }

    // Ear, bell, and neck/head attachment checks.
    for (const [k, ear] of ears.entries()) {
      assert(ear.position.distanceTo(restEarSockets[k]) < 1e-8, `ear socket ${k} at ${label}`);
    }
    assert(bell.position.distanceTo(restBellOffset) < 1e-8, `bell socket at ${label}`);
    assert(head.p.distanceTo(chest.p) < 0.7, `head detached from chest at ${label}`);
    const headNeckDist = head.p.distanceTo(neck.p);
    assert(
      Math.abs(headNeckDist - restHeadNeckDist) < 0.05,
      `head-neck gap drifted (${headNeckDist.toFixed(4)} vs ${restHeadNeckDist.toFixed(4)}) at ${label}`,
    );

    // Eyes, gaze, mouth, whiskers bounds.
    const smile = cat.mouth.morphTargetInfluences[0];
    assert(Number.isFinite(smile) && smile >= 0 && smile <= 1, `mouth weight ${smile} at ${label}`);
    for (const w of cat.whiskers.flat()) {
      for (const n of w.quaternion.toArray()) assert(Number.isFinite(n), `whisker NaN at ${label}`);
    }
    for (let k = 0; k < 2; k++) {
      const g = cat.gaze[k];
      assert(Number.isFinite(g.x) && Number.isFinite(g.y) && g.length() < 0.072, `gaze bound at ${label}`);
      maxGazeDelta = Math.max(maxGazeDelta, g.distanceTo(restGaze[k]));
      for (const eye of cat.eyes[k]) {
        const [drowsy, shut] = eye.morphTargetInfluences;
        assert(
          Number.isFinite(drowsy) && Number.isFinite(shut) && drowsy >= 0 && shut >= 0 && drowsy + shut <= 1.000001,
          `eye morph bounds at ${label}`,
        );
        maxDrowsy = Math.max(maxDrowsy, drowsy);
        maxShut = Math.max(maxShut, shut);
      }
    }
    const bothShut = cat.eyes[0][0].morphTargetInfluences[1] > 0.9 && cat.eyes[1][0].morphTargetInfluences[1] > 0.9;
    if (bothShut) {
      if (blinkFirstU === null) blinkFirstU = u;
      blinkLastU = u;
    }

    // Track choreography peaks and delays.
    const chestRecoil = restChestP.z - chest.p.z;
    if (chestRecoil > maxChestRecoil) {
      maxChestRecoil = chestRecoil;
      chestRecoilPeakU = u;
      wideAtRecoilPeak =
        cat.eyes[0][0].morphTargetInfluences[0] < 0.05 && cat.eyes[0][0].morphTargetInfluences[1] < 0.05;
    }
    maxHeadDisp = Math.max(maxHeadDisp, head.p.distanceTo(restHeadP));
    maxHeadTurn = Math.max(maxHeadTurn, head.q.angleTo(restHeadQ));
    const lookDelta = v(0, 0, 1).applyQuaternion(head.q).dot(right) - restLook.dot(right);
    maxLookRight = Math.max(maxLookRight, lookDelta);

    const earAngle = Math.max(
      ears[0].quaternion.angleTo(restEarQ[0]),
      ears[1].quaternion.angleTo(restEarQ[1]),
    );
    if (earAngle > maxEarAngle) {
      maxEarAngle = earAngle;
      earPeakU = u;
    }
    const tailMidDisp = tail[11].p.distanceTo(restTailMidP);
    if (tailMidDisp > maxTailMidDisp) {
      maxTailMidDisp = tailMidDisp;
      tailMidPeakU = u;
    }
    const tailTipDisp = tail[tailCount].p.distanceTo(restTailTipP);
    if (tailTipDisp > maxTailTipDisp) {
      maxTailTipDisp = tailTipDisp;
      tailTipPeakU = u;
    }

    // Velocities & accelerations in real-time units (per second).
    const curP = cat.bones.map((b) => b.p.clone());
    const curQ = cat.bones.map((b) => b.q.clone());
    if (prevP) {
      const dt = durationSec / STEPS;
      const vel = curP.map((p, k) => p.clone().sub(prevP[k]).divideScalar(dt));
      for (let k = 0; k < curP.length; k++) {
        maxSpeed = Math.max(maxSpeed, vel[k].length());
        maxAngSpeed = Math.max(maxAngSpeed, curQ[k].angleTo(prevQ[k]) / dt);
        if (prevVel) {
          maxAccel = Math.max(maxAccel, vel[k].distanceTo(prevVel[k]) / dt);
        }
      }
      prevVel = vel;
    }
    prevP = curP;
    prevQ = curQ;

    // Deformed mesh surface & framing checks (every 2 steps + endpoints).
    if (i % (STEPS >= 240 ? 4 : 2) === 0 || i === STEPS) {
      const surf = checkSurfaces(label, bounds);
      minBellGap = Math.min(minBellGap, surf.minBellGap);
      minFloorY = Math.min(minFloorY, surf.minFloorY);
    }
  }

  summary[mode] = {
    bounds: {
      x: [+bounds.minX.toFixed(1), +bounds.maxX.toFixed(1)],
      y: [+bounds.minY.toFixed(1), +bounds.maxY.toFixed(1)],
    },
    minBellGap: +minBellGap.toFixed(5),
    minFloorY: +minFloorY.toFixed(5),
    minElbowMargin: +minElbowMargin.toFixed(4),
    maxChestRecoil: +maxChestRecoil.toFixed(4),
    chestRecoilPeakU: +chestRecoilPeakU.toFixed(3),
    maxHeadDisp: +maxHeadDisp.toFixed(4),
    maxHeadTurn: +maxHeadTurn.toFixed(4),
    maxLookRight: +maxLookRight.toFixed(4),
    maxEarAngle: +maxEarAngle.toFixed(4),
    earPeakU: +earPeakU.toFixed(3),
    maxTailMidDisp: +maxTailMidDisp.toFixed(4),
    tailMidPeakU: +tailMidPeakU.toFixed(3),
    maxTailTipDisp: +maxTailTipDisp.toFixed(4),
    tailTipPeakU: +tailTipPeakU.toFixed(3),
    maxGazeDelta: +maxGazeDelta.toFixed(4),
    maxDrowsy: +maxDrowsy.toFixed(3),
    maxShut: +maxShut.toFixed(3),
    blinkSpanU: blinkFirstU === null ? null : [+blinkFirstU.toFixed(3), +blinkLastU.toFixed(3)],
    wideAtRecoilPeak,
    maxSpeed: +maxSpeed.toFixed(3),
    maxAngSpeed: +maxAngSpeed.toFixed(3),
    maxAccel: +maxAccel.toFixed(2),
  };
}

// 6. Behavioral assertions for Normal (920 ms) and Reduced (760 ms).
const N = summary.normal;
const R = summary.reduced;

// Normal: lively recoil, alert turn toward approaching ball, brief blink, delayed ears & tail.
assert(N.maxChestRecoil > 0.08 && N.maxChestRecoil < 0.2, `normal chest recoil: ${N.maxChestRecoil}`);
assert(N.maxLookRight > 0.12, `normal should turn toward approaching ball: ${N.maxLookRight}`);
assert(N.wideAtRecoilPeak, 'normal eyes should stay wide open at startle recoil peak');
assert(N.maxShut > 0.98 && N.blinkSpanU !== null, 'normal should include a brief full blink');
assert(
  N.blinkSpanU[0] > 0.55 && N.blinkSpanU[1] < 0.88 && N.blinkSpanU[1] - N.blinkSpanU[0] < 0.15,
  `normal blink should be brief during recovery: ${JSON.stringify(N.blinkSpanU)}`,
);
assert(N.maxEarAngle > 0.3, `normal ear reaction too small: ${N.maxEarAngle}`);
assert(
  N.earPeakU > N.chestRecoilPeakU,
  `normal ears should lag body recoil: ear=${N.earPeakU}, chest=${N.chestRecoilPeakU}`,
);
assert(N.maxTailTipDisp > 0.15, `normal tail tip reaction too small: ${N.maxTailTipDisp}`);
assert(
  N.tailTipPeakU > N.chestRecoilPeakU && N.tailTipPeakU >= N.tailMidPeakU,
  `normal tail tip should lag body & mid-tail: chest=${N.chestRecoilPeakU}, mid=${N.tailMidPeakU}, tip=${N.tailTipPeakU}`,
);
assert(N.maxSpeed < 4.0 && N.maxAngSpeed < 10.0 && N.maxAccel < 85, `normal motion too jerky: speed=${N.maxSpeed}, ang=${N.maxAngSpeed}, accel=${N.maxAccel}`);

// Reduced: subtle reaction (< 50% of normal), gentle lag, and calm eyes (no full blink flash, gentle gaze).
assert(R.maxChestRecoil > 0.015 && R.maxChestRecoil < N.maxChestRecoil * 0.45, `reduced recoil: ${R.maxChestRecoil}`);
assert(R.maxHeadDisp > 0.02 && R.maxHeadDisp < N.maxHeadDisp * 0.45, `reduced head disp: ${R.maxHeadDisp}`);
assert(R.maxHeadTurn < N.maxHeadTurn * 0.5, `reduced head turn: ${R.maxHeadTurn}`);
assert(R.maxEarAngle > 0.08 && R.maxEarAngle < N.maxEarAngle * 0.45, `reduced ear angle: ${R.maxEarAngle}`);
assert(R.earPeakU > R.chestRecoilPeakU, `reduced ears should lag body: ear=${R.earPeakU}, chest=${R.chestRecoilPeakU}`);
assert(R.maxTailTipDisp > 0.03 && R.maxTailTipDisp < N.maxTailTipDisp * 0.45, `reduced tail tip: ${R.maxTailTipDisp}`);
assert(R.tailTipPeakU > R.chestRecoilPeakU, `reduced tail should lag body: tip=${R.tailTipPeakU}, chest=${R.chestRecoilPeakU}`);
assert.equal(R.maxShut, 0, `reduced eyes should stay calm without full blink: maxShut=${R.maxShut}`);
assert(R.maxDrowsy > 0.2 && R.maxDrowsy < 0.7, `reduced calm lid soften: ${R.maxDrowsy}`);
assert(R.maxGazeDelta < N.maxGazeDelta * 0.5, `reduced gaze should stay calm: ${R.maxGazeDelta}`);
assert(R.maxSpeed < N.maxSpeed * 0.35, `reduced motion speed should be calm: ${R.maxSpeed}`);

// 7. All four coats produce valid poses and exact endpoints.
for (const coat of Object.keys(coats)) {
  const c = createKitten(coat);
  pose(c, 0);
  const rest = snapshot(c);
  desktopStartle(c, 0.22, false);
  desktopStartle(c, 0.5, true);
  desktopStartle(c, 1, false);
  assert.equal(maxDiff(snapshot(c), rest), 0, `${coat} endpoint mismatch`);
}

console.dir({ seams: 'exact-zero', steps: STEPS, ...summary }, { depth: 4 });
