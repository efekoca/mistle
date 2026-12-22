import { affectionPose } from './affection.js';
import { fps, frames, pose, syncBones } from './motion.js';
import { playPose, playPhases, placeSnowball } from './play.js';
import { home, heldPoint, toss } from './throw.js';
import { curve, mix, tau } from './shape.js';

const clamp = (x) => Math.max(-1, Math.min(1, x));
const damping = (a, b, k, dt) => (Math.abs(b - a) < 0.0003 ? b : mix(a, b, 1 - Math.exp(-k * dt)));

// Critically damped pursuit lets the eyes lead without snapping the neck
// if the cursor crosses the entire screen in a single input event.
function track(x, velocity, target, dt) {
  const w = 11.4;
  const delta = x - target,
    j = velocity + w * delta,
    e = Math.exp(-w * dt);
  const offset = (delta + j * dt) * e,
    speed = (velocity - w * j * dt) * e;
  if (Math.abs(offset) < 0.00025 && Math.abs(speed) < 0.003) return [target, 0];
  return [target + offset, speed];
}

// Blend only the short handoff between performances. Interpolate in the
// joint's local space so the ears stay on the head as it turns.
function handoff(cat) {
  const joints = [...cat.bones, ...cat.whiskers.flat(), ...cat.eyes.flat(), cat.mouth].map((obj) => ({
    obj,
    p: obj.position.clone(),
    q: obj.quaternion.clone(),
    shape: obj.morphTargetInfluences?.slice(),
  }));
  const pupils = cat.gaze.map((g) => g.clone());
  return (weight) => {
    for (const { obj, p, q, shape } of joints) {
      obj.position.lerp(p, weight);
      obj.quaternion.slerp(q, weight);
      if (shape)
        shape.forEach(
          (s, i) => (obj.morphTargetInfluences[i] = mix(obj.morphTargetInfluences[i], s, weight)),
        );
    }
    pupils.forEach((p, i) => cat.gaze[i].lerp(p, weight));
    cat.root.updateMatrixWorld(true);
    cat.rig.update();
    for (const b of cat.bones) {
      b.p.setFromMatrixPosition(b.matrixWorld);
      b.q.setFromRotationMatrix(b.matrixWorld).normalize();
    }
  };
}

export class Companion {
  constructor(cat, reduced = false) {
    this.cat = cat;
    this.reduced = reduced;
    this.reset();
  }
  reset() {
    this.clock = this.elapsed = 0;
    this.petUntil = this.pressure = this.pet = 0;
    this.side = this.toSide = 0;
    this.aimX = this.aimY = 0;
    this.eyeX = this.eyeY = this.speedX = this.speedY = 0;
    this.look(0, 0);
    this.ball = home();
    this.mode = 'awake';
    this.held = false;
    this.blend = null;
    this.path = null;
    this.frame = 0;
  }
  setMotion(reduced) {
    if (this.reduced === reduced) return;
    if (this.settled) {
      this.blend = handoff(this.cat);
      this.elapsed = 0;
    }
    this.reduced = reduced;
  }
  get resting() {
    return this.mode === 'awake' || this.mode === 'sleep';
  }
  get settled() {
    return this.resting;
  }
  get canPet() {
    return this.resting && !this.held;
  }
  get ballReady() {
    return this.mode === 'awake' && !this.held;
  }
  get moving() {
    return (
      !this.reduced ||
      !!this.blend ||
      !this.settled ||
      this.pet > 0 ||
      this.petUntil > this.clock ||
      this.aimX !== this.targetX ||
      this.aimY !== this.targetY ||
      !!this.speedX ||
      !!this.speedY ||
      this.eyeX !== this.targetX ||
      this.eyeY !== this.targetY
    );
  }
  get phase() {
    if (this.held) return 'Watching the ball';
    if (this.mode === 'toss') return playPhases.filter(([f]) => this.frame >= f).at(-1)[1];
    if (this.mode === 'drop') return 'Bouncing';
    if (this.mode === 'down') return 'Falling asleep';
    if (this.mode === 'up') return 'Waking up';
    if (this.mode === 'sleep') return this.pet > 0.15 ? 'Deep breath' : 'Asleep';
    return this.pet > 0.15 ? 'Content' : 'Together';
  }
  look(x, y) {
    this.targetX = clamp(x);
    this.targetY = clamp(y);
  }
  stroke(side = 0) {
    if (!this.canPet) return false;
    this.toSide = clamp(side);
    const hold =
      this.mode === 'sleep'
        ? this.reduced
          ? 1.56
          : 1.04
        : this.petUntil > this.clock
          ? 0.7
          : this.reduced
            ? 0.52
            : 0.38;
    this.petUntil = this.clock + hold;
    return true;
  }
  enter(mode) {
    this.blend = handoff(this.cat);
    this.mode = mode;
    this.elapsed = 0;
    this.frame = 0;
    this.petUntil = this.pressure = this.pet = 0;
  }
  sleep() {
    if (!this.resting || this.held) return false;
    this.enter(this.mode === 'sleep' ? 'up' : 'down');
    return true;
  }
  take() {
    if (!this.ballReady) return false;
    this.held = true;
    this.petUntil = 0;
    this.followBall();
    this.origin = this.ball.clone();
    return true;
  }
  drag(z, y) {
    if (!this.held) return;
    this.ball.copy(heldPoint(z, y, this.ballLimit));
    this.followBall();
  }
  followBall() {
    this.look((this.ball.z - 0.9) * 0.52, (this.ball.y - 1.38) * 0.83);
  }
  release({ vz = 0, vy = 0, tap = false, cancel = false } = {}) {
    if (!this.held) return false;
    this.held = false;
    const approach = this.origin.z - this.ball.z > 0.135;
    const launch = cancel ? {} : { vz, vy, tap, approach, gentle: this.reduced };
    this.path = toss(this.ball, { ...launch, limit: this.ballLimit });
    if (this.path.caught) this.enter('toss');
    else {
      this.mode = 'drop';
      this.blend = null;
      this.elapsed = 0;
    }
    return true;
  }
  roll() {
    return this.take() && this.release({ tap: true });
  }
  tick(dt) {
    this.clock += dt;
    this.elapsed += dt * (this.reduced ? 0.76 : 1);
    if (this.mode === 'down' && this.elapsed >= 232 / fps) this.enter('sleep');
    if (this.mode === 'up' && this.elapsed >= (frames - 393) / fps) this.enter('awake');
    if (this.path) {
      const { frame, point } = this.path.at(this.elapsed);
      this.ball.copy(point);
      this.frame = frame;
      if (!this.path.caught) this.followBall();
      if (this.elapsed >= this.path.duration) {
        this.path = null;
        this.enter('awake');
        this.look(0, 0);
      }
    }
    // A repeated stroke extends the same expression. Integrate the fractions
    // of this tick on each side of the release, even at a low frame rate.
    const sleeping = this.mode === 'sleep';
    const rise = sleeping ? (this.reduced ? 1.56 : 1.04) : this.reduced ? 0.52 : 0.38;
    const fall = sleeping ? (this.reduced ? 3.24 : 2.16) : this.reduced ? 0.58 : 0.46;
    const press = Math.min(dt, Math.max(0, this.petUntil - this.clock + dt));
    this.pressure = Math.max(0, Math.min(1, this.pressure + press / rise) - (dt - press) / fall);
    this.pet = curve(0, 1, this.pressure);
    this.side = damping(this.side, this.toSide, 8.2, dt);
    this.eyeX = damping(this.eyeX, this.targetX, 19, dt);
    this.eyeY = damping(this.eyeY, this.targetY, 18, dt);
    [this.aimX, this.speedX] = track(this.aimX, this.speedX, this.targetX, dt);
    [this.aimY, this.speedY] = track(this.aimY, this.speedY, this.targetY, dt);
  }
  animate(cat) {
    const asleep = this.mode === 'sleep';
    if (this.mode === 'toss') playPose(cat, this.frame);
    else if (this.mode === 'down') pose(cat, this.elapsed * fps);
    else if (this.mode === 'up') pose(cat, 393 + this.elapsed * fps);
    else {
      affectionPose(cat, {
        time: this.clock,
        aimX: this.aimX,
        aimY: this.aimY,
        eyeX: this.eyeX,
        eyeY: this.eyeY,
        pet: this.pet,
        side: this.side,
        asleep,
        reduced: this.reduced,
      });
      if (asleep && !this.reduced) {
        // Respiration moves the rib cage under a resting head.
        const breath = Math.sin((tau * this.elapsed) / 3.58) * curve(0, 0.62, this.elapsed);
        cat.joint.ribs.p.y += 0.011 * breath;
        cat.joint.lumbar.p.y += 0.008 * breath;
        syncBones(cat);
      }
    }
  }
  pose(cat, ball) {
    this.animate(cat);
    if (this.blend) {
      if (this.elapsed < 0.32) this.blend(1 - curve(0, 0.32, this.elapsed));
      else this.blend = null;
    }
    placeSnowball(ball, this.ball, this.offset);
    ball.children[0].material.opacity = 1;
    return this.phase;
  }
}
