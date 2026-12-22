import assert from 'node:assert/strict';
import * as T from 'three';
import { analyzeSwings } from './motion-swings.mjs';
import { v } from '../shape.js';

const clamp01 = (x) => (x <= 0 ? 0 : x >= 1 ? 1 : x);
const tailRadius = (u) => 0.182 - 0.064 * clamp01((u - 0.19) / 0.806);
const onset = (values, minVal) => values.findIndex((x) => x >= minVal);

function firstPeak(values, tol, minVal) {
  const peak = analyzeSwings(values, tol).turns.find(
    (turn) => turn.kind === 'peak' && turn.value >= minVal,
  );
  return peak ? peak.tick : -1;
}

function pointToSegmentDist(p, a, b, ab) {
  ab.subVectors(b, a);
  const lenSq = ab.lengthSq();
  const proj = (p.x - a.x) * ab.x + (p.y - a.y) * ab.y + (p.z - a.z) * ab.z;
  const t = lenSq > 1e-12 ? clamp01(proj / lenSq) : 0;
  const dx = p.x - (a.x + ab.x * t);
  const dy = p.y - (a.y + ab.y * t);
  const dz = p.z - (a.z + ab.z * t);
  return Math.hypot(dx, dy, dz);
}

function signedSkullDist(localPt, skullSamples) {
  let bestSq = Infinity;
  let best = null;
  for (const s of skullSamples) {
    const dx = localPt.x - s[0];
    const dy = localPt.y - s[1];
    const dz = localPt.z - s[2];
    const distSq = dx * dx + dy * dy + dz * dz;
    if (distSq < bestSq) {
      bestSq = distSq;
      best = s;
    }
  }
  const dist = Math.sqrt(bestSq);
  const dot =
    (localPt.x - best[0]) * best[3] +
    (localPt.y - best[1]) * best[4] +
    (localPt.z - best[2]) * best[5];
  return dot < 0 ? -dist : dist;
}

// Closest unsigned gap and deepest signed overlap between morphed tongue tip
// vertices (uv.y >= 0.74) and the live deformed SkinnedMesh Coat triangles.
function createCoatContact(cat) {
  const coat = cat.root.getObjectByName('Coat');
  const coatIdx = coat.geometry.index.array;
  const coatPts = Array.from({ length: coat.geometry.attributes.position.count }, () => v());
  const tipBox = new T.Box3();
  const tri = new T.Triangle();
  const closestPt = v();
  const delta = v();
  const normal = v();
  let tipIdx = null;
  let tipPts = [];

  return (blade, limit = 0.25) => {
    if (!blade || !blade.visible) return { gap: Infinity, depth: Infinity };
    if (!tipIdx) {
      const uv = blade.geometry.attributes.uv;
      tipIdx = [];
      tipPts = [];
      for (let i = 0; i < uv.count; i += 2) {
        if (uv.getY(i) >= 0.74) {
          tipIdx.push(i);
          tipPts.push(v());
        }
      }
    }

    tipBox.makeEmpty();
    for (let i = 0; i < tipIdx.length; i++) {
      blade.getVertexPosition(tipIdx[i], tipPts[i]).applyMatrix4(blade.matrixWorld);
      tipBox.expandByPoint(tipPts[i]);
    }
    tipBox.expandByScalar(limit);

    for (let i = 0; i < coatPts.length; i++) {
      coat.getVertexPosition(i, coatPts[i]).applyMatrix4(coat.matrixWorld);
    }

    const nearby = [];
    for (let i = 0; i < coatIdx.length; i += 3) {
      const a = coatPts[coatIdx[i]];
      const b = coatPts[coatIdx[i + 1]];
      const c = coatPts[coatIdx[i + 2]];
      const minX = Math.min(a.x, b.x, c.x);
      const maxX = Math.max(a.x, b.x, c.x);
      if (maxX < tipBox.min.x || minX > tipBox.max.x) continue;
      const minY = Math.min(a.y, b.y, c.y);
      const maxY = Math.max(a.y, b.y, c.y);
      if (maxY < tipBox.min.y || minY > tipBox.max.y) continue;
      const minZ = Math.min(a.z, b.z, c.z);
      const maxZ = Math.max(a.z, b.z, c.z);
      if (maxZ < tipBox.min.z || minZ > tipBox.max.z) continue;
      nearby.push({ a, b, c, minX, minY, minZ, maxX, maxY, maxZ });
    }

    let gap = limit;
    let depth = limit;
    const limitSq = limit * limit;
    for (const pt of tipPts) {
      let bestSq = limitSq;
      let sign = 1;
      for (const t of nearby) {
        const dx = pt.x < t.minX ? t.minX - pt.x : pt.x > t.maxX ? pt.x - t.maxX : 0;
        const dy = pt.y < t.minY ? t.minY - pt.y : pt.y > t.maxY ? pt.y - t.maxY : 0;
        const dz = pt.z < t.minZ ? t.minZ - pt.z : pt.z > t.maxZ ? pt.z - t.maxZ : 0;
        if (dx * dx + dy * dy + dz * dz > bestSq) continue;
        tri.set(t.a, t.b, t.c);
        tri.closestPointToPoint(pt, closestPt);
        const distSq = closestPt.distanceToSquared(pt);
        if (distSq < bestSq) {
          bestSq = distSq;
          const dot = delta.subVectors(pt, closestPt).dot(tri.getNormal(normal));
          sign = dot < 0 ? -1 : 1;
        }
      }
      const dist = Math.sqrt(bestSq);
      if (dist < gap) gap = dist;
      if (sign * dist < depth) depth = sign * dist;
    }

    return { gap, depth };
  };
}

// Pose-measured beat checks for scratch, preen, and watch over the 120 Hz sweep.
export function createBeatAudits(cat, { sub, pawY, findSpans }) {
  const { head, ears, legs, tail } = cat.joint;
  const nSeg = tail.length - 1;
  const boot = cat.root.getObjectByName('RearBootR');
  const heel = cat.root.getObjectByName('HeelR');
  const earMeshes = ears[0].children.filter((o) => o.isMesh);

  const skull = [];
  const { position: gp, normal: gn } = head.getObjectByName('Ginger').geometry.attributes;
  for (let i = 0; i < gp.count; i += 8) {
    if (gp.getX(i) <= 0.15 && gp.getY(i) > -0.45) {
      skull.push([gp.getX(i), gp.getY(i), gp.getZ(i), gn.getX(i), gn.getY(i), gn.getZ(i)]);
    }
  }

  const coatContact = createCoatContact(cat);
  const restHeadQ = head.q.clone();
  const invRestQ = restHeadQ.clone().invert();
  const restEarRel = ears.map((e) => invRestQ.clone().multiply(e.q));
  const restGaze = cat.gaze.map((g) => g.clone());

  const invHead = new T.Matrix4();
  const relQ = new T.Quaternion();
  const invH = new T.Quaternion();
  const prevPreenQ = new T.Quaternion();
  const euler = new T.Euler();
  const p = v();
  const p2 = v();
  const ab = v();

  const scratch = { footY: [], earDist: [], skullMin: Infinity, tailClr: Infinity };
  const preen = { tongue: [], headAng: [], headRate: [], coatContact: [] };
  const watch = { earAct: [], gazeX: [], gazeMag: [], headAng: [], headYaw: [], maxGazeSplit: 0 };

  function sampleScratch(tick) {
    const fy = legs[0].foot.p.y;
    scratch.footY.push(fy);
    if (tick % sub !== 0) return;

    const bootW = [];
    for (const mesh of [boot, heel]) {
      const pos = mesh.geometry.attributes.position;
      for (let i = 0; i < pos.count; i += 16) {
        mesh.getVertexPosition(i, p).applyMatrix4(mesh.matrixWorld);
        if (mesh === boot) bootW.push(p.clone());
        for (let k = 0; k < nSeg; k++) {
          const clr = pointToSegmentDist(p, tail[k].p, tail[k + 1].p, ab) - tailRadius((k + 0.5) / nSeg);
          if (clr < scratch.tailClr) scratch.tailClr = clr;
        }
      }
    }

    let minEar = Infinity;
    if (fy > pawY + 0.4) {
      for (const em of earMeshes) {
        const ep = em.geometry.attributes.position;
        for (let i = 0; i < ep.count; i += 24) {
          em.getVertexPosition(i, p2).applyMatrix4(em.matrixWorld);
          for (const pt of bootW) {
            const dist = pt.distanceTo(p2);
            if (dist < minEar) minEar = dist;
          }
        }
      }

      invHead.copy(head.matrixWorld).invert();
      for (const pt of bootW) {
        p.copy(pt).applyMatrix4(invHead);
        const sd = signedSkullDist(p, skull);
        if (sd < scratch.skullMin) scratch.skullMin = sd;
      }
    }
    scratch.earDist.push(minEar);
  }

  function samplePreen(tick, amount) {
    preen.tongue.push(amount);
    preen.headAng.push(head.q.angleTo(restHeadQ));
    preen.headRate.push(preen.headRate.length ? head.q.angleTo(prevPreenQ) * sub : 0);
    prevPreenQ.copy(head.q);
    if (tick % sub !== 0) return;
    if (amount >= 0.25) {
      preen.coatContact.push(coatContact(head.getObjectByName('GroomingTongue')));
    } else {
      preen.coatContact.push(null);
    }
  }

  function sampleWatch() {
    watch.headAng.push(head.q.angleTo(restHeadQ));
    euler.setFromQuaternion(relQ.multiplyQuaternions(invRestQ, head.q), 'YXZ');
    watch.headYaw.push(euler.y);

    invH.copy(head.q).invert();
    let maxEar = 0;
    for (let i = 0; i < ears.length; i++) {
      const ang = relQ.multiplyQuaternions(invH, ears[i].q).angleTo(restEarRel[i]);
      if (ang > maxEar) maxEar = ang;
    }
    watch.earAct.push(maxEar);

    const dx0 = cat.gaze[0].x - restGaze[0].x;
    const dy0 = cat.gaze[0].y - restGaze[0].y;
    const dx1 = cat.gaze[1].x - restGaze[1].x;
    const dy1 = cat.gaze[1].y - restGaze[1].y;
    watch.gazeX.push(0.5 * (dx0 + dx1));
    watch.gazeMag.push(Math.hypot(0.5 * (dx0 + dx1), 0.5 * (dy0 + dy1)));

    const eyesOpen = cat.eyes.every(
      ([eye]) => eye.morphTargetInfluences[0] + eye.morphTargetInfluences[1] < 0.05,
    );
    if (eyesOpen) {
      watch.maxGazeSplit = Math.max(watch.maxGazeSplit, Math.hypot(dx0 - dx1, dy0 - dy1));
    }
  }

  function sample(id, tick, amount) {
    if (id === 'scratch') {
      sampleScratch(tick);
      return;
    }
    if (id === 'preen') {
      samplePreen(tick, amount);
      return;
    }
    if (id === 'watch') {
      sampleWatch();
    }
  }

  function verifyScratch() {
    // Scratch: single controlled lift, 5 high strokes near EarR, smooth single descent, clear of head & tail.
    const lifted = findSpans(scratch.footY.length, (t) => scratch.footY[t] > pawY + 0.02);
    assert.equal(lifted.length, 1, `scratch: expected 1 lifted span, got ${lifted.length}`);

    const [{ start: liftStart, end: liftEnd }] = lifted;
    const sw = analyzeSwings(scratch.footY, 0.06);
    const peaks = sw.turns.filter((t) => t.kind === 'peak');
    const troughs = sw.turns.filter((t) => t.kind === 'trough');
    assert(
      sw.ups === 6 &&
        sw.downs === 6 &&
        peaks.length === 6 &&
        troughs.length === 5 &&
        troughs.every((t) => t.value > pawY + 0.7),
      `scratch: expected 5 high strokes (${sw.ups}/${sw.downs})`,
    );

    const liftSw = analyzeSwings(scratch.footY.slice(0, peaks[0].tick + 1), 0.03);
    const lastPeak = peaks.at(-1).tick;
    const dropSw = analyzeSwings(scratch.footY.slice(lastPeak), 0.03);
    assert(
      liftSw.ups === 1 && liftSw.downs === 0 && (peaks[0].tick - liftStart) / sub >= 10,
      `scratch: bad lift (${liftSw.ups}/${liftSw.downs})`,
    );
    assert(
      dropSw.ups === 0 && dropSw.downs === 1 && (liftEnd - lastPeak) / sub >= 10,
      `scratch: bad descent (${dropSw.ups}/${dropSw.downs})`,
    );

    let touch = liftEnd;
    while (touch + 1 < scratch.footY.length && scratch.footY[touch + 1] > pawY + 1e-4) touch++;
    let maxDropV = 0;
    for (let t = lastPeak + 1; t <= touch; t++) {
      maxDropV = Math.max(maxDropV, (scratch.footY[t - 1] - scratch.footY[t]) * sub);
    }
    const landV = scratch.footY[Math.max(lastPeak, touch - sub)] - scratch.footY[touch];
    assert(
      landV < 0.6 * maxDropV,
      `scratch: abrupt landing (${landV.toFixed(4)} vs ${maxDropV.toFixed(4)})`,
    );

    const minEar = Math.min(...scratch.earDist);
    assert(minEar < 0.1, `scratch: paw missed EarR (${minEar.toFixed(4)})`);
    for (let i = 0; i < 5; i++) {
      const f0 = Math.floor(peaks[i].tick / sub);
      const f1 = Math.ceil(peaks[i + 1].tick / sub) + 1;
      const strokeMin = Math.min(...scratch.earDist.slice(f0, f1));
      assert(strokeMin < 0.15, `scratch stroke #${i + 1}: missed EarR (${strokeMin.toFixed(4)})`);
    }

    assert(
      Number.isFinite(scratch.skullMin) && scratch.skullMin > -0.03,
      `scratch: buried in head (${scratch.skullMin.toFixed(4)})`,
    );
    assert(scratch.tailClr > 0.02, `scratch: clipped tail (${scratch.tailClr.toFixed(4)})`);
  }

  function verifyPreen(summary) {
    // Preen: planted paws, 4 separated licks on deformed Coat, clean turn-in and return.
    assert(Math.max(...summary.preen.pawLift) < 1e-6, 'preen lifted a paw');

    const bursts = findSpans(preen.tongue.length, (t) => preen.tongue[t] > 0.05);
    const pSw = analyzeSwings(preen.tongue, 0.15);
    assert(
      bursts.length === 4 && pSw.ups === 4 && pSw.downs === 4,
      `preen: expected 4 licks (${bursts.length}, ${pSw.ups}/${pSw.downs})`,
    );

    for (let i = 0; i < 3; i++) {
      const a = bursts[i].end;
      const b = bursts[i + 1].start;
      const separated = preen.tongue
        .slice(a, b + 1)
        .some((x, k) => (a + k) % sub === 0 && x <= 1e-6);
      assert(separated, `preen: licks ${i + 1}-${i + 2} not separated at 30fps`);
    }

    for (const [i, { start, end }] of bursts.entries()) {
      const frames = (end - start + 1) / sub;
      const peak = Math.max(...preen.tongue.slice(start, end + 1));
      const turn = Math.min(...preen.headAng.slice(start, end + 1));
      assert(
        frames >= 6 && peak >= 0.4 && turn > 0.8,
        `preen lick #${i + 1}: weak/unturned (f=${frames}, peak=${peak.toFixed(2)}, turn=${turn.toFixed(2)})`,
      );

      // Sustained 30 Hz proximity of the morphed tongue tip to the deformed Coat surface.
      const coreMin = Math.max(0.25, peak * 0.5);
      const firstFrame = Math.ceil(start / sub);
      const lastFrame = Math.floor(end / sub);
      let activeFrames = 0;
      let nearFrames = 0;
      let coreFrames = 0;
      let minGap = Infinity;
      let maxCoreGap = 0;
      let minDepth = Infinity;

      for (let frame = firstFrame; frame <= lastFrame; frame++) {
        const amt = preen.tongue[frame * sub];
        if (amt < 0.25) continue;
        const contact = preen.coatContact[frame];
        const gap = contact ? contact.gap : Infinity;
        const depth = contact ? contact.depth : Infinity;
        activeFrames++;
        if (gap < 0.03) nearFrames++;
        if (gap < minGap) minGap = gap;
        if (depth < minDepth) minDepth = depth;
        if (amt >= coreMin) {
          coreFrames++;
          if (gap > maxCoreGap) maxCoreGap = gap;
        }
      }

      const nearRatio = activeFrames > 0 ? nearFrames / activeFrames : 0;
      const nearInfo = `near=${nearFrames}/${activeFrames}, minGap=${minGap.toFixed(4)}`;
      assert(
        activeFrames >= 5 && nearFrames >= 5 && nearRatio >= 0.7 && minGap < 0.02,
        `preen lick #${i + 1}: tongue tip missed Coat (${nearInfo})`,
      );
      const coreInfo = `maxCoreGap=${maxCoreGap.toFixed(4)}, core=${coreFrames}`;
      assert(
        coreFrames >= 3 && maxCoreGap < 0.04,
        `preen lick #${i + 1}: tongue tip lifted off Coat mid-lick (${coreInfo})`,
      );
      assert(
        minDepth > -0.035,
        `preen lick #${i + 1}: tongue tip buried in Coat (minDepth=${minDepth.toFixed(4)})`,
      );
    }

    const firstStart = bursts[0].start;
    const lastEnd = bursts.at(-1).end;
    const minHeldTurn = Math.min(...preen.headAng.slice(firstStart, lastEnd + 1));
    assert(
      minHeldTurn > 0.8,
      `preen: head turned away between licks (min=${minHeldTurn.toFixed(2)})`,
    );

    const lickRates = preen.headRate.slice(firstStart + 1, lastEnd + 1);
    const maxHeadRate = Math.max(...lickRates);
    const maxHeadFrame = (firstStart + 1 + lickRates.indexOf(maxHeadRate)) / sub;
    assert(
      maxHeadRate < 0.1,
      `preen: abrupt head turn (${maxHeadRate.toFixed(4)} rad/f at f${maxHeadFrame.toFixed(2)})`,
    );

    const approach = analyzeSwings(preen.headAng.slice(0, firstStart + 1), 0.1);
    assert(
      approach.ups === 1 && approach.downs === 0,
      `preen: uneven head turn-in (${approach.ups}/${approach.downs})`,
    );

    const ret = analyzeSwings(preen.headAng.slice(lastEnd), 0.1);
    assert(
      ret.ups === 0 && ret.downs === 1,
      `preen: uneven head return (${ret.ups}/${ret.downs})`,
    );

    const headEnv = analyzeSwings(preen.headAng, 0.3);
    assert(
      headEnv.ups === 1 && headEnv.downs === 1,
      `preen: head oscillated (${headEnv.ups}/${headEnv.downs})`,
    );
  }

  function verifyWatch() {
    // Watch: initial ear/gaze orientation and first peak lead head turn, conjugate gaze, smooth return.
    const headPeak = firstPeak(watch.headAng, 0.06, 0.25);
    const earPeak = firstPeak(watch.earAct, 0.02, 0.15);
    const gazePeak = firstPeak(watch.gazeMag, 0.006, 0.025);
    assert(
      earPeak > 0 && gazePeak > 0 && headPeak > 0,
      `watch: missing first peak (ear=${earPeak}, gaze=${gazePeak}, head=${headPeak})`,
    );

    const earOn = onset(watch.earAct, watch.earAct[earPeak] * 0.25);
    const gazeOn = onset(watch.gazeMag, watch.gazeMag[gazePeak] * 0.25);
    const headOn = onset(watch.headAng, watch.headAng[headPeak] * 0.25);
    assert(
      earOn + sub < headOn && earPeak < headPeak,
      `watch: ear did not lead head (${earOn}/${earPeak} vs ${headOn}/${headPeak})`,
    );
    assert(
      gazeOn + sub < headOn && gazePeak < headPeak,
      `watch: gaze did not lead head (${gazeOn}/${gazePeak} vs ${headOn}/${headPeak})`,
    );
    assert(
      Math.abs(watch.headYaw[headPeak]) > 0.15 &&
        Math.sign(watch.gazeX[gazePeak]) === Math.sign(watch.headYaw[headPeak]),
      'watch: gaze/head direction mismatch',
    );
    assert(
      watch.maxGazeSplit < 0.01,
      `watch: non-conjugate gaze (${watch.maxGazeSplit.toFixed(4)})`,
    );

    const wHead = analyzeSwings(watch.headAng, 0.06);
    assert(
      wHead.ups >= 1 && wHead.ups <= 2 && wHead.downs === wHead.ups,
      `watch: jerky head (${wHead.ups}/${wHead.downs})`,
    );
  }

  function verify(summary) {
    verifyScratch();
    verifyPreen(summary);
    verifyWatch();
  }

  return { sample, verify };
}
