import assert from 'node:assert/strict';
import { createKitten } from '../model.js';
import { pose, tailCount, tailLength } from '../motion.js';
import { asleepAt, curlPose } from '../curl-pose.js';
import { desktopPlay } from '../desktop-play.js';
import { react, reactions } from '../desktop-idle.js';
import { rad, v } from '../shape.js';

const cat = createKitten();
const { lumbar, ribs, chest, neck, head, ears, bell, legs, tail } = cat.joint;
const paws = legs.flatMap(({ paw, foot }) => [paw, foot]), support = [...paws, ...tail];
const step = tailLength / tailCount, link = v(0, 0, step), tmp = v();
const az = -63 * rad, el = 2 * rad, right = v(Math.cos(az), 0, -Math.sin(az));
const up = v(-Math.sin(az) * Math.sin(el), Math.cos(el), -Math.cos(az) * Math.sin(el));
const forward = () => v(0, 0, 1).applyQuaternion(head.q);
const snap = (bones) => bones.map((b) => b.matrixWorld.clone());
const same = (bones, ref, label) => bones.forEach((b, i) =>
  assert(b.matrixWorld.elements.every((x, j) => Math.abs(x - ref[i].elements[j]) < 1e-8), `${label}: ${b.name}`));
const sweep = (base, id, fn) => { for (let i = 0, n = reactions[id][1]; i < n; i++) { const u = i / (n - 1); base(); react(cat, id, u); fn(u); } };
const sit = () => pose(cat, 0), loaf = () => curlPose(cat, 110, { nesting: true });
const sleep = () => curlPose(cat, asleepAt, { nesting: true }), summary = {};

// 1. Sitting swish and stalking tailTip: constant link length, fixed root, real tip motion.
for (const [id, base] of [['swish', sit], ['tailTip', () => desktopPlay(cat, 'stalk', 1)]]) {
  base();
  const anchor = [tail[0], ...paws], fixed = snap(anchor), tip0 = tail.at(-1).p.clone();
  let maxTip = 0, maxScreen = 0;
  sweep(base, id, (u) => {
    same(anchor, fixed, `${id} anchor`);
    for (let k = 1; k <= tailCount; k++) {
      assert(Math.abs(tail[k].p.distanceTo(tail[k - 1].p) - step) < 1e-7 && tail[k].position.distanceTo(link) < 1e-7, `${id} tail ${k}`);
      assert(tail[k].getWorldPosition(tmp).distanceTo(tail[k].p) < 1e-8, `${id} sync ${k}`);
    }
    const d = tmp.subVectors(tail.at(-1).p, tip0);
    if (u === 0 || u === 1) assert(d.length() < 1e-7, `${id} seam u=${u}`);
    maxTip = Math.max(maxTip, d.length());
    maxScreen = Math.max(maxScreen, Math.hypot(d.dot(right), d.dot(up)));
  });
  assert(maxTip > 0.06 && maxScreen > 0.05, `${id} tip motion (3d=${maxTip.toFixed(4)}, screen=${maxScreen.toFixed(4)})`);
  summary[id] = { maxTip: +maxTip.toFixed(4), maxScreen: +maxScreen.toFixed(4) };
}

// 2. Sitting glances: opposite directions and eyes lead the head.
sit();
const restLook = forward().dot(right), restHeadQ = head.q.clone(), restGaze = cat.gaze.map((g) => g.clone());
const sitFixed = snap(support), sockets = [bell, ...ears].map((b) => b.position.clone());
for (const [id, side] of [['lookLeft', -1], ['lookRight', 1]]) {
  sit(); react(cat, id, 0.12);
  assert(head.q.angleTo(restHeadQ) < 1e-8 && cat.gaze.every((g, i) => (g.x - restGaze[i].x) * side > 0.005), `${id} eyes lead`);
  let gazePeak = 0, gazePeakU = 0, headPeak = 0, headPeakU = 0;
  sweep(sit, id, (u) => {
    same(support, sitFixed, `${id} support`);
    assert([bell, ...ears].every((b, i) => b.position.distanceTo(sockets[i]) < 1e-8) && cat.gaze.every((g) => g.length() < 0.072), `${id} rig`);
    const gd = (cat.gaze[0].x - restGaze[0].x) * side, hd = head.q.angleTo(restHeadQ);
    if (u === 0) assert(hd < 1e-8 && cat.gaze.every((g, i) => g.distanceTo(restGaze[i]) < 1e-8), `${id} start`);
    if (gd > gazePeak) [gazePeak, gazePeakU] = [gd, u];
    if (hd > headPeak) [headPeak, headPeakU] = [hd, u];
  });
  const lookDelta = forward().dot(right) - restLook, gazeEnd = (cat.gaze[0].x - restGaze[0].x) * side;
  assert(lookDelta * side > 0.15 && gazeEnd > 0.01 && gazeEnd < gazePeak && gazePeakU < headPeakU, `${id} glance`);
  summary[id] = { lookDelta: +lookDelta.toFixed(4), gazePeakU: +gazePeakU.toFixed(2), headPeakU };
}

// 3. Loaf blink: paws and tail fixed while heavy lids close without reopening first.
loaf();
const loafFixed = snap(support), loafGaze = cat.gaze.map((g) => g.clone());
const baseLids = cat.eyes.flat().map((e) => [...e.morphTargetInfluences]);
assert(baseLids.every(([drowsy, shut]) => drowsy > 0.5 && shut === 0), 'loaf base heavy lids');
let maxShut = 0;
sweep(loaf, 'loafBlink', (u) => {
  same(support, loafFixed, 'loafBlink support');
  cat.eyes.flat().forEach((e, i) => {
    const [drowsy, shut] = e.morphTargetInfluences;
    assert(drowsy >= 0 && shut >= 0 && drowsy + shut <= 1 + 1e-6 && drowsy + shut >= baseLids[i][0] - 1e-6, 'loafBlink lids');
    if (u === 0 || u === 1) assert(Math.abs(drowsy - baseLids[i][0]) < 1e-7 && shut < 1e-7, 'loafBlink seam');
    maxShut = Math.max(maxShut, shut);
  });
  if (u === 0 || u === 1) assert(cat.gaze.every((g, i) => g.distanceTo(loafGaze[i]) < 1e-7), 'loafBlink gaze');
});
assert(maxShut > 0.98, `loafBlink never closed: ${maxShut}`);
summary.loafBlink = { maxShut: +maxShut.toFixed(3) };

// 4. Sleep sigh: torso breathes without waking or lifting the chin.
sleep();
const sleepBones = [head, neck, bell, ...support], sleepFixed = snap(sleepBones);
const sleepEars = ears.map((e) => e.position.clone()), baseTorso = [lumbar.p.y, ribs.p.y, chest.p.y];
const range = baseTorso.map(() => [Infinity, -Infinity]);
sweep(sleep, 'sleepSigh', (u) => {
  same(sleepBones, sleepFixed, 'sleepSigh fixed');
  assert(ears.every((e, i) => e.position.distanceTo(sleepEars[i]) < 1e-8), 'sleepSigh ears');
  assert(cat.eyes.flat().every((e) => e.morphTargetInfluences[0] === 0 && e.morphTargetInfluences[1] === 1) && cat.gaze.every((g) => !g.length()), 'sleepSigh awake');
  [lumbar.p.y, ribs.p.y, chest.p.y].forEach((y, i) => {
    range[i] = [Math.min(range[i][0], y - baseTorso[i]), Math.max(range[i][1], y - baseTorso[i])];
    if (u === 0 || u === 1) assert(Math.abs(y - baseTorso[i]) < 1e-7, `sleepSigh seam u=${u}`);
  });
});
assert(range[0][0] < -0.012 && range[0][1] > 0.008 && range[1][0] < -0.025 && range[1][1] > 0.015 && range[2][0] < -0.015 && range[2][1] > 0.01, 'sleepSigh breath');
summary.sleepSigh = { ribsDelta: range[1].map((n) => +n.toFixed(4)) };
console.log('desktop-idle passed', summary);
