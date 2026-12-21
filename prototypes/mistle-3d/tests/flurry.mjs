import assert from 'node:assert/strict';
import * as T from 'three';
import { createKitten } from '../model.js';
import { fps } from '../motion.js';
import { createSnowball } from '../play.js';
import { SnowGarden } from '../flurry.js';
import { shakeFrames, shakePose } from '../shake.js';
import { desktopReach, touchFrame, thawFrame, meltFrame, soakFrame, reachPose } from '../reach.js';
import { SnowScene } from '../snow-scene.js';
import { anchor } from '../powder.js';
import { actor, direct, filmView, flurryFrames } from '../flurry-film.js';
import { v, q, rad } from '../shape.js';

const cat = createKitten(),
  ball = createSnowball();
const snow = new SnowScene({ cat, scene: new T.Scene() });
const { sites, mesh } = snow.powder;
const { head, ears, legs } = cat.joint;
const make = () => new SnowGarden(cat, false, () => 0.5);
const eps = (x, y, tolerance = 1e-7) => assert(Math.abs(x - y) < tolerance, x + ' != ' + y);
const at = (c, seconds, rate = fps) => {
  const timeline = [];
  for (let n = 0; n < Math.round(seconds * rate); n++) {
    c.tick(1 / rate);
    c.pose(cat, ball);
    assert(c.cover >= 0 && c.cover <= 1);
    if (c.mode !== timeline.at(-1)?.[0]) timeline.push([c.mode, c.clock]);
  }
  return timeline;
};

// Contacts follow the deformed coat before breakaway, including through
// a turn. At the release instant the detached and stuck positions agree.
const matrix = new T.Matrix4(),
  contact = v();
let launchError = 0,
  attachError = 0,
  flightSamples = 0;
for (const site of sites) {
  shakePose(cat, site.release);
  launchError = Math.max(launchError, anchor(site, contact).distanceTo(site.origin));
  assert(site.origin.y > 0.85 && site.speed.y > 0);
}
assert(launchError < 1e-8);
const releases = (zone) => sites.filter((s) => s.zone === zone).map((s) => s.release);
assert(Math.min(...releases('head')) + 3 < Math.min(...releases('back')));
let peak = 0;
for (let sub = 0; sub < 4 * shakeFrames; sub++) {
  const f = sub * 0.25;
  shakePose(cat, f);
  snow.powder.update({ cover: 1, mode: 'shake', actionFrame: f });
  assert(mesh.count <= mesh.instanceMatrix.count);
  peak = Math.max(peak, mesh.count);
  if (f >= 127) assert.equal(mesh.count, 0);
  const allAttached = f < Math.min(...releases('head'));
  if (allAttached) assert.equal(mesh.count, sites.length);
  for (let i = 0; i < mesh.count; i++) {
    mesh.getMatrixAt(i, matrix);
    assert(matrix.elements.every(Number.isFinite));
    const pos = contact.setFromMatrixPosition(matrix);
    assert(pos.y >= 0 && pos.y < 3.2, 'out of bounds at ' + f);
    if (allAttached) attachError = Math.max(attachError, pos.distanceTo(anchor(sites[i], v())));
    flightSamples++;
  }
}
assert(peak > sites.length && attachError < 1e-6);

// Touch origins include very tall, landscape, left and right corners.
// The head must never jump and every trajectory must meet the same paw.
const landing = reachPose(cat, touchFrame);
const rotation = q(-8 * rad, -63 * rad);
const eye = head.q.clone();
const origin0 = v(-0.52, 3.2, 1.88);
let originCount = 0,
  maxTurn = 0;
for (const dx of [-6, -3.4, -1.5, -0.5, 1.2, 2.9])
  for (const dy of [-0.95, 0.22, 1.2, 4.4]) {
    const origin = origin0.clone().add(v(dx, dy, 0).applyQuaternion(rotation));
    originCount++;
    for (let n = 0; n <= touchFrame * 2; n++) {
      const p = reachPose(cat, n * 0.5, origin);
      if (n === 0) eps(p.distanceTo(origin), 0);
      if (n > 0) maxTurn = Math.max(maxTurn, eye.angleTo(head.q) * 2);
      eye.copy(head.q);
      assert(p.distanceTo(head.p) > 0.78 && ears.every((e) => e.p.distanceTo(p) > 0.37));
      assert(cat.gaze.every((g) => g.length() < 0.072));
      if (n === touchFrame * 2) eps(p.distanceTo(landing), 0);
    }
  }
assert(maxTurn < 0.09);

// The star thaws from below. Check the actual outline and water together,
// including subframes on both sides of the last visible ice.
const { ice, water } = snow;
const { drop, patch, paw } = water;
const sleeve = cat.root.getObjectByName('Sleeve' + legs.find((l) => l.paw === paw).suffix);
const ray = new T.Raycaster();
// Check both faces in crystal space. The side twigs narrow earlier than
// the stems, but no triangle should fold back through the ice.
const { start, count } = ice.geometry.groups[0];
const va = v(),
  vb = v(),
  vc = v();
function winding(i) {
  ice.getVertexPosition(i, va);
  ice.getVertexPosition(i + 1, vb);
  ice.getVertexPosition(i + 2, vc);
  return Math.sign(vb.sub(va).cross(vc.sub(va)).z);
}
const faces = Array.from({ length: count / 3 }, (_, i) => winding(start + i * 3));
// Sample the lowest ice vertices over the actual curved toe, including
// the interval where the star pivots down on its first point of contact.
function tipGap({ ice, water: { paw, patch } }) {
  const toe = new T.Mesh(patch.geometry, patch.material);
  const local = paw.matrixWorld.clone().invert().multiply(ice.matrixWorld);
  const point = v();
  let gap = Infinity;
  for (let i = 0; i < ice.geometry.attributes.position.count; i++) {
    ice.getVertexPosition(i, point).applyMatrix4(local);
    if (point.y > 0.15) continue;
    point.sub(patch.position);
    ray.ray.origin.set(point.x, 0.3, point.z);
    ray.ray.direction.set(0, -1, 0);
    const hit = ray.intersectObject(toe, false)[0];
    if (hit) gap = Math.min(gap, point.y - hit.point.y);
  }
  return gap;
}
// The larger upright desktop flake lands on the sloping sides of the toe.
const desktop = new SnowScene({ cat, scene: new T.Scene() }, { desktop: true });
for (const f of [touchFrame, touchFrame + 10, thawFrame, thawFrame + 24]) {
  const crystal = reachPose(cat, f, null, desktopReach);
  desktop.update({ mode: 'reach', actionFrame: f, crystal });
  desktop.layer.updateMatrixWorld(true);
  const gap = tipGap(desktop);
  assert(gap <= 0 && gap >= -0.008, 'desktop ice missed or penetrated the paw at ' + f);
}
let wetSamples = 0,
  released = 0,
  peakVolume = 0,
  maxSlip = 0;
for (let f = touchFrame; f <= soakFrame + 24; f += 0.25) {
  const crystal = reachPose(cat, f);
  snow.update({ mode: 'reach', actionFrame: f, crystal, cover: 0 });
  snow.layer.updateMatrixWorld(true);
  assert.equal(ice.visible, f < meltFrame);
  if ([touchFrame, touchFrame + 10, thawFrame].includes(f)) {
    const gap = tipGap(snow);
    assert(gap <= 0 && gap >= -0.004, 'crystal missed or penetrated the paw at ' + f);
  }
  if (f >= soakFrame + 24) {
    assert(!water.visible);
    continue;
  }
  assert(water.visible);
  if (f <= thawFrame) {
    // Only the contact shadow can show before melting starts.
    assert(patch.material.uniforms.shade.value > 0 && !drop.visible);
    assert.equal(patch.material.uniforms.moisture.value, 0);
    continue;
  }
  if (f < meltFrame) {
    for (const [i, sign] of faces.entries()) {
      assert.equal(winding(start + 3 * i), sign, 'folded crystal at ' + f);
    }
  }
  const lastPiece = meltFrame - fps / 2;
  if (f === (thawFrame + meltFrame) / 2 || f === lastPiece || f === meltFrame - 0.25) {
    const bounds = new T.Box3(),
      vertex = v();
    for (let i = 0; i < ice.geometry.attributes.position.count; i++) {
      bounds.expandByPoint(ice.getVertexPosition(i, vertex).applyMatrix4(ice.matrixWorld));
    }
    if (f === lastPiece) {
      // A half second before the end, ice must still be visible above
      // the water, not hidden inside a full-sized droplet.
      assert(bounds.max.y > drop.getWorldPosition(v()).y + drop.scale.y + 0.005);
      assert(bounds.getSize(v()).length() > 0.05);
    } else if (f < meltFrame - 1) {
      const above = bounds.max.y - ice.position.y;
      const below = ice.position.y - bounds.min.y;
      assert(above > 1.4 * below && drop.scale.y > 0.02);
    } else assert(bounds.getSize(v()).length() < 0.0001);
  }
  const volume = snow.released(f);
  assert(volume >= released - 1e-10);
  const total = snow.released(meltFrame);
  if (f === thawFrame + fps) assert(volume > 0.25 * total && volume < 0.5 * total);
  assert(volume - released <= 0.003 * total, 'sudden thaw at ' + f);
  released = volume;
  if (drop.visible) {
    const cap = (2 / 3) * Math.PI * drop.scale.x * drop.scale.y * drop.scale.z;
    assert(cap <= volume && drop.scale.y < 0.03, 'excess water at ' + f);
    peakVolume = Math.max(peakVolume, cap);
    const offset = drop.position.clone().sub(water.contact);
    if (f <= meltFrame - 24) assert(offset.length() < 0.003);
    if (f >= meltFrame + 16) {
      assert(offset.z > 0.03 && offset.y < -0.015, 'water should follow the toe at ' + f);
      assert(offset.length() < 0.053);
    }
  }
  if (Math.abs(f - meltFrame) <= 12) {
    assert(drop.visible && drop.scale.y > 0.015 && drop.material.uniforms.shine.value > 0.9);
  }
  if (f === soakFrame - 16) assert(drop.scale.x > 1.6 * drop.scale.y);
  if (f >= soakFrame) assert(!drop.visible && patch.material.uniforms.moisture.value > 0);
  // Independently raycast the posed sleeve as the paw tilts and lowers.
  if (f % 4 === 0) {
    sleeve.computeBoundingSphere();
    ray.ray.origin.copy(crystal);
    ray.ray.direction.set(0, -1, 0).transformDirection(paw.matrixWorld);
    const hit = ray.intersectObject(sleeve, false)[0];
    assert(hit);
    const center = patch.material.uniforms.center.value.clone().applyMatrix4(patch.matrixWorld);
    maxSlip = Math.max(maxSlip, center.distanceTo(hit.point));
    if (drop.visible) {
      const p = drop.getWorldPosition(v());
      ray.ray.origin.copy(p).addScaledVector(ray.ray.direction, -0.1);
      const under = ray.intersectObject(sleeve, false)[0];
      assert(under && under.point.distanceTo(p) < 0.005, 'water separated at ' + f);
    }
  }
  wetSamples++;
}
assert(maxSlip < 1e-6 && peakVolume > 0 && peakVolume < released);
// Seek back across the point where the footprint vanishes. Even when
// smoothstep rounds to one there must be no singular cap in the scene.
for (const f of [soakFrame, soakFrame - 1e-9, soakFrame - 0.25]) {
  const crystal = reachPose(cat, f);
  snow.update({ mode: 'reach', actionFrame: f, crystal, cover: 0 });
  assert(drop.scale.toArray().every(Number.isFinite));
  assert(Number.isFinite(drop.material.uniforms.shine.value));
}

// Automatic events are gated by the current pose. No shaking a sleeping
// kitten awake, and no losing the next performance after shaking.
const expected = [
  'awake',
  'reach',
  'awake',
  'shake',
  'awake',
  'stroll',
  'awake',
  'down',
  'sleep',
  'up',
  'awake',
  'shake',
  'awake',
  'stretch',
  'awake',
  'reach',
  'awake',
  'stroll',
];
let first;
for (const rate of [24, 60, 120]) {
  const c = make();
  const states = at(c, 111, rate).slice(0, expected.length);
  assert.deepEqual(
    states.map(([mode]) => mode),
    expected,
  );
  if (!first) first = states;
  states.forEach(([mode, time], i) => eps(time, first[i][1], 0.42));
}
const c = make();
c.toggleAuto();
at(c, 12);
assert.equal(c.cover, 1);
assert(c.sleep());
assert(!c.shake() && !c.catchFlake());
c.toggleAuto();
at(c, 60, 24);
assert.equal(c.mode, 'sleep');
assert(c.stroke());
at(c, 4);
assert.equal(c.mode, 'sleep');
assert(c.sleep());
at(c, 2.6);
assert.equal(c.mode, 'awake');
assert(c.shake());
at(c, 0.4);
assert(!c.roll() && !c.sleep() && !c.catchFlake());
c.setMotion(true);
const before = head.p.clone();
c.pose(cat, ball);
eps(before.distanceTo(head.p), 0);
at(c, 3);
assert.equal(c.mode, 'awake');
assert(!c.moving && !c.auto && !c.shake());
assert.equal(c.cover, 0);
assert(c.catchFlake());
at(c, 12);
assert.equal(c.mode, 'awake');
c.setMotion(false);
c.setSnow(false);
c.toggleAuto();
at(c, 12);
assert.equal(c.cover, 0);
c.setSnow(true);
at(c, 10);
assert.equal(c.cover, 1);
assert(c.take());
at(c, 4);
assert(c.held && !c.catchFlake() && !c.shake());
assert(c.release({ tap: true }));
at(c, 2);
assert.equal(c.cover, 0);
at(c, 8);
assert(c.ballReady);
assert(c.walk());
at(c, 8);
assert.equal(c.cover, 0);

// Check the whole moving camera, including snowball, eye, ear, feet,
// tail, crystal and flying chips. Compare all bones and powder matrices
// at the seam after a second wrap.
const film = actor(cat);
const points = [...ears, ...legs.flatMap((l) => [l.paw, l.foot]), ...cat.joint.tail];
let seam,
  margin = 1;
const p = v();
for (let f = 0; f <= flurryFrames; f++) {
  const frame = f % flurryFrames;
  direct(film, frame);
  film.pose(cat, ball);
  snow.update(film);
  const { camera: a, center } = filmView(frame, cat, 'play', 1920, 1080, false, 1);
  const cos = Math.cos(a.az * rad),
    sin = Math.sin(a.az * rad);
  const check = (p, r) => {
    const x = p.x - a.x,
      z = p.z - a.z;
    const u = (cos * x - sin * z) / a.height;
    const y = (p.y * Math.cos(a.el * rad) - (sin * x + cos * z) * Math.sin(a.el * rad)) / a.height;
    margin = Math.min(
      margin,
      8 / 9 - Math.abs(u) - r / a.height,
      center / 1080 - y - r / a.height,
      1 - center / 1080 + y - r / a.height,
    );
    assert(margin > 0, 'frame ' + frame + ' clipped ' + p.toArray().join());
  };
  for (const b of points) check(b.p, 0.14);
  check(head.p, 0.69);
  check(ball.position, 0.29);
  if (snow.ice.visible) {
    check(snow.ice.position, (0.115 * snow.ice.scale.x) / 0.108);
    if (film.actionFrame >= touchFrame && film.actionFrame < meltFrame)
      assert(snow.ice.position.distanceTo(film.crystal) < 0.048);
  }
  for (let i = 0; i < mesh.count; i++) {
    mesh.getMatrixAt(i, matrix);
    check(p.setFromMatrixPosition(matrix), matrix.getMaxScaleOnAxis());
  }
  if (frame === 0) {
    const snap = [
      film.cover,
      ...cat.bones.flatMap((b) => b.matrixWorld.toArray()),
      ...cat.gaze.flatMap((g) => g.toArray()),
      ...mesh.instanceMatrix.array.slice(0, 16 * mesh.count),
    ];
    if (seam) {
      assert.equal(snap.length, seam.length);
      snap.forEach((v, i) => eps(v, seam[i], 1e-6));
    }
    seam = snap;
  }
}
console.log({
  sites: sites.length,
  flightSamples,
  launchError,
  attachError,
  wetSamples,
  maxSlip,
  released,
  peakVolume,
  peak,
  originCount,
  maxTurn,
  margin,
  flurryFrames,
});
