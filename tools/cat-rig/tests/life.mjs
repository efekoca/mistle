import assert from 'node:assert/strict';
import * as T from 'three';
import { affectionPose } from '../affection.js';
import { coats } from '../coats.js';
import { floor, height, tracks, width } from '../desktop.js';
import { breatheSeated, reactions } from '../desktop-idle.js';
import { plants } from '../desktop-walk.js';
import { clearLife, desktopLife, lifeTracks } from '../life.js';
import { createKitten } from '../model.js';
import { analyzeSwings } from './motion-swings.mjs';
import { createBeatAudits } from './life-beats.mjs';
import { foreLength, pose, tailCount, tailLength, upperLength } from '../motion.js';
import { shakePose } from '../shake.js';
import { rad, v } from '../shape.js';
import { yawnJaw } from '../yawn-jaw.js';
import { yawnPose } from '../yawn-pose.js';

const SCALE = 36, EL = 2, AZ = -63, PAW_Y = 0.1173, SUB = 4;
const EPS = 1e-4;
const MAX_STEP = 0.075; // per 4x subframe (0.30 world units / 30 fps frame)
const MAX_TURN = 0.25; // rad per 4x subframe (catches IK / quaternion flips)
const EXPECTED = [['wash', 229], ['scratch', 133], ['preen', 145], ['watch', 157]];
const CLIPS = EXPECTED.map(([id]) => id);
const GROOM = new Set(['wash', 'preen']);

function makeCamera() {
  const cam = new T.OrthographicCamera();
  const h = height / SCALE, r = width / height;
  Object.assign(cam, { left: -h * r / 2, right: h * r / 2, top: h / 2, bottom: -h / 2, near: 0.05, far: 40 });
  cam.updateProjectionMatrix();
  const focus = (floor - height / 2) / (SCALE * Math.cos(EL * rad));
  const target = v(0, focus, 0);
  cam.position.set(
    Math.sin(AZ * rad) * Math.cos(EL * rad),
    Math.sin(EL * rad),
    Math.cos(AZ * rad) * Math.cos(EL * rad),
  ).multiplyScalar(12).add(target);
  cam.lookAt(target);
  cam.updateMatrixWorld(true);
  return cam;
}

const findMeshes = (root, test) => {
  const out = [];
  root.traverse((o) => { if (o.isMesh && test(o)) out.push(o); });
  return out;
};
const tongueMeshes = (c) => findMeshes(c.joint.head, (o) => o.name === 'GroomingTongue');
const cuffMeshes = (c) => findMeshes(c.root, (o) => o.name.startsWith('ScratchCuff'));

const rigSnap = (c) => [
  ...c.bones.flatMap((b) => b.matrixWorld.toArray()),
  ...c.rig.boneMatrices,
  ...c.gaze.flatMap((g) => g.toArray()),
  ...c.whiskers.flat().flatMap((w) => w.quaternion.toArray()),
  ...[c.mouth, ...c.eyes.flat()].flatMap((o) => [...o.position, ...o.morphTargetInfluences]),
];

const fullSnap = (c) => {
  const tongues = tongueMeshes(c), cuffs = cuffMeshes(c);
  return [
    ...rigSnap(c),
    tongues.length, ...tongues.flatMap((o) => [+o.visible, ...(o.morphTargetInfluences ?? [])]),
    cuffs.length, ...cuffs.map((o) => +o.visible),
    ...c.root.getObjectByName('HeelR').scale.toArray(),
    ...c.root.getObjectByName('RearBootR').scale.toArray(),
  ];
};

function maxDiff(a, b) {
  assert.equal(a.length, b.length, 'snapshot length mismatch');
  let best = 0;
  for (let i = 0; i < a.length; i++) {
    const d = Math.abs(a[i] - b[i]);
    assert(Number.isFinite(d), `non-finite diff at ${i}`);
    if (d > best) best = d;
  }
  return best;
}

function assertCleanAttachments(c, label, { allowTongue = false, allowCuff = false } = {}) {
  const tongues = tongueMeshes(c), cuffs = cuffMeshes(c);
  assert(tongues.length <= 1 && cuffs.length <= 1, `${label}: duplicate attachments`);
  if (!allowTongue) {
    for (const o of tongues) {
      assert.equal(o.visible, false, `${label}: GroomingTongue visible`);
      assert((o.morphTargetInfluences ?? []).every((w) => w === 0), `${label}: GroomingTongue morph non-zero`);
    }
  }
  if (!allowCuff) {
    for (const o of cuffs) assert.equal(o.visible, false, `${label}: ${o.name} visible`);
    for (const name of ['HeelR', 'RearBootR']) {
      const s = c.root.getObjectByName(name).scale;
      assert(s.x === 1 && s.y === 1 && s.z === 1, `${label}: ${name} scale ${s.toArray()}`);
    }
  }
}

function assertTongue(c, amount, label) {
  assert(typeof amount === 'number' && Number.isFinite(amount) && amount >= 0 && amount <= 1, `${label}: bad tongue ${amount}`);
  if (amount === 0) return assertCleanAttachments(c, label, { allowCuff: true });
  const tongues = tongueMeshes(c);
  assert.equal(tongues.length, 1, `${label}: missing GroomingTongue`);
  assert.equal(tongues[0].visible, true, `${label}: GroomingTongue hidden at ${amount}`);
  const weights = tongues[0].morphTargetInfluences ?? [];
  if (weights.length) {
    const sum = weights.reduce((s, w) => (assert(Number.isFinite(w) && w >= 0 && w <= 1), s + w), 0);
    assert(sum > 0 && sum <= 1 + 1e-6, `${label}: GroomingTongue morph sum ${sum}`);
  }
}

// 1. Track registration, order, and input validation.
assert.deepEqual(Object.entries(lifeTracks), EXPECTED, 'lifeTracks mismatch');
const start = Object.keys(tracks).indexOf(Object.keys(plants).at(-1)) + 1;
assert.deepEqual(Object.entries(tracks).slice(start, start + EXPECTED.length), EXPECTED, 'lifeTracks must follow ...plants');
for (const id of CLIPS) assert(!Object.hasOwn(reactions, id), `${id} must not be in reactions`);

const camera = makeCamera();
const cat = createKitten();
pose(cat, 0);

const { chest, neck, head, ears, bell, legs, tail } = cat.joint;
const rootMatrix = cat.root.matrix.clone(), seek = cat.seek;
const restHeadP = head.p.clone(), restHeadQ = head.q.clone();
const restEars = ears.map((b) => b.position.clone());
const restBellR = Math.hypot(bell.position.x, bell.position.z), restBellY = bell.position.y;
const feet = legs.flatMap(({ paw, foot }) => [paw, foot]);
const restFeet = feet.map((b) => b.p.clone());
const restLinks = legs.flatMap(({ wrist, paw, haunch, knee, hock, foot }) => [
  [wrist, paw, wrist.p.distanceTo(paw.p)],
  [haunch, knee, haunch.p.distanceTo(knee.p)],
  [knee, hock, knee.p.distanceTo(hock.p)],
  [hock, foot, hock.p.distanceTo(foot.p)],
]);
const tailStep = tailLength / tailCount;
const restSnap = rigSnap(cat);
const pt = v();

assert.throws(() => desktopLife(cat, 'unknown', 0.5), RangeError);
for (const id of CLIPS) {
  for (const bad of [Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY]) {
    assert.throws(() => desktopLife(cat, id, bad), RangeError);
  }
}

// 2. Fixed endpoints, exact return pose, and continuous boundaries.
for (const id of CLIPS) {
  for (const u of [-0.25, 0, 1, 1.25]) {
    pose(cat, 232);
    assert.equal(desktopLife(cat, id, u), 0, `${id}@${u}: non-zero endpoint tongue`);
    assert(maxDiff(rigSnap(cat), restSnap) < 1e-7, `${id}@${u}: endpoint != pose(cat, 0)`);
    assertCleanAttachments(cat, `${id}@${u}`);
  }
  for (const [edge, u0, u1] of [['start', 0, EPS], ['end', 1 - EPS, 1]]) {
    const a0 = desktopLife(cat, id, u0);
    const p0 = cat.bones.map((b) => b.p.clone()), q0 = cat.bones.map((b) => b.q.clone());
    const a1 = desktopLife(cat, id, u1);
    for (let k = 0; k < cat.bones.length; k++) {
      assert(cat.bones[k].p.distanceTo(p0[k]) < 1e-3, `${id} ${edge} snap on ${cat.bones[k].name}`);
      assert(cat.bones[k].q.angleTo(q0[k]) < 5e-3, `${id} ${edge} turn snap on ${cat.bones[k].name}`);
    }
    assert(Math.max(a0, a1) < 0.05, `${id} ${edge} tongue pop`);
  }
}

function checkSurfaces(label, bounds) {
  let minFloorY = Infinity;
  for (const obj of findMeshes(cat.root, (o) => o.visible)) {
    const pos = obj.geometry.attributes.position;
    const sleeve = obj.name.startsWith('Sleeve'), boot = obj.name.startsWith('RearBoot');
    let low = Infinity, sole = Infinity;
    for (let i = 0; i < pos.count; i++) {
      obj.getVertexPosition(i, pt).applyMatrix4(obj.matrixWorld);
      low = Math.min(low, pt.y);
      minFloorY = Math.min(minFloorY, pt.y);
      if (boot || (sleeve && pos.getZ(i) >= upperLength + foreLength)) sole = Math.min(sole, pt.y);
      pt.project(camera);
      const px = ((pt.x + 1) * width) / 2, py = ((1 - pt.y) * height) / 2;
      bounds.minX = Math.min(bounds.minX, px); bounds.maxX = Math.max(bounds.maxX, px);
      bounds.minY = Math.min(bounds.minY, py); bounds.maxY = Math.max(bounds.maxY, py);
      assert(px >= 2 && px < width - 2 && py >= 2 && py < height - 2, `${label}: ${obj.name} clipped (${px.toFixed(1)}, ${py.toFixed(1)})`);
    }
    assert(low >= -1e-4, `${label}: ${obj.name} below floor (${low.toFixed(5)})`);
    if (sleeve || boot) {
      const bone = legs[obj.name.endsWith('R') ? 0 : 1][sleeve ? 'paw' : 'foot'];
      if (bone.p.y <= PAW_Y + 1e-5) assert(sole >= -1e-5 && sole <= 1e-4, `${label}: ${obj.name} sole (${sole.toFixed(5)})`);
      else if (bone.p.y > PAW_Y + 0.01) assert(sole > 0, `${label}: lifted ${obj.name} dragging (${sole.toFixed(5)})`);
    }
  }
  return minFloorY;
}

function findSpans(len, predicate) {
  const spans = [];
  for (let t = 0; t < len; t++) {
    if (!predicate(t)) continue;
    if (!spans.length || spans.at(-1).end < t - 1) spans.push({ start: t, end: t });
    else spans.at(-1).end = t;
  }
  return spans;
}

function buildKdTree(points, depth = 0) {
  if (!points.length) return null;
  const axis = depth % 3;
  points.sort((a, b) => a[axis] - b[axis]);
  const mid = points.length >> 1;
  const item = points[mid];
  return {
    axis,
    x: item[0], y: item[1], z: item[2],
    nx: item[3], ny: item[4], nz: item[5],
    left: buildKdTree(points.slice(0, mid), depth + 1),
    right: buildKdTree(points.slice(mid + 1), depth + 1),
  };
}

let kdBestSq = 0;
let kdClosest = null;
function searchKdTree(node, px, py, pz) {
  if (!node) return;
  const dx = px - node.x;
  const dy = py - node.y;
  const dz = pz - node.z;
  const d2 = dx * dx + dy * dy + dz * dz;
  if (d2 < kdBestSq) {
    kdBestSq = d2;
    kdClosest = node;
  }
  const delta = node.axis === 0 ? dx : node.axis === 1 ? dy : dz;
  searchKdTree(delta < 0 ? node.left : node.right, px, py, pz);
  if (kdBestSq > delta * delta) {
    searchKdTree(delta < 0 ? node.right : node.left, px, py, pz);
  }
}

// Multi-lick (3x) and dual temple-to-cheek wash audit over the 120 Hz samples.
// Phase counts, ordering, contact, and stability checks derive from sampled
// geometry, rig poses, and live morphed tongue vertices without hardcoded timing.
function createWashAudit(c) {
  const { head: washHead, legs: washLegs } = c.joint;
  const ginger = washHead.getObjectByName('Ginger');
  const gPos = ginger.geometry.attributes.position;
  const gNorm = ginger.geometry.attributes.normal;
  const mouthCenter = new T.Box3()
    .setFromBufferAttribute(c.mouth.geometry.attributes.position)
    .getCenter(v());

  const invHead = new T.Matrix4();
  const sleeveToHead = new T.Matrix4();
  const tongueToHead = new T.Matrix4();
  const tmp = v();
  const pawLocal = v();

  let tongueTipVerts = null;
  let tongueRootIdx = 0;
  let tongueApexIdx = 0;
  let tipBuf = null;

  const makeCheekTree = (side) => {
    const pts = [];
    for (let i = 0; i < gPos.count; i += 2) {
      const x = gPos.getX(i);
      const y = gPos.getY(i);
      const z = gPos.getZ(i);
      if (x * side > 0.2 && y > -0.45 && y < 0.45 && z > -0.1) {
        pts.push([x, y, z, gNorm.getX(i), gNorm.getY(i), gNorm.getZ(i)]);
      }
    }
    return buildKdTree(pts);
  };

  const fore = washLegs.map((leg) => {
    const sleeve = c.root.getObjectByName('Sleeve' + leg.suffix);
    const pos = sleeve.geometry.attributes.position;
    let tipIdx = 0;
    const pawVerts = [];
    for (let i = 0; i < pos.count; i++) {
      const z = pos.getZ(i);
      if (z > pos.getZ(tipIdx)) tipIdx = i;
      if (z >= upperLength + foreLength - 0.04 && i % 4 === 0) pawVerts.push(i);
    }
    return {
      leg,
      sleeve,
      tipIdx,
      pawVerts,
      pawBuf: new Float32Array(pawVerts.length * 3),
      cheekTree: null,
      pawWy: [],
      pawHx: [],
      pawHy: [],
      pawHz: [],
      tipHy: [],
      pawMouth: [],
      tipMouth: [],
      surfMouth: [],
      tongueTipGap: [],
      cheekDist: [],
      cheekSigned: [],
    };
  });

  const tongue = [];
  const tongueLen = [];
  const headP = [];
  const headQ = [];
  const fmtF = (tick) => (tick / SUB).toFixed(2);

  function sample(tick, amount) {
    tongue.push(amount);
    headP.push(washHead.p.clone());
    headQ.push(washHead.q.clone());
    invHead.copy(washHead.matrixWorld).invert();

    let curTongueLen = 0;
    let nTip = 0;
    if (amount > 0.05) {
      const blade = washHead.getObjectByName('GroomingTongue');
      if (blade && blade.visible) {
        if (!tongueTipVerts) {
          const uv = blade.geometry.attributes.uv;
          tongueTipVerts = [];
          let minV = Infinity;
          let maxV = -Infinity;
          for (let i = 0; i < uv.count; i++) {
            const vy = uv.getY(i);
            if (vy < minV) { minV = vy; tongueRootIdx = i; }
            if (vy > maxV) { maxV = vy; tongueApexIdx = i; }
            if (vy >= 0.74 && i % 2 === 0) tongueTipVerts.push(i);
          }
          tipBuf = new Float32Array(tongueTipVerts.length * 3);
        }
        tongueToHead.multiplyMatrices(invHead, blade.matrixWorld);
        blade.getVertexPosition(tongueRootIdx, tmp).applyMatrix4(tongueToHead);
        const rx = tmp.x;
        const ry = tmp.y;
        const rz = tmp.z;
        blade.getVertexPosition(tongueApexIdx, tmp).applyMatrix4(tongueToHead);
        curTongueLen = Math.hypot(tmp.x - rx, tmp.y - ry, tmp.z - rz);

        nTip = tongueTipVerts.length;
        for (let j = 0; j < nTip; j++) {
          blade.getVertexPosition(tongueTipVerts[j], tmp).applyMatrix4(tongueToHead);
          tipBuf[j * 3] = tmp.x;
          tipBuf[j * 3 + 1] = tmp.y;
          tipBuf[j * 3 + 2] = tmp.z;
        }
      }
    }
    tongueLen.push(curTongueLen);

    for (const f of fore) {
      const { leg, sleeve, pawVerts, pawBuf } = f;
      const lifted = leg.paw.p.y > PAW_Y + 0.1;
      sleeveToHead.multiplyMatrices(invHead, sleeve.matrixWorld);
      sleeve.getVertexPosition(f.tipIdx, tmp).applyMatrix4(sleeveToHead);
      pawLocal.copy(leg.paw.p).applyMatrix4(invHead);

      f.pawWy.push(leg.paw.p.y);
      f.pawHx.push(pawLocal.x * leg.s);
      f.pawHy.push(pawLocal.y);
      f.pawHz.push(pawLocal.z);
      f.tipHy.push(tmp.y);
      f.pawMouth.push(pawLocal.distanceTo(mouthCenter));
      f.tipMouth.push(tmp.distanceTo(mouthCenter));

      const needTongue = lifted && nTip > 0;
      const needCheek =
        lifted &&
        tick % SUB === 0 &&
        pawLocal.x * leg.s > 0.2 &&
        pawLocal.y > -0.6 &&
        pawLocal.y < 0.55;

      let surfM = Infinity;
      let tGap = Infinity;
      let cDist = Infinity;
      let cSigned = Infinity;

      if (needTongue || needCheek) {
        const nPaw = pawVerts.length;
        for (let k = 0; k < nPaw; k++) {
          sleeve.getVertexPosition(pawVerts[k], tmp).applyMatrix4(sleeveToHead);
          pawBuf[k * 3] = tmp.x;
          pawBuf[k * 3 + 1] = tmp.y;
          pawBuf[k * 3 + 2] = tmp.z;
        }

        if (needTongue) {
          let surfSq = Infinity;
          let tipSq = Infinity;
          const mx = mouthCenter.x;
          const my = mouthCenter.y;
          const mz = mouthCenter.z;
          for (let k = 0; k < nPaw; k++) {
            const px = pawBuf[k * 3];
            const py = pawBuf[k * 3 + 1];
            const pz = pawBuf[k * 3 + 2];
            const dm = (px - mx) ** 2 + (py - my) ** 2 + (pz - mz) ** 2;
            if (dm < surfSq) surfSq = dm;
            for (let j = 0; j < nTip; j++) {
              const dx = px - tipBuf[j * 3];
              const dy = py - tipBuf[j * 3 + 1];
              const dz = pz - tipBuf[j * 3 + 2];
              const d2 = dx * dx + dy * dy + dz * dz;
              if (d2 < tipSq) tipSq = d2;
            }
          }
          surfM = Math.sqrt(surfSq);
          tGap = Math.sqrt(tipSq);
        }

        if (needCheek) {
          if (!f.cheekTree) f.cheekTree = makeCheekTree(leg.s);
          let bestSq = Infinity;
          let bestSigned = Infinity;
          for (let k = 0; k < nPaw; k++) {
            const px = pawBuf[k * 3];
            const py = pawBuf[k * 3 + 1];
            const pz = pawBuf[k * 3 + 2];
            kdBestSq = 0.25 * 0.25;
            kdClosest = null;
            searchKdTree(f.cheekTree, px, py, pz);
            if (!kdClosest) continue;
            if (kdBestSq < bestSq) bestSq = kdBestSq;
            const d = Math.sqrt(kdBestSq);
            const dot =
              (px - kdClosest.x) * kdClosest.nx +
              (py - kdClosest.y) * kdClosest.ny +
              (pz - kdClosest.z) * kdClosest.nz;
            const sd = dot < 0 ? -d : d;
            if (sd < bestSigned) bestSigned = sd;
          }
          if (bestSq < Infinity) {
            cDist = Math.sqrt(bestSq);
            cSigned = bestSigned;
          }
        }
      }

      f.surfMouth.push(surfM);
      f.tongueTipGap.push(tGap);
      f.cheekDist.push(cDist);
      f.cheekSigned.push(cSigned);
    }
  }

  function assertSteadyHead(a, b, label) {
    const startP = headP[a];
    const invStartQ = headQ[a].clone().invert();
    const relQ = new T.Quaternion();
    const hx = [];
    const hy = [];
    const hz = [];
    const rx = [];
    const ry = [];
    const rz = [];
    let maxDisp = 0;
    let pPath = 0;
    let maxAng = 0;
    let qPath = 0;

    for (let t = a; t <= b; t++) {
      const p = headP[t];
      hx.push(p.x);
      hy.push(p.y);
      hz.push(p.z);
      maxDisp = Math.max(maxDisp, p.distanceTo(startP));
      if (t > a) {
        pPath += p.distanceTo(headP[t - 1]);
        qPath += headQ[t].angleTo(headQ[t - 1]);
      }

      relQ.multiplyQuaternions(invStartQ, headQ[t]);
      if (relQ.w < 0) relQ.set(-relQ.x, -relQ.y, -relQ.z, -relQ.w);
      const sinHalf = Math.hypot(relQ.x, relQ.y, relQ.z);
      const ang = 2 * Math.atan2(sinHalf, relQ.w);
      maxAng = Math.max(maxAng, ang);
      const scale = sinHalf > 1e-12 ? ang / sinHalf : 0;
      rx.push(relQ.x * scale);
      ry.push(relQ.y * scale);
      rz.push(relQ.z * scale);
    }

    const pNet = headP[b].distanceTo(startP);
    const qNet = headQ[b].angleTo(headQ[a]);
    const pExcess = pPath - pNet;
    const qExcess = qPath - qNet;

    assert(
      maxDisp < 0.14 && pExcess < 0.035,
      `${label}: head moved/oscillated too much (disp=${maxDisp.toFixed(4)}, net=${pNet.toFixed(4)}, path=${pPath.toFixed(4)}, excess=${pExcess.toFixed(4)})`,
    );
    assert(
      maxAng < 0.22 && qExcess < 0.045,
      `${label}: head rocked/oscillated too much (ang=${maxAng.toFixed(4)} rad, net=${qNet.toFixed(4)} rad, path=${qPath.toFixed(4)} rad, excess=${qExcess.toFixed(4)} rad)`,
    );
    for (const [axis, vals] of [['x', hx], ['y', hy], ['z', hz]]) {
      const sw = analyzeSwings(vals, 0.02);
      assert(sw.ups + sw.downs <= 1, `${label}: head position oscillated on ${axis} (${sw.ups}/${sw.downs})`);
    }
    for (const [axis, vals] of [['pitch', rx], ['yaw', ry], ['roll', rz]]) {
      const sw = analyzeSwings(vals, 0.025);
      assert(sw.ups + sw.downs <= 1, `${label}: head rotation oscillated on ${axis} (${sw.ups}/${sw.downs})`);
    }
  }

  function assertLickPulses(f, liftStart) {
    const totalTicks = tongue.length;
    const bursts = findSpans(totalTicks, (t) => tongue[t] > 0.05).map(({ start, end }) => {
      let peakTick = start;
      for (let t = start + 1; t <= end; t++) {
        if (tongue[t] > tongue[peakTick]) peakTick = t;
      }
      return { start, end, peakTick, peakAmount: tongue[peakTick] };
    });

    const tongueSwings = analyzeSwings(tongue, 0.15);
    assert(
      bursts.length === 3 && tongueSwings.ups === 3 && tongueSwings.downs === 3,
      `wash: expected 3 tongue pulses (bursts=${bursts.length}, swings=${tongueSwings.ups}/${tongueSwings.downs})`,
    );

    // Consecutive licks must fully retract to zero (including a zero 30 fps frame).
    for (let i = 0; i + 1 < bursts.length; i++) {
      let minBetween = Infinity;
      let hasZeroFrame = false;
      for (let t = bursts[i].end; t <= bursts[i + 1].start; t++) {
        if (tongue[t] < minBetween) minBetween = tongue[t];
        if (t % SUB === 0 && tongue[t] <= 1e-6) hasZeroFrame = true;
      }
      assert(
        minBetween <= 1e-6 && hasZeroFrame,
        `wash: tongue must retract to 0 between lick ${i + 1} and ${i + 2} (min=${minBetween.toFixed(4)}, zeroFrame=${hasZeroFrame})`,
      );
    }

    const firstLick = bursts[0];
    const lastLick = bursts[2];
    let lickPhaseStart = firstLick.start;
    while (lickPhaseStart > 0 && tongue[lickPhaseStart] > 1e-6) lickPhaseStart--;
    let lickPhaseEnd = lastLick.end;
    while (lickPhaseEnd < totalTicks - 1 && tongue[lickPhaseEnd] > 1e-6) lickPhaseEnd++;

    assert(
      liftStart < lickPhaseStart && tongue[lickPhaseStart] <= 1e-6 && tongue[lickPhaseEnd] <= 1e-6,
      `wash: lick window boundaries invalid (lift=f${fmtF(liftStart)}, lick=f${fmtF(lickPhaseStart)}..f${fmtF(lickPhaseEnd)})`,
    );
    for (let t = 0; t <= lickPhaseStart; t++) {
      assert(tongue[t] <= 1e-6, `wash: unexpected tongue before licks at f${fmtF(t)} (${tongue[t]})`);
    }
    for (let t = lickPhaseEnd; t < totalTicks; t++) {
      assert(tongue[t] <= 1e-6, `wash: unexpected tongue after licks at f${fmtF(t)} (${tongue[t]})`);
    }

    // Verify extending tongue tip contact and close mouth approach on every lick pulse.
    for (const [idx, burst] of bursts.entries()) {
      let maxExtLen = 0;
      let minTipGap = Infinity;
      let touchTicks = 0;
      let minSurfM = Infinity;
      let maxContactSurfM = 0;
      let minPawM = Infinity;
      let minTipM = Infinity;
      let maxLat = -Infinity;
      let minWorldY = Infinity;

      for (let t = burst.start; t <= burst.end; t++) {
        maxExtLen = Math.max(maxExtLen, tongueLen[t]);
        maxLat = Math.max(maxLat, f.pawHx[t]);
        minWorldY = Math.min(minWorldY, f.pawWy[t]);
        if (tongue[t] < 0.25) continue;
        minTipGap = Math.min(minTipGap, f.tongueTipGap[t]);
        minSurfM = Math.min(minSurfM, f.surfMouth[t]);
        minPawM = Math.min(minPawM, f.pawMouth[t]);
        minTipM = Math.min(minTipM, f.tipMouth[t]);
        if (f.tongueTipGap[t] < 0.025) {
          touchTicks++;
          maxContactSurfM = Math.max(maxContactSurfM, f.surfMouth[t]);
        }
      }

      const tag = `wash lick #${idx + 1} (f${fmtF(burst.start)}..${fmtF(burst.end)})`;
      const peakGap = f.tongueTipGap[burst.peakTick];
      const peakSurf = f.surfMouth[burst.peakTick];
      // A long hold under the chin can still hide three hurried flicks.
      // Measure each extension and its time in contact at the authored 30 Hz.
      const frames = (burst.end - burst.start + 1) / SUB;
      assert(frames >= 14, `${tag}: rushed tongue motion (${frames} frames)`);
      assert(
        burst.peakAmount >= 0.35 && maxExtLen > 0.07,
        `${tag}: weak tongue extension (amount=${burst.peakAmount.toFixed(3)}, len=${maxExtLen.toFixed(4)})`,
      );
      assert(
        minTipGap < 0.025 && peakGap < 0.025 && touchTicks >= 6 * SUB,
        `${tag}: extending tongue tip missed sleeve paw (minGap=${minTipGap.toFixed(4)}, peakGap=${peakGap.toFixed(4)}, touchTicks=${touchTicks})`,
      );
      assert(
        minSurfM < 0.1 && peakSurf < 0.11 && maxContactSurfM < 0.12 && minPawM < 0.26 && minTipM < 0.36,
        `${tag}: paw too far from mouth (surf=${minSurfM.toFixed(3)}, peakSurf=${peakSurf.toFixed(3)}, contactSurf=${maxContactSurfM.toFixed(3)}, paw=${minPawM.toFixed(3)}, tip=${minTipM.toFixed(3)})`,
      );
      assert(
        minWorldY > PAW_Y + 0.5 && maxLat < 0.25,
        `${tag}: paw not held under muzzle (worldY=${minWorldY.toFixed(3)}, lat=${maxLat.toFixed(3)})`,
      );
    }

    const lickWySwings = analyzeSwings(f.pawWy.slice(firstLick.start, lastLick.end + 1), 0.08);
    assert(
      lickWySwings.ups === 0 && lickWySwings.downs === 0,
      `wash: paw bobbed during 3-lick hold (${lickWySwings.ups}/${lickWySwings.downs})`,
    );

    return { firstLick, lickPhaseEnd };
  }

  function assertDownwardSweep(f, start, end, label) {
    const pawDrop = f.pawHy[start] - f.pawHy[end];
    const tipDrop = f.tipHy[start] - f.tipHy[end];
    assert(
      pawDrop > 0.3 && tipDrop > 0.35,
      `${label}: sweep vertical travel too small (paw=${pawDrop.toFixed(3)}, tip=${tipDrop.toFixed(3)})`,
    );

    let totalUpHead = 0;
    let totalUpTip = 0;
    let totalUpWorld = 0;
    let pawHPath = 0;
    let minLat = Infinity;
    let maxLat = -Infinity;
    for (let t = start; t <= end; t++) {
      minLat = Math.min(minLat, f.pawHx[t]);
      maxLat = Math.max(maxLat, f.pawHx[t]);
      if (t > start) {
        totalUpHead += Math.max(0, f.pawHy[t] - f.pawHy[t - 1]);
        totalUpTip += Math.max(0, f.tipHy[t] - f.tipHy[t - 1]);
        totalUpWorld += Math.max(0, f.pawWy[t] - f.pawWy[t - 1]);
        pawHPath += Math.hypot(
          f.pawHx[t] - f.pawHx[t - 1],
          f.pawHy[t] - f.pawHy[t - 1],
          f.pawHz[t] - f.pawHz[t - 1],
        );
      }
    }
    const pawHNet = Math.hypot(
      f.pawHx[end] - f.pawHx[start],
      f.pawHy[end] - f.pawHy[start],
      f.pawHz[end] - f.pawHz[start],
    );

    const swHy = analyzeSwings(f.pawHy.slice(start, end + 1), 0.02);
    const swTipY = analyzeSwings(f.tipHy.slice(start, end + 1), 0.02);
    const swWy = analyzeSwings(f.pawWy.slice(start, end + 1), 0.02);
    const swLat = analyzeSwings(f.pawHx.slice(start, end + 1), 0.025);
    const swZ = analyzeSwings(f.pawHz.slice(start, end + 1), 0.025);

    assert(
      swHy.ups === 0 && swHy.downs === 1 &&
        swTipY.ups === 0 && swTipY.downs === 1 &&
        swWy.ups === 0 && swWy.downs === 1 &&
        totalUpHead < 0.008 && totalUpTip < 0.008 && totalUpWorld < 0.01,
      `${label}: paw reversed upward during sweep (head=${swHy.ups}/${swHy.downs}, tip=${swTipY.ups}/${swTipY.downs}, world=${swWy.ups}/${swWy.downs}, up=${totalUpHead.toFixed(4)}/${totalUpTip.toFixed(4)}/${totalUpWorld.toFixed(4)})`,
    );
    assert(
      minLat > 0.35 && maxLat < 0.85 &&
        swLat.ups <= 1 && swLat.downs <= 1 &&
        swZ.ups <= 1 && swZ.downs <= 1,
      `${label}: paw drifted/oscillated laterally or fore-aft (lat=[${minLat.toFixed(3)},${maxLat.toFixed(3)}] sw=${swLat.ups}/${swLat.downs}, zSw=${swZ.ups}/${swZ.downs})`,
    );
    assert(
      pawHPath / pawHNet < 1.45,
      `${label}: meandering paw sweep path (ratio=${(pawHPath / pawHNet).toFixed(2)})`,
    );

    // Sustained cheek contact across both upper and lower halves without deep skull clipping.
    const midY = 0.5 * (f.pawHy[start] + f.pawHy[end]);
    let frameCount = 0;
    let contactFrames = 0;
    let minDist = Infinity;
    let upperMin = Infinity;
    let lowerMin = Infinity;
    let minSigned = Infinity;
    for (let t = start; t <= end; t++) {
      if (t % SUB !== 0) continue;
      frameCount++;
      const d = f.cheekDist[t];
      const sd = f.cheekSigned[t];
      if (d < minDist) minDist = d;
      if (sd < minSigned) minSigned = sd;
      if (d < 0.04) contactFrames++;
      if (f.pawHy[t] >= midY) upperMin = Math.min(upperMin, d);
      else lowerMin = Math.min(lowerMin, d);
    }
    assert(
      frameCount >= 6 &&
        contactFrames >= 6 &&
        contactFrames / frameCount >= 0.6 &&
        minDist < 0.025 &&
        upperMin < 0.035 &&
        lowerMin < 0.035,
      `${label}: weak cheek contact (contact=${contactFrames}/${frameCount}, min=${minDist.toFixed(4)}, upper=${upperMin.toFixed(4)}, lower=${lowerMin.toFixed(4)})`,
    );
    assert(minSigned > -0.035, `${label}: paw clipped deeply into cheek (${minSigned.toFixed(4)})`);

    assertSteadyHead(start, end, label);
  }

  function assertCloseReturn(f, start, end, label) {
    const swHy = analyzeSwings(f.pawHy.slice(start, end + 1), 0.02);
    const swTip = analyzeSwings(f.tipHy.slice(start, end + 1), 0.02);
    const swWy = analyzeSwings(f.pawWy.slice(start, end + 1), 0.02);
    let totalDownHead = 0;
    let totalDownTip = 0;
    let totalDownWorld = 0;
    let minWorldY = Infinity;
    let minLat = Infinity;
    let maxGap = 0;
    let minSigned = Infinity;
    let frames = 0;

    for (let t = start; t <= end; t++) {
      minWorldY = Math.min(minWorldY, f.pawWy[t]);
      minLat = Math.min(minLat, f.pawHx[t]);
      if (t > start) {
        totalDownHead += Math.max(0, f.pawHy[t - 1] - f.pawHy[t]);
        totalDownTip += Math.max(0, f.tipHy[t - 1] - f.tipHy[t]);
        totalDownWorld += Math.max(0, f.pawWy[t - 1] - f.pawWy[t]);
      }
      if (t % SUB === 0) {
        frames++;
        maxGap = Math.max(maxGap, f.cheekDist[t]);
        minSigned = Math.min(minSigned, f.cheekSigned[t]);
      }
    }

    assert(
      swHy.ups === 1 && swHy.downs === 0 &&
        swTip.ups === 1 && swTip.downs === 0 &&
        swWy.ups === 1 && swWy.downs === 0 &&
        totalDownHead < 0.008 && totalDownTip < 0.008 && totalDownWorld < 0.01,
      `${label}: return was not a single upward rise (head=${swHy.ups}/${swHy.downs}, tip=${swTip.ups}/${swTip.downs}, down=${totalDownHead.toFixed(4)}/${totalDownTip.toFixed(4)}/${totalDownWorld.toFixed(4)})`,
    );
    assert(
      minWorldY > PAW_Y + 0.5 && minLat > 0.35 && frames >= 4 && maxGap < 0.16 && minSigned > -0.035,
      `${label}: return swung away or clipped face (worldY=${minWorldY.toFixed(3)}, lat=${minLat.toFixed(3)}, maxGap=${maxGap.toFixed(4)}, minSigned=${minSigned.toFixed(4)})`,
    );
    assertSteadyHead(start, end, label);
  }

  function verify(pawLift) {
    assert(Math.max(pawLift[0], pawLift[2]) > 0.4, 'wash did not lift a forepaw');
    const activeIdx = pawLift[0] >= pawLift[2] ? 0 : 1;
    const otherForeLift = pawLift[activeIdx === 0 ? 2 : 0];
    assert(
      otherForeLift < 1e-6 && pawLift[1] < 1e-6 && pawLift[3] < 1e-6,
      `wash: unexpected support paw lift (${pawLift.join(', ')})`,
    );

    const f = fore[activeIdx];
    const liftedSpans = findSpans(tongue.length, (t) => f.pawWy[t] > PAW_Y + 0.02);
    assert.equal(liftedSpans.length, 1, `wash: expected 1 continuous paw lift span, got ${liftedSpans.length}`);
    const { start: liftStart, end: landEnd } = liftedSpans[0];

    const { firstLick, lickPhaseEnd } = assertLickPulses(f, liftStart);

    // Single monotonic lift up to the mouth before the first lick.
    const liftWy = analyzeSwings(f.pawWy.slice(0, firstLick.start + 1), 0.05);
    const liftHy = analyzeSwings(f.pawHy.slice(0, firstLick.start + 1), 0.05);
    assert(
      liftWy.ups === 1 && liftWy.downs === 0 && liftHy.ups === 1 && liftHy.downs === 0,
      `wash: expected single upward lift before licks (world=${liftWy.ups}/${liftWy.downs}, head=${liftHy.ups}/${liftHy.downs})`,
    );

    // Derive temple peaks and cheek trough directly from sampled vertical trajectories.
    const pawY = analyzeSwings(f.pawHy, 0.14);
    const tipY = analyzeSwings(f.tipHy, 0.14);
    assert(
      pawY.ups === 2 && pawY.downs === 2 && tipY.ups === 2 && tipY.downs === 2,
      `wash: expected 2 temple-cheek cycles (paw=${pawY.ups}/${pawY.downs}, tip=${tipY.ups}/${tipY.downs})`,
    );
    const wantKinds = ['peak', 'trough', 'peak'];
    assert(
      pawY.turns.length === 3 && pawY.turns.every((t, k) => t.kind === wantKinds[k]),
      `wash: unexpected paw vertical turns (${pawY.turns.map((t) => `${t.kind}@f${fmtF(t.tick)}`).join(', ')})`,
    );
    assert(
      tipY.turns.length === 3 &&
        tipY.turns.every((t, k) => t.kind === wantKinds[k] && Math.abs(t.tick - pawY.turns[k].tick) <= 6 * SUB),
      `wash: tip turns out of sync with paw (${tipY.turns.map((t) => `${t.kind}@f${fmtF(t.tick)}`).join(', ')})`,
    );

    const apex1 = pawY.turns[0].tick;
    const trough1 = pawY.turns[1].tick;
    const apex2 = pawY.turns[2].tick;
    assert(
      lickPhaseEnd < apex1 && apex1 < trough1 && trough1 < apex2 && apex2 < landEnd,
      `wash: invalid phase order (lickEnd=f${fmtF(lickPhaseEnd)}, apex1=f${fmtF(apex1)}, trough1=f${fmtF(trough1)}, apex2=f${fmtF(apex2)}, land=f${fmtF(landEnd)})`,
    );

    // Locate where the second downward sweep finishes crossing the cheek level before lowering.
    const cheekFloorY = f.pawHy[trough1];
    let sweep2End = -1;
    for (let t = apex2 + 1; t <= landEnd; t++) {
      if (f.pawHy[t] <= cheekFloorY + 1e-4) {
        sweep2End = t;
        break;
      }
    }
    assert(
      sweep2End > apex2 && sweep2End < landEnd,
      `wash: second sweep did not descend to cheek level before landing (apex2=f${fmtF(apex2)}, sweep2End=f${fmtF(sweep2End)}, land=f${fmtF(landEnd)})`,
    );

    // Both apices reach high on the same near temple.
    const lickTipHy = f.tipHy[firstLick.peakTick];
    for (const [idx, apex] of [apex1, apex2].entries()) {
      assert(
        f.tipHy[apex] > 0.15 &&
          f.pawHy[apex] > 0.0 &&
          f.tipHy[apex] - lickTipHy > 0.35 &&
          f.pawHx[apex] > 0.35,
        `wash: weak temple reach #${idx + 1} at f${fmtF(apex)} (tipY=${f.tipHy[apex].toFixed(3)}, pawY=${f.pawHy[apex].toFixed(3)}, lat=${f.pawHx[apex].toFixed(3)})`,
      );
    }
    assert(
      Math.abs(f.pawHy[apex1] - f.pawHy[apex2]) < 0.12,
      `wash: temple apex heights diverged (${f.pawHy[apex1].toFixed(3)} vs ${f.pawHy[apex2].toFixed(3)})`,
    );

    assertDownwardSweep(f, apex1, trough1, `wash sweep #1 (f${fmtF(apex1)}..${fmtF(trough1)})`);
    assertCloseReturn(f, trough1, apex2, `wash close return (f${fmtF(trough1)}..${fmtF(apex2)})`);
    assertDownwardSweep(f, apex2, sweep2End, `wash sweep #2 (f${fmtF(apex2)}..${fmtF(sweep2End)})`);

    // Single monotonic lowering back to the floor after the second sweep.
    const lowerWy = analyzeSwings(f.pawWy.slice(sweep2End), 0.05);
    const lowerHy = analyzeSwings(f.pawHy.slice(sweep2End), 0.05);
    assert(
      lowerWy.ups === 0 && lowerWy.downs === 1 && lowerHy.ups === 0 && lowerHy.downs === 1,
      `wash: expected single lowering after second sweep (world=${lowerWy.ups}/${lowerWy.downs}, head=${lowerHy.ups}/${lowerHy.downs})`,
    );
  }

  return { sample, verify };
}

const washAudit = createWashAudit(cat);
const beatAudits = createBeatAudits(cat, { sub: SUB, pawY: PAW_Y, findSpans });

// 3. 4x subframe sweep: kinematics, continuity, ground soles, and clean surfaces.
const summary = {}, peakU = {};
for (const [id, count] of EXPECTED) {
  const steps = (count - 1) * SUB;
  const bounds = { minX: Infinity, maxX: -Infinity, minY: Infinity, maxY: -Infinity };
  let prevP = null, prevQ = null, prevFeet = null, prevPlanted = null, prevTongue = 0;
  let maxStep = 0, maxTurn = 0, maxTongue = 0, maxTongueRate = 0, minFloorY = Infinity;
  let maxHeadDisp = 0, maxHeadTurn = 0;
  const pawLift = [0, 0, 0, 0];

  for (let tick = 0; tick <= steps; tick++) {
    const u = tick / steps, label = `${id}@${u.toFixed(4)}`;
    const amount = desktopLife(cat, id, u);
    assert.equal(cat.seek, seek);
    assert(cat.root.matrix.equals(rootMatrix), `${label}: root moved`);

    if (GROOM.has(id)) {
      assertTongue(cat, amount, label);
      assertCleanAttachments(cat, label, { allowTongue: true });
      if (amount > maxTongue) [maxTongue, peakU[id]] = [amount, u];
      if (tick > 0) {
        maxTongueRate = Math.max(maxTongueRate, Math.abs(amount - prevTongue) * SUB);
        assert(maxTongueRate < 0.6, `${label}: tongue jump (${maxTongueRate.toFixed(3)})`);
      }
      prevTongue = amount;
    } else {
      assert.equal(amount, 0, `${label}: unexpected tongue ${amount}`);
      assertCleanAttachments(cat, label, { allowCuff: id === 'scratch' });
    }

    for (const b of cat.bones) {
      assert([...b.p.toArray(), ...b.q.toArray(), ...b.matrixWorld.elements].every(Number.isFinite), `${label}: NaN on ${b.name}`);
      assert(b.getWorldPosition(pt).distanceTo(b.p) < 1e-8, `${label}: syncBones ${b.name}`);
      assert(Math.abs(b.q.length() - 1) < 1e-8, `${label}: unit quat ${b.name}`);
    }
    const smile = cat.mouth.morphTargetInfluences[0];
    assert(Number.isFinite(smile) && smile >= 0 && smile <= 1, `${label}: mouth ${smile}`);
    for (const w of cat.whiskers.flat()) assert(Math.abs(w.quaternion.length() - 1) < 1e-6, `${label}: whisker quat`);
    for (let k = 0; k < 2; k++) {
      assert(Number.isFinite(cat.gaze[k].x) && Number.isFinite(cat.gaze[k].y) && cat.gaze[k].length() < 0.072, `${label}: gaze`);
      for (const eye of cat.eyes[k]) {
        const [a, b] = eye.morphTargetInfluences;
        assert(Number.isFinite(a) && Number.isFinite(b) && a >= 0 && b >= 0 && a + b <= 1 + 1e-6, `${label}: lids`);
      }
    }

    let support = 0;
    const planted = feet.map((b, k) => {
      assert(b.p.y >= PAW_Y - 1e-6, `${label}: ${b.name} below floor`);
      pawLift[k] = Math.max(pawLift[k], b.p.y - PAW_Y);
      support += Math.max(0, Math.min(1, 1 - 18 * (b.p.y - PAW_Y)));
      const onFloor = b.p.y <= PAW_Y + 1e-5;
      if (onFloor) {
        assert(b.p.distanceTo(restFeet[k]) < 1e-5, `${label}: ${b.name} drifted`);
        if (prevPlanted?.[k]) assert(b.p.distanceTo(prevFeet[k]) < 1e-5, `${label}: ${b.name} slipped`);
      }
      return onFloor;
    });
    assert(planted.filter(Boolean).length >= 3 && support >= 2.5, `${label}: support lost (${support.toFixed(2)})`);
    prevFeet = feet.map((b) => b.p.clone());
    prevPlanted = planted;

    for (const { shoulder, elbow, wrist, haunch, hock } of legs) {
      assert(Math.abs(shoulder.p.distanceTo(elbow.p) - upperLength) < 1e-6, `${label}: upper arm`);
      assert(Math.abs(elbow.p.distanceTo(wrist.p) - foreLength) < 1e-6, `${label}: forearm`);
      assert(upperLength + foreLength - shoulder.p.distanceTo(wrist.p) > 0.005, `${label}: locked elbow`);
      const loc = haunch.worldToLocal(pt.copy(hock.p)), hh = loc.y / 0.52;
      assert(Math.hypot(loc.x / 0.32, hh, (loc.z + 0.037 * hh) / 0.517) < 1.0, `${label}: detached ${hock.name}`);
    }
    for (const [a, b, len] of restLinks) assert(Math.abs(a.p.distanceTo(b.p) - len) < 1e-6, `${label}: ${a.name}-${b.name}`);
    for (let k = 1; k <= tailCount; k++) assert(Math.abs(tail[k].p.distanceTo(tail[k - 1].p) - tailStep) < 1e-6, `${label}: tail ${k}`);
    for (const [k, ear] of ears.entries()) assert(ear.position.distanceTo(restEars[k]) < 1e-6, `${label}: ear socket ${k}`);
    assert(
      Math.abs(Math.hypot(bell.position.x, bell.position.z) - restBellR) < 0.015 &&
      Math.abs(bell.position.y - restBellY) < 0.015,
      `${label}: bell off collar`,
    );
    assert(head.p.distanceTo(neck.p) < 0.56 && neck.p.distanceTo(chest.p) < 0.25 && head.p.distanceTo(chest.p) < 0.72, `${label}: neck cohesion`);

    const curP = cat.bones.map((b) => b.p.clone()), curQ = cat.bones.map((b) => b.q.clone());
    if (prevP) {
      for (let k = 0; k < curP.length; k++) {
        const step = curP[k].distanceTo(prevP[k]), turn = curQ[k].angleTo(prevQ[k]);
        maxStep = Math.max(maxStep, step);
        maxTurn = Math.max(maxTurn, turn);
        assert(step < MAX_STEP, `${label}: teleport on ${cat.bones[k].name} (${step.toFixed(4)})`);
        assert(turn < MAX_TURN, `${label}: rotation flip on ${cat.bones[k].name} (${turn.toFixed(4)} rad)`);
      }
    }
    prevP = curP; prevQ = curQ;
    maxHeadDisp = Math.max(maxHeadDisp, head.p.distanceTo(restHeadP));
    maxHeadTurn = Math.max(maxHeadTurn, head.q.angleTo(restHeadQ));
    if (id === 'wash') washAudit.sample(tick, amount);
    else beatAudits.sample(id, tick, amount);
    if (tick % (SUB * 2) === 0 || tick === steps) minFloorY = Math.min(minFloorY, checkSurfaces(label, bounds));
  }

  assert(maxDiff(rigSnap(cat), restSnap) < 1e-7, `${id}: end != rest`);
  assertCleanAttachments(cat, `${id}@end`);
  summary[id] = {
    steps, maxStep30: +(maxStep * SUB).toFixed(4), maxTurn30: +(maxTurn * SUB).toFixed(4),
    minFloorY: +minFloorY.toFixed(5), maxTongue: +maxTongue.toFixed(4),
    maxHeadDisp: +maxHeadDisp.toFixed(4), maxHeadTurn: +maxHeadTurn.toFixed(4),
    pawLift: pawLift.map((n) => +n.toFixed(3)),
    bounds: [[+bounds.minX.toFixed(1), +bounds.maxX.toFixed(1)], [+bounds.minY.toFixed(1), +bounds.maxY.toFixed(1)]],
  };
}

// 4. Separate tongue & gesture motion checks.
for (const id of CLIPS) {
  const s = summary[id];
  assert(s.maxHeadDisp > 0.04 || s.maxHeadTurn > 0.12 || Math.max(...s.pawLift) > 0.1, `${id}: static clip`);
  if (GROOM.has(id)) assert(s.maxTongue > 0.2 && peakU[id] > 0 && peakU[id] < 1, `${id}: missing grooming tongue`);
}
assert(Math.max(...summary.watch.pawLift) < 1e-6, 'watch lifted a paw');
assert(summary.scratch.pawLift[1] > 0.4 && Math.max(summary.scratch.pawLift[0], summary.scratch.pawLift[2], summary.scratch.pawLift[3]) < 1e-6, 'scratch paw lift mismatch');
washAudit.verify(summary.wash.pawLift);
beatAudits.verify(summary);

// 5. Deterministic mixed repeat seeks and attachment resets.
const probes = [
  ['wash', 0], ['wash', peakU.wash], ['wash', 0.46], ['wash', 1],
  ['scratch', 0.18], ['scratch', 0.48], ['scratch', 0.85],
  ['preen', 0], ['preen', peakU.preen], ['preen', 0.62], ['preen', 1],
  ['watch', 0.22], ['watch', 0.58], ['watch', 0.88],
];
const ref = new Map(probes.map(([id, u]) => {
  const amount = desktopLife(cat, id, u);
  return [`${id}@${u}`, { amount, snap: fullSnap(cat) }];
}));
const dirtiers = [
  () => desktopLife(cat, 'wash', peakU.wash),
  () => desktopLife(cat, 'scratch', 0.48),
  () => desktopLife(cat, 'preen', peakU.preen),
  () => { pose(cat, 232); affectionPose(cat, { time: 1.9, aimX: -0.5, aimY: 0.3, pet: 0.7, side: -1 }); },
  () => shakePose(cat, 41),
  () => yawnPose(cat, 55),
  () => { clearLife(cat); pose(cat, 0); breatheSeated(cat, 0.35); },
];
for (let i = 0; i < probes.length * 2; i++) {
  const [id, u] = probes[(i * 5 + 1) % probes.length];
  dirtiers[i % dirtiers.length]();
  const amount = desktopLife(cat, id, u);
  const want = ref.get(`${id}@${u}`);
  assert.equal(amount, want.amount, `repeat tongue ${id}@${u}`);
  assert(maxDiff(fullSnap(cat), want.snap) < 1e-12, `non-deterministic ${id}@${u}`);
  assertCleanAttachments(cat, `repeat ${id}@${u}`, {
    allowTongue: GROOM.has(id) && amount > 0,
    allowCuff: id === 'scratch' && u > 0 && u < 1,
  });
}
for (const [id, u] of [['wash', peakU.wash], ['preen', peakU.preen], ['scratch', 0.48]]) {
  desktopLife(cat, id, u);
  clearLife(cat);
  assertCleanAttachments(cat, `clearLife(${id})`);
}
assert.equal(tongueMeshes(cat).length, 1, 'expected single GroomingTongue');

// 6. yawnJaw coexistence (desktop.js order) and all four coats.
{
  const c = createKitten(), jaw = yawnJaw(c), yawnPeak = 0.92 * 60;
  const fur = c.joint.head.getObjectByName('Ginger');
  const cavity = c.joint.head.getObjectByName('Yawn'), pink = c.joint.head.getObjectByName('Tongue');
  const yawnOff = (lbl) => {
    assert.equal(fur.morphTargetInfluences[0], 0, lbl);
    assert.equal(c.mouth.morphTargetInfluences[1], 0, lbl);
    assert(!cavity.visible && !pink.visible, lbl);
    assert(c.eyes.flat().every((e) => e.morphTargetInfluences[2] === 0), lbl);
  };
  clearLife(c); jaw(); jaw(yawnPose(c, yawnPeak), yawnPeak);
  assert(cavity.visible && pink.visible && fur.morphTargetInfluences[0] === 1);
  assertCleanAttachments(c, 'yawn active');

  for (const id of ['wash', 'preen']) {
    clearLife(c); jaw();
    assertTongue(c, desktopLife(c, id, peakU[id]), `${id} after yawn`);
    yawnOff(`${id} after yawn`);
    assertCleanAttachments(c, `${id} cuff`, { allowTongue: true });
  }
  desktopLife(c, 'scratch', 0.48);
  yawnOff('scratch after preen');
  assertCleanAttachments(c, 'scratch after preen', { allowCuff: true });

  desktopLife(c, 'watch', 0.48);
  yawnOff('watch after scratch');
  assertCleanAttachments(c, 'watch after scratch');

  desktopLife(c, 'scratch', 0.48);
  clearLife(c); jaw(); pose(c, 0); breatheSeated(c, 0.5);
  yawnOff('rest after scratch');
  assertCleanAttachments(c, 'rest after scratch');

  desktopLife(c, 'wash', peakU.wash);
  clearLife(c); jaw(); jaw(yawnPose(c, yawnPeak), yawnPeak);
  assert(cavity.visible && pink.visible && fur.morphTargetInfluences[0] === 1);
  assertCleanAttachments(c, 'yawn after wash');
}

for (const coat of Object.keys(coats)) {
  const c = createKitten(coat);
  pose(c, 0);
  const rest = rigSnap(c);
  for (const id of CLIPS) {
    desktopLife(c, id, GROOM.has(id) ? peakU[id] : 0.48);
    assert.equal(desktopLife(c, id, 1), 0, `${coat}/${id} end tongue`);
    assert(maxDiff(rigSnap(c), rest) < 1e-7, `${coat}/${id} end pose`);
    assertCleanAttachments(c, `${coat}/${id}@1`);
  }
}

console.dir({ subframes: SUB, clips: CLIPS, ...summary }, { depth: 4 });
