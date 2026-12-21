import assert from 'node:assert/strict';
import * as T from 'three';
import { createKitten } from '../model.js';
import { coats } from '../coats.js';
import { foreLength, pose, tailCount, tailLength, upperLength } from '../motion.js';
import { desktopWalk } from '../desktop-walk.js';
import { clearCarry, desktopCarry, dropTracks } from '../desktop-carry.js';
import { rad, v } from '../shape.js';

const PAW_Y = 0.1173;
const SCALE = 18;
const WIDTH = 224;
const HEIGHT = 144;
const FLOOR = 110;
const CAPTURE_SCALE = SCALE * 2;
const EL = 2;
const AZ = -63;
const TRACKS = { lift: 23, hang: 55, lower: 15, absorb: 31, softLand: 31, cushion: 21, scoop: 25, extend: 25, land: 29 };

function desktopCamera() {
  const camera = new T.OrthographicCamera();
  const h = HEIGHT / CAPTURE_SCALE;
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
  const focus = (FLOOR - HEIGHT / 2) / (CAPTURE_SCALE * Math.cos(EL * rad));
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
const { legs, tail, chest, hips, head, ears, bell } = cat.joint;
const rootMatrix = cat.root.matrix.clone();
const seek = cat.seek;
const seatedChest = chest.p.clone();
const earOffsets = ears.map((b) => b.position.clone());
const bellOffset = bell.position.clone();
const pawOffset = legs.map(({ paw }) => paw.position.length());
const pendant = cat.root.getObjectByName('BellBody');
const heels = legs.map(({ hock, suffix }) => hock.getObjectByName('Heel' + suffix));
const boots = legs.map(({ foot, suffix }) => foot.getObjectByName('RearBoot' + suffix));
const paws = legs.flatMap(({ paw, foot }) => [paw, foot]);
const point = v();

function cuffs() {
  return legs.map(({ hock, suffix }) => hock.getObjectByName('Cuff' + suffix)).filter(Boolean);
}

function visibleMeshes(target = cat) {
  const list = [];
  target.root.traverse((o) => {
    if (o.isMesh && o.visible) list.push(o);
  });
  return list;
}

function snapshot(target = cat) {
  return [
    ...target.bones.flatMap((b) => b.matrixWorld.toArray()),
    ...target.rig.boneMatrices,
    ...target.gaze.flatMap((g) => g.toArray()),
    ...target.whiskers.flat().flatMap((w) => w.quaternion.toArray()),
    ...[target.mouth, ...target.eyes.flat()].flatMap((o) => [...o.position, ...o.morphTargetInfluences]),
    ...target.joint.legs.flatMap(({ hock, foot, suffix }) => {
      const heel = hock.getObjectByName('Heel' + suffix);
      const boot = foot.getObjectByName('RearBoot' + suffix);
      const cuff = hock.getObjectByName('Cuff' + suffix);
      return [...heel.scale.toArray(), ...boot.scale.toArray(), Number(Boolean(cuff?.visible))];
    }),
  ];
}

function maxDiff(a, b) {
  assert.equal(a.length, b.length);
  let best = 0;
  for (let i = 0; i < a.length; i++) {
    const d = Math.abs(a[i] - b[i]);
    assert(Number.isFinite(d));
    if (d > best) best = d;
  }
  return best;
}

function assertFurCleared(label) {
  for (const mesh of cuffs()) assert.equal(mesh.visible, false, `cuff leaked at ${label}`);
  for (const heel of heels) {
    assert(heel.scale.distanceTo(v(1, 1, 1)) < 1e-12, `heel scale leaked at ${label}`);
  }
  for (const boot of boots) {
    assert(boot.scale.distanceTo(v(1, 1, 1)) < 1e-12, `boot scale leaked at ${label}`);
  }
}

// 1. clearCarry on an untouched cat is a clean no-op without adding cuff meshes.
clearCarry(cat);
assert.equal(cuffs().length, 0);
assertFurCleared('untouched');

// 2. Error handling.
assert.throws(() => desktopCarry(cat, 'unknown', 0), RangeError);
assert.throws(() => desktopCarry(cat, 'hang', Number.NaN), RangeError);
assert.throws(() => desktopCarry(cat, 'lift', Number.POSITIVE_INFINITY), RangeError);

// 3. Exact seam continuity across adjacent clips.
pose(cat, 0);
const restSnap = snapshot();
desktopWalk(cat, 'stand', 0);
const standSnap = snapshot();

desktopCarry(cat, 'lift', 0);
assertFurCleared('lift(0)');
assert.equal(maxDiff(snapshot(), restSnap), 0, 'rest -> lift(0) seam');

desktopCarry(cat, 'lift', 1);
const liftEnd = snapshot();
desktopCarry(cat, 'hang', 0);
const hangStart = snapshot();
assert.equal(maxDiff(liftEnd, hangStart), 0, 'lift(1) -> hang(0) seam');

desktopCarry(cat, 'hang', 1);
assert.equal(maxDiff(snapshot(), hangStart), 0, 'hang(1) -> hang(0) loop seam');
desktopCarry(cat, 'hang', 2.25);
const hangQuarter = snapshot();
desktopCarry(cat, 'hang', 0.25);
assert(maxDiff(snapshot(), hangQuarter) < 1e-12, 'hang periodicity');

desktopCarry(cat, 'lower', 0);
assert.equal(maxDiff(snapshot(), hangStart), 0, 'hang(0) -> lower(0) seam');

desktopCarry(cat, 'lower', 1);
assertFurCleared('lower(1)');
const touchSnap = snapshot();
for (const [id, t, reference] of [
  ['scoop', 0, standSnap], ['scoop', 1, touchSnap],
  ['extend', 0, touchSnap], ['extend', 1, hangStart],
  ['cushion', 0, standSnap], ['cushion', 1, standSnap],
]) {
  desktopCarry(cat, id, t);
  assert(maxDiff(snapshot(), reference) < 1e-12, id + ' seam at ' + t);
}
for (const track of ['absorb', 'softLand']) {
  desktopCarry(cat, track, 0);
  assert.equal(maxDiff(snapshot(), touchSnap), 0, track + ' contact seam');
  const footprints = paws.map((b) => b.p.clone());
  const fore = legs[0].paw.p.y;
  const hind = legs[0].foot.p.y;
  for (let k = 1; k <= 30; ++k) {
    desktopCarry(cat, track, k / 30);
    for (const [i, b] of paws.entries()) {
      const p = footprints[i];
      assert(Math.hypot(b.p.x - p.x, b.p.z - p.z) < 1e-7, track + ' foot slip');
    }
    for (const { paw, foot } of legs) {
      assert(Math.abs(paw.p.y - fore) < 1e-7, track + ' lifted front paw');
      if (k >= 3) assert(Math.abs(foot.p.y - hind + 0.085) < 1e-7, track + ' hind contact');
    }
  }
  desktopCarry(cat, track, 1);
  assert.equal(maxDiff(snapshot(), standSnap), 0, track + ' stand seam');
}

desktopCarry(cat, 'land', 0);
assertFurCleared('land(0)');
assert.equal(maxDiff(snapshot(), restSnap), 0, 'grounded release seam');

desktopCarry(cat, 'land', 1);
assertFurCleared('land(1)');
assert.equal(maxDiff(snapshot(), standSnap), 0, 'land(1) -> stand(0) seam');

// 4. Real-time C1 velocity continuity across every carry transition and wrap.
const dSec = 1e-5;
const bonePositions = () => cat.bones.map((b) => b.p.clone());
function assertSmoothJoin(label, beforeFn, atFn, afterFn) {
  beforeFn();
  const before = bonePositions();
  atFn();
  const at = bonePositions();
  afterFn();
  const after = bonePositions();
  for (let i = 0; i < cat.bones.length; i++) {
    const vIn = at[i].clone().sub(before[i]).divideScalar(dSec);
    const vOut = after[i].clone().sub(at[i]).divideScalar(dSec);
    assert(vIn.distanceTo(vOut) < 0.005, `${label} velocity kink on ${cat.bones[i].name}`);
  }
}
assertSmoothJoin(
  'hang wrap',
  () => desktopCarry(cat, 'hang', 1 - dSec / 5.37),
  () => desktopCarry(cat, 'hang', 0),
  () => desktopCarry(cat, 'hang', dSec / 5.37),
);
assertSmoothJoin(
  'lift -> hang',
  () => desktopCarry(cat, 'lift', 1 - dSec / 0.72),
  () => desktopCarry(cat, 'hang', 0),
  () => desktopCarry(cat, 'hang', dSec / 5.37),
);
assertSmoothJoin(
  'extend -> hang',
  () => desktopCarry(cat, 'extend', 1 - dSec / (0.56 * 1.05)),
  () => desktopCarry(cat, 'hang', 0),
  () => desktopCarry(cat, 'hang', dSec / 5.37),
);
assertSmoothJoin(
  'hang -> lower',
  () => desktopCarry(cat, 'hang', 1 - dSec / 5.37),
  () => desktopCarry(cat, 'lower', 0),
  () => desktopCarry(cat, 'lower', dSec / 0.16),
);
assertSmoothJoin(
  'lower -> absorb',
  () => desktopCarry(cat, 'lower', 1 - dSec / 0.16),
  () => desktopCarry(cat, 'absorb', 0),
  () => desktopCarry(cat, 'absorb', dSec / 0.5),
);
assertSmoothJoin(
  'land -> stand',
  () => desktopCarry(cat, 'land', 1 - dSec / 0.5),
  () => desktopCarry(cat, 'land', 1),
  () => desktopWalk(cat, 'stand', 0),
);

// Every row is a separate descent, bracketed by the original grip and first contact.
for (const [id, start, rows, first, steps] of [
  ['fallLift', 'lift', 22, 0, 10], ['fallHang', 'hang', 12, 1, 13],
]) {
  assert.equal(dropTracks[id], (rows - first) * steps);
  for (let row = first; row < rows; row++) {
    desktopCarry(cat, start, row / rows);
    for (let j = 0; j <= steps; j++) {
      const before = bonePositions();
      const turns = cat.bones.map((b) => b.q.clone());
      const label = [id, row, j].join('/');
      if (j === steps) desktopCarry(cat, 'absorb', 0);
      else desktopCarry(cat, id, ((row - first) * steps + j) / (dropTracks[id] - 1));
      for (const [k, b] of cat.bones.entries()) {
        assert(before[k].distanceTo(b.p) < 0.21, label + ' jump ' + b.name);
        assert(turns[k].angleTo(b.q) < 0.23, label + ' twist ' + b.name);
      }
      for (const { haunch, knee, hock, shoulder, elbow, wrist } of legs) {
        assert(knee.p.y < haunch.p.y && knee.p.z > hock.p.z, label + ' knee inversion');
        assert(Math.abs(shoulder.p.distanceTo(elbow.p) - upperLength) < 1e-7, label + ' shoulder');
        assert(Math.abs(elbow.p.distanceTo(wrist.p) - foreLength) < 1e-7, label + ' wrist');
      }
    }
  }
}

// 5. Stateless repeatability (no cross-contamination from other poses or interrupted carry).
for (const [id, t] of [
  ['lift', 0.45],
  ['hang', 0.35],
  ['lower', 0.4],
  ['land', 0.22],
  ['land', 0.65],
]) {
  desktopCarry(cat, id, t);
  const expected = snapshot();
  pose(cat, 232);
  desktopCarry(cat, 'hang', 0.6);
  desktopCarry(cat, id, t);
  assert.equal(maxDiff(snapshot(), expected), 0, `stateless repeat ${id}(${t})`);
}

// 6. Mid-air interruption + clearCarry leaves zero cuff/scale residue for other poses.
desktopCarry(cat, 'hang', 0.5);
assert.equal(cuffs().length, 2);
assert(cuffs().every((m) => m.visible));
clearCarry(cat);
assertFurCleared('after clearCarry');
pose(cat, 0);
assert.equal(maxDiff(snapshot(), restSnap), 0, 'clearCarry restores clean rest');

// 7. Lower visibly braces paws compared to hang before gathering.
desktopCarry(cat, 'hang', 0);
const hangPawY = paws.map((b) => v(0, 0, 1).applyQuaternion(b.q).y);
desktopCarry(cat, 'lower', 0.35);
paws.forEach((b, i) => {
  assert(
    v(0, 0, 1).applyQuaternion(b.q).y > hangPawY[i] + 0.12,
    `expected bracing uncurl on ${b.name}`,
  );
});

// 8. Full anatomy, no net lift/translation, framing, bell clearance, floor and blink checks.
const stats = {};
let landSquashed = false;
let minX = Infinity;
let maxX = -Infinity;
let minY = Infinity;
let maxY = -Infinity;

for (const [id, count] of Object.entries(TRACKS)) {
  let prev = null;
  let peak = 0;
  let minBellGap = Infinity;
  let minLandY = Infinity;

  // Test both exact desktop capture frames and dense subframes.
  const samples = [];
  for (let i = 0; i < count; i++) samples.push({ t: i / (count - 1), capture: true });
  for (let k = 0; k <= 64; k++) samples.push({ t: k / 64, capture: false });

  for (const { t, capture } of samples) {
    const label = `${id}(${t.toFixed(3)})`;
    desktopCarry(cat, id, t);
    assert.equal(cat.seek, seek);
    assert(cat.root.matrix.equals(rootMatrix), `root moved at ${label}`);

    for (const b of cat.bones) {
      for (const n of [...b.p.toArray(), ...b.q.toArray(), ...b.matrixWorld.elements]) {
        assert(Number.isFinite(n), `non-finite ${b.name} at ${label}`);
      }
      assert(b.getWorldPosition(point).distanceTo(b.p) < 1e-8, `syncBones ${b.name} at ${label}`);
      assert(Math.abs(b.q.length() - 1) < 1e-8, `unit quat ${b.name} at ${label}`);
    }
    for (const [i, ear] of ears.entries()) {
      assert(ear.position.distanceTo(earOffsets[i]) < 1e-7, `ear socket ${i} at ${label}`);
    }
    assert(bell.position.distanceTo(bellOffset) < 1e-7, `bell socket at ${label}`);
    for (const eye of cat.eyes.flat()) {
      const [half, shut] = eye.morphTargetInfluences;
      assert(half >= 0 && shut >= 0 && half + shut <= 1.00001, `eye weights at ${label}`);
    }
    const smile = cat.mouth.morphTargetInfluences[0];
    assert(smile >= 0 && smile <= 1, `mouth weight at ${label}`);

    const onSnow = id === 'land' || id === 'absorb' || id === 'softLand' || id === 'cushion';
    if (id === 'lift' || id === 'hang') {
      assert(chest.p.distanceTo(seatedChest) < 1e-8, `net chest travel at ${label}`);
    } else if (onSnow) {
      assertFurCleared(label);
      if (t > 0.15 && t < 0.3 && chest.p.y < seatedChest.y - 0.06) landSquashed = true;
      const load = paws.reduce((sum, b) => sum + Math.max(0, Math.min(1, 1 - SCALE * (b.p.y - PAW_Y))), 0);
      assert(load > 0.5, `missing floor support at ${label}`);
    }

    if (id === 'hang') {
      assert(cuffs().every((m) => m.visible), `cuff hidden during hang at ${label}`);
      assert.equal(cat.eyes[0][0].morphTargetInfluences[1], 0, 'no unscheduled blink');
      const body = cat.bones.map(b => b.matrixWorld.toArray());
      for (const lids of ['hangHalf', 'hangShut']) {
        desktopCarry(cat, lids, t);
        assert.deepEqual(cat.bones.map(b => b.matrixWorld.toArray()), body, 'blink interrupted sway');
        for (const eye of cat.eyes.flat()) {
          const [half, shut] = eye.morphTargetInfluences;
          assert(lids === 'hangShut' ? shut === 1 : half > 0.7 && shut < 0.1);
        }
      }
      desktopCarry(cat, 'hang', t);
    }

    // Bone lengths, IK reach, thigh-heel containment.
    for (const [i, { shoulder, elbow, wrist, paw, haunch, hock }] of legs.entries()) {
      assert(Math.abs(shoulder.p.distanceTo(elbow.p) - upperLength) < 1e-7, `upper arm at ${label}`);
      assert(Math.abs(elbow.p.distanceTo(wrist.p) - foreLength) < 1e-7, `forearm at ${label}`);
      assert(Math.abs(paw.position.length() - pawOffset[i]) < 1e-7, `paw offset at ${label}`);
      assert(shoulder.p.distanceTo(wrist.p) < upperLength + foreLength - 0.005, `locked elbow at ${label}`);
      const local = haunch.worldToLocal(point.copy(hock.p));
      const h = local.y / 0.52;
      assert(
        Math.hypot(local.x / 0.32, h, (local.z + 0.037 * h) / 0.517) < (onSnow ? 1.02 : 1),
        `detached heel at ${label}`,
      );
    }
    for (let k = 1; k <= tailCount; k++) {
      assert(
        Math.abs(tail[k].p.distanceTo(tail[k - 1].p) - tailLength / tailCount) < 1e-8,
        `tail length ${k} at ${label}`,
      );
    }

    // Surfaces: bell clearance, floor clearance on grounded poses, desktop capture bounds.
    const center = pendant.getWorldPosition(v());
    for (const mesh of visibleMeshes()) {
      const pos = mesh.geometry.attributes.position;
      for (let j = 0; j < pos.count; j++) {
        mesh.getVertexPosition(j, point).applyMatrix4(mesh.matrixWorld);
        if (onSnow || (id === 'lift' && t === 0) || (id === 'lower' && t === 1)) {
          minLandY = Math.min(minLandY, point.y);
          assert(point.y >= -1e-6, `${mesh.name} below floor (${point.y}) at ${label}`);
        }
        if (mesh.name.startsWith('Sleeve') || mesh.name === 'Bib') {
          minBellGap = Math.min(minBellGap, point.distanceTo(center));
        }
        if (capture) {
          point.project(camera);
          const px = ((point.x + 1) * WIDTH) / 2;
          const py = ((1 - point.y) * HEIGHT) / 2;
          minX = Math.min(minX, px);
          maxX = Math.max(maxX, px);
          minY = Math.min(minY, py);
          maxY = Math.max(maxY, py);
          assert(
            px >= 2 && px < WIDTH - 2 && py >= 2 && py < HEIGHT - 2,
            `${mesh.name} clipped desktop frame at (${px.toFixed(1)}, ${py.toFixed(1)}) on ${label}`,
          );
        }
      }
    }
    assert(minBellGap > 0.129, `bell gap ${minBellGap} at ${label}`);

    if (capture) {
      const cur = bonePositions();
      if (prev) {
        for (let k = 0; k < cur.length; k++) peak = Math.max(peak, cur[k].distanceTo(prev[k]));
      }
      prev = cur;
    }
  }
  stats[id] = {
    frames: count,
    peak: +peak.toFixed(4),
    minBellGap: +minBellGap.toFixed(4),
    ...(Number.isFinite(minLandY) ? { minFloorY: +minLandY.toFixed(6) } : {}),
  };
}

assert(landSquashed, 'expected soft landing compression during land');

// 9. All four coats work cleanly and clearCarry restores each one.
for (const coat of Object.keys(coats)) {
  const c = createKitten(coat);
  desktopCarry(c, 'hang', 0.35);
  const coatCuffs = c.joint.legs.map(({ hock, suffix }) => hock.getObjectByName('Cuff' + suffix));
  assert(coatCuffs.every((m) => m && m.visible), `missing cuff on ${coat}`);
  const col = coatCuffs[0].geometry.attributes.color;
  assert(col && col.count > 0 && Number.isFinite(col.getX(0)), `invalid cuff colors on ${coat}`);
  desktopCarry(c, 'land', 1);
  assert(coatCuffs.every((m) => !m.visible), `cuff leaked after land on ${coat}`);
  desktopCarry(c, 'hang', 0.2);
  clearCarry(c);
  assert(coatCuffs.every((m) => !m.visible), `cuff leaked after clearCarry on ${coat}`);
}

console.log({
  seams: 'exact-zero',
  bounds: { x: [+minX.toFixed(1), +maxX.toFixed(1)], y: [+minY.toFixed(1), +maxY.toFixed(1)] },
  landSquashed,
  stats,
});
