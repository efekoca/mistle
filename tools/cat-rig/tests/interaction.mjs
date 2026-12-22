import assert from 'node:assert/strict';
import { createKitten } from '../model.js';
import { createSnowball, snowball, playFrames } from '../play.js';
import { fps, tailCount, tailLength, foreLength, upperLength } from '../motion.js';
import { Companion } from '../companion.js';
import { Drag } from '../gesture.js';
import { home, heldPoint, toss } from '../throw.js';

const { radius, lane, catchAt, stopAt, hitAt, releaseAt, point } = snowball;
const close = (a, b, tol = 1e-7) => assert(Math.abs(a - b) < tol, a + ' != ' + b);
const same = (a, b, tol) => close(a.distanceTo(b), 0, tol);
let samples = 0;
const gesture = () =>
  new Drag({ displacement: (dx, dy) => ({ dz: dx / 100, dy: -dy / 100 }) }, { x: 0, y: 0 }, 0, home(), 1);
const hand = gesture();
hand.move({ x: 3, y: 1 }, 25);
assert(hand.release(30).tap);
hand.move({ x: -10, y: -5 }, 65);
hand.move({ x: -20, y: -9 }, 105);
assert(hand.release(110).vz < 0 && hand.release(110).vy > 0);
assert(hand.release(156).cancel);
assert(!toss(heldPoint(2.18, 0.75), { approach: true, vy: 0.61 }).caught);
assert(toss(home(), { vz: -3 }).contact < toss(home(), { vz: -0.5 }).contact);
const release = point(releaseAt);
let flights = 0;
for (const z of [2.18, 2.98, 3.41]) {
  for (const h of [radius, radius + 0.008, 1.34, 1.95]) {
    for (const vz of [-7, -0.38, 0, 2.5]) {
      for (const vy of [-5, 0, 4]) {
        for (const gentle of [false, true]) {
          const p = heldPoint(z, h),
            path = toss(p, { vz, vy, gentle });
          flights++;
          assert.equal(path.caught, vz < 0);
          same(path.at(0).point, p);
          let prev = p,
            frame = 0;
          for (let i = 1; i <= Math.ceil(path.duration * 240); i++) {
            const t = Math.min(i / 240, path.duration);
            const next = path.at(t);
            assert(next.point.y >= radius - 1e-8 && next.point.z <= 3.41 + 1e-8);
            close(next.point.x, lane);
            assert(next.point.distanceTo(prev) < 0.052, 'teleport ' + t);
            if (!gentle) assert(next.frame >= frame - 1e-8);
            if (gentle) assert(next.frame <= stopAt + 1e-8);
            if (next.frame >= stopAt && next.frame <= hitAt) same(next.point, point(stopAt));
            if (!gentle && next.frame >= catchAt && next.frame <= releaseAt)
              same(next.point, point(next.frame));
            prev = next.point;
            frame = next.frame;
            samples++;
          }
          close(prev.y, radius);
          if (!path.caught) {
            assert(prev.z >= p.z);
            continue;
          }
          assert(prev.z > 2.85 && prev.z < 3.3);
          const dt = 1e-5,
            meet = path.at(path.contact);
          close(meet.frame, catchAt);
          same(meet.point, point(catchAt));
          const before = path.at(path.contact - dt),
            after = path.at(path.contact + dt);
          close((before.point.z + after.point.z - 2 * meet.point.z) / dt, 0, 0.00015);
          if (!gentle) {
            const t = path.duration - (playFrames - releaseAt) / fps;
            same(path.at(t).point, release);
            const speed = path
              .at(t + dt)
              .point.sub(release)
              .divideScalar(dt);
            close(speed.z, snowball.vz * fps);
            close(speed.y, snowball.vy * fps, 0.0002);
          }
        }
      }
    }
  }
}

const cat = createKitten(),
  ball = createSnowball(),
  { head, tail, legs } = cat.joint;
const c = new Companion(cat);
const hist = cat.bones.map((b) => ({ p: b.p.clone(), q: b.q.clone() }));
let maxStep = 0,
  maxTurn = 0,
  poses = 0;
function advance(n, rate = 60) {
  for (let step = 0; step < n; step++) {
    c.tick(1 / rate);
    c.pose(cat, ball);
    assert(ball.visible && ball.children[0].material.opacity === 1);
    same(ball.position, c.ball);
    close(ball.position.y + ball.children[1].position.y, 0.001);
    for (const [i, b] of cat.bones.entries()) {
      const d = b.p.distanceTo(hist[i].p),
        turn = b.q.angleTo(hist[i].q);
      assert(d < 0.085 && turn < 0.16, b.name + ' at ' + c.clock + ' ' + d + ' ' + turn);
      maxStep = Math.max(maxStep, d);
      maxTurn = Math.max(maxTurn, turn);
      hist[i].p.copy(b.p);
      hist[i].q.copy(b.q);
    }
    for (const l of legs) {
      close(l.shoulder.p.distanceTo(l.elbow.p), upperLength);
      close(l.elbow.p.distanceTo(l.wrist.p), foreLength);
    }
    for (let j = 1; j < tail.length; j++)
      close(tail[j].p.distanceTo(tail[j - 1].p), tailLength / tailCount);
    for (const eye of cat.eyes.flat()) {
      const [half, full] = eye.morphTargetInfluences;
      assert(half >= 0 && full >= 0 && half + full <= 1.00001);
      if (c.mode === 'sleep') close(full, 1);
    }
    poses++;
  }
}
for (const reduced of [false, true]) {
  c.setMotion(reduced);
  c.look(-1, 1);
  advance(45);
  c.look(1, -1);
  advance(45);
  assert(c.stroke(-0.62));
  advance(16);
  const initial = c.pet;
  assert(c.stroke(0.84));
  advance(24);
  assert(c.pet > 0.99 && c.pet > initial);
  advance(85);
  close(c.pet, 0);
  assert(c.take());
  c.drag(2.41, 1.26);
  advance(18);
  assert(!c.sleep() && !c.stroke() && !c.take());
  assert(c.release({ vz: -2.3, vy: 1.4 }));
  assert.equal(c.mode, 'toss');
  assert(!c.roll() && !c.sleep() && !c.release());
  advance(524);
  assert.equal(c.mode, 'awake');
  const returned = c.ball.clone();
  assert(c.sleep());
  advance(352);
  assert.equal(c.mode, 'sleep');
  const chin = head.p.clone(),
    paws = legs.map((l) => l.paw.p.clone());
  assert(c.stroke(0.83));
  assert(!c.roll());
  advance(81);
  assert(c.pet > 0.45);
  same(chin, head.p);
  legs.forEach((l, i) => same(l.paw.p, paws[i]));
  advance(211);
  close(c.pet, 0);
  assert.equal(c.mode, 'sleep');
  c.sleep();
  advance(230);
  assert.equal(c.mode, 'awake');
  same(returned, c.ball);
  c.take();
  c.drag(2.28, 0.7);
  c.release({ cancel: true, vz: -5 });
  assert.equal(c.mode, 'drop');
  advance(90);
  close(c.ball.z, 2.28);
  assert(c.ballReady);
  assert(c.roll());
  advance(540);
  assert.equal(c.mode, 'awake');
  if (reduced) assert(!c.moving);
}
console.log({ flights, samples, poses, maxStep, maxTurn });
