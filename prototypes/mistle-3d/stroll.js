import { fps, syncBones, tailCount, tailLength } from './motion.js';
import { stridePhase, walkFrames, walkPose } from './walk.js';
import { q, v, rad, curve, mix } from './shape.js';

const { sin, abs, min, max } = Math;
const band = (x, a, b, c, d) => curve(a, b, x) * (1 - curve(c, d, x));

// The original inspection circuit crosses the ball. Curve into the
// foreground sooner, then watch the viewer over the near shoulder.
function watch(t, yaw) {
  const turn = band(t, 1.33, 4.11, 6.93, 8.32);
  const interested = yaw + 0.27 * band(t, 0.08, 0.79, 1.24, 1.83) + 0.25 * band(t, 8.95, 9.66, 10.6, 11.68);
  return mix(interested, 1.05 + 0.132 * sin(1.77 * t - 1.28), turn);
}
export const paths = [
  { bearing: -0.43, offset: 1.58, look: watch },
  { bearing: -0.28, offset: 2.08, look: watch },
  { bearing: -0.55, offset: 1.26, look: watch },
];

function frameAt(t) {
  let a = 0,
    b = walkFrames;
  for (let i = 0; i < 30; i++) {
    const f = (a + b) / 2;
    if (stridePhase(f) < t) a = f;
    else b = f;
  }
  return (a + b) / 2;
}
// Each half-stride has a moment when the lifted forepaw can land and
// the next hind lift can wait, with neither planted foot moved.
export const stops = Array.from({ length: 21 }, (_, i) => {
  const phase = 0.7 + i * 0.5;
  return { phase, frame: frameAt(phase) };
});
const ramp = 17;
const approach = 26;
const brake = (u) => u - u ** 3 + 0.5 * u ** 4;
const fully = 2 * ramp;

export class Stroll {
  constructor(index = 0, stop = 2, seconds = 1.85) {
    this.route = paths[index];
    this.frame = 0;
    this.pause = null;
    this.next = stops[stop];
    this.seconds = seconds;
  }
  get finished() {
    return this.frame >= walkFrames;
  }
  get waiting() {
    return !!this.pause && this.pause.time >= 0 && this.pause.time <= this.pause.hold;
  }
  get parked() {
    return this.pause?.hold === Infinity;
  }
  get canStop() {
    return this.pause ? this.pause.time <= this.pause.hold : stops.at(-1).frame >= this.frame + approach;
  }
  get arrival() {
    return this.pause ? max(0, -this.pause.time / fps) : 0;
  }
  get settle() {
    if (!this.pause) return 0;
    return 0.08 * (1 - curve(0, 0.56, abs(stridePhase(this.frame) - this.pause.spot.phase)));
  }
  get attention() {
    if (!this.pause) return 0;
    const { time, hold } = this.pause;
    const release = Number.isFinite(hold) ? curve(hold, hold + fully, time) : 0;
    return curve(-fully, 10, time) * (1 - release);
  }
  plan(spot, duration) {
    this.next = null;
    this.pause = { spot, time: this.frame - spot.frame - ramp, hold: duration * fps };
  }
  stop(manual) {
    if (this.pause && this.pause.time <= this.pause.hold) {
      if (manual) this.pause.hold = Infinity;
      else this.pause.hold = max(this.pause.hold, max(0, this.pause.time) + 1.07 * fps);
      return true;
    }
    if (this.pause) return false;
    const spot = stops.find((s) => s.frame >= this.frame + approach);
    if (!spot) return false;
    this.plan(spot, manual ? Infinity : 1.36);
    return true;
  }
  resume() {
    if (this.parked) this.pause.hold = max(12, this.pause.time);
  }
  tick(seconds) {
    const dt = seconds * fps;
    if (this.next && this.frame + dt >= this.next.frame - approach - 6) this.plan(this.next, this.seconds);
    const p = this.pause;
    if (!p) {
      this.frame += dt;
      return;
    }
    p.time += dt;
    const s = p.spot.frame,
      t = p.time;
    if (t < -fully) this.frame = s + t + ramp;
    else if (t < 0) this.frame = s - ramp + fully * brake(1 + t / fully);
    else if (t <= p.hold) this.frame = s;
    else if (t < p.hold + fully) this.frame = s + ramp - fully * brake(1 - (t - p.hold) / fully);
    else {
      this.frame = s + t - p.hold - ramp;
      if (this.frame >= s + approach) this.pause = null;
    }
  }
  pose(cat, c) {
    walkPose(cat, min(this.frame, walkFrames), this.route, this.settle);
    const a = this.attention;
    if (a || c.pet) notice(cat, c, a, this.pause?.time / fps || 0);
  }
}

// Express curiosity through the neck, face, ears and tail. The foot
// constraints belong to the gait and stay untouched while paused.
function notice(cat, c, amount, t) {
  const { head, ears, neck, bell, tail, ribs } = cat.joint;
  const activity = c.reduced ? 0 : amount;
  // Acknowledge contact at once, but keep looking ahead until the
  // last step is planted. A long approach should never be a blind walk.
  const pet = c.pet * mix(0.26, 1, curve(0.57, 1, amount)),
    hand = c.side * pet,
    curious = amount * (1 - pet);
  const nod = activity * sin(t * 2.49);
  const direction = v(0, 0, 1).applyQuaternion(head.q);
  const relative = -63 * rad - Math.atan2(direction.x, direction.z);
  const yaw = 0.48 * sin(relative) * amount;
  const pitch = -0.081 * amount - 0.125 * pet - 0.028 * nod - 0.105 * curious * c.aimY;
  const turn = 0.71 * yaw + 0.18 * curious * c.aimX + 0.045 * hand;
  const roll = 0.13 * activity * Math.cos(t * 2.65) - 0.146 * hand + 0.042 * pet;
  const breath = activity * 0.011 * sin(t * 2.2);
  ribs.p.y += breath;
  head.p.y += breath + 0.031 * pet + 0.019 * nod;
  head.q.premultiply(q(0, turn)).multiply(q(pitch, 0, roll));
  neck.p.y += breath + 0.015 * pet;
  neck.q.premultiply(q(0, 0.18 * turn)).multiply(q(0.15 * pitch, 0, 0.13 * roll));
  bell.p.copy(bell.position).applyQuaternion(neck.q).add(neck.p);
  bell.q.premultiply(q(0, 0.16 * turn, -0.1 * roll));
  const blink = band((t + 6.2) % 5.4, 2.08, 2.21, 2.26, 2.5) * activity;
  const happy = curve(0, 0.92, pet);
  cat.mouth.morphTargetInfluences[0] = mix(cat.mouth.morphTargetInfluences[0], 1, happy);
  for (const [i, ear] of ears.entries()) {
    const s = i ? 1 : -1;
    const listen = activity * band((t + 5.6 - i * 0.18) % 5.4, 0.48, 0.62, 0.65, 0.91) + pet;
    ear.p.copy(ear.position).applyQuaternion(head.q).add(head.p);
    ear.q
      .copy(head.q)
      .multiply(ear.quaternion)
      .multiply(q(-0.103 * listen, 0.083 * s * listen, -0.113 * s * listen));
    for (const w of cat.whiskers[i]) w.quaternion.multiply(q(0, -0.047 * s * pet, 0.044 * s * pet));
    const closure = mix(blink, 1, happy);
    const shut = curve(0.47, 1, closure);
    const half = curve(0, 0.67, closure) - shut;
    // Blend a held step out of a gait blink into a live expression.
    for (const eye of cat.eyes[i]) {
      const weights = eye.morphTargetInfluences;
      const alpha = max(amount, closure);
      weights[0] = mix(weights[0], half, alpha);
      weights[1] = mix(weights[1], shut, alpha);
    }
    cat.gaze[i].x += 0.041 * curious * c.eyeX;
    cat.gaze[i].y += 0.037 * curious * c.eyeY;
    cat.gaze[i].multiplyScalar(1 - closure).clampLength(0, 0.069);
  }
  for (let j = 9; j <= tailCount; j++) {
    const u = j / tailCount;
    const tip = curve(0.46, 1, u) * (activity * 0.27 * sin(3.44 * t - 2.2 * u) + amount * pet * 0.17);
    const b = tail[j];
    b.q.premultiply(q(0, tip)).multiply(q(-0.33 * tip));
    if (j < tailCount)
      tail[j + 1].p.copy(b.p).addScaledVector(v(0, 0, 1).applyQuaternion(b.q), tailLength / tailCount);
  }
  syncBones(cat);
}
