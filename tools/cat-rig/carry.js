import { SnowGarden } from './flurry.js';
import { carryPose } from './carry-pose.js';
import { stockings } from './carry-fur.js';
import { curve, mix, rad } from './shape.js';

export const liftHeight = 1.18;
const clamp = (n, a, b) => Math.min(b, Math.max(a, n));

// Follow the hand without overshoot. A bounded response keeps a touch
// that jumps from bottom to top from stretching the forelegs in one frame.
function follow(x, speed, target, omega, dt) {
  const error = x - target;
  const j = speed + omega * error;
  const decay = Math.exp(-omega * dt);
  const to = target + (error + j * dt) * decay;
  if ((target - to) * error >= 0 || Math.abs(target - to) < 1e-5) return [target, 0];
  return [to, (speed - omega * j * dt) * decay];
}

// The rig, its light and all the other performances use coordinates
// relative to Mistle's seat. Keep the lane and old tracks fixed in snow.
export class Cradle extends SnowGarden {
  constructor(cat, reduced, random, dress = stockings(cat)) {
    super(cat, reduced, random);
    this.stockings = dress;
  }
  reset() {
    super.reset();
    this.offset = 0;
    this.lift = null;
    this.due = 8;
  }
  get ballLimit() {
    // A ball left behind after moving can now be farther than the
    // usual reach. Preserve its start, but keep the normal throw range.
    return Math.max(3.41, this.origin?.z ?? 0);
  }
  get phase() {
    if (this.mode === 'carry') return 'Kucağında.';
    if (this.mode === 'land') return this.lift.height ? 'Patilerini açıyor…' : 'Kara kondu.';
    return super.phase;
  }
  pickUp() {
    if (!this.ballReady) return false;
    this.look(0, 0);
    this.enter('carry');
    this.lift = {
      time: 0,
      height: 0,
      swing: 0,
      compression: 0,
      falling: 0,
      motion: this.reduced ? 0 : 1,
      vy: 0,
      vz: 0,
      angular: 0,
      targetY: 1,
      targetZ: this.offset,
      ballZ: this.ball.z + this.offset,
    };
    return true;
  }
  guide(z, height) {
    if (this.mode !== 'carry') return;
    // Leave enough space beside the ball for the first catching pose.
    this.lift.targetZ = clamp(z, -1.5, Math.min(0.78, this.lift.ballZ - 2.18));
    this.lift.targetY = clamp(height, 0.13, liftHeight);
  }
  lower(cancel = false) {
    if (this.mode !== 'carry') return false;
    const a = this.lift;
    // A drag can begin and end between paints. Finish a short scoop
    // for a deliberate gesture, but don't invent a lift on cancellation.
    a.quick = !cancel && a.time < 0.24;
    if (a.quick) a.targetY = Math.max(a.height, Math.min(0.46, a.targetY));
    this.mode = 'land';
    return true;
  }
  swing(a, dt, velocity) {
    // Same damped pendulum as the desktop kitten. The drive here is the
    // measured speed of the torso in scene units, independent of zoom.
    const limit = this.reduced ? 4 * rad : 0.2;
    const omega = this.reduced ? 12 : 16;
    const zeta = this.reduced ? 1 : 0.45;
    const target = clamp(velocity / 4.2, -1, 1) * limit;
    a.angular += (omega ** 2 * (target - a.swing) - 2 * zeta * omega * a.angular) * dt;
    a.swing += a.angular * dt;
    if (Math.abs(a.swing) > limit) {
      a.swing = Math.sign(a.swing) * limit;
      a.angular = 0;
    }
  }
  raise(a, dt) {
    const speed = this.reduced ? 10 : 16;
    [a.height, a.vy] = follow(a.height, a.vy, a.targetY, speed, dt);
    const clear = curve(0.015, 0.13, a.height);
    [this.offset, a.vz] = follow(this.offset, a.vz, a.targetZ, speed * 1.6, dt * clear);
    this.ball.z = a.ballZ - this.offset;
    this.swing(a, dt, a.vz * clear);
  }
  land(a, dt) {
    this.swing(a, dt, 0);
    if (a.ground == null) {
      a.strength = Math.sqrt(a.height / liftHeight);
      a.ground = 0;
    }
    if (a.height > 0) {
      if (a.gentle !== this.reduced) {
        a.gentle = this.reduced;
        a.air = a.height;
        a.brace = a.falling;
        a.duration = this.reduced ? 0.82 : Math.max(0.16, 0.47 * Math.sqrt(a.air / liftHeight));
        a.down = 0;
      }
      a.down = Math.min(1, a.down + dt / a.duration);
      // Ease through the last bit of leg extension. Retiming a drop
      // mid-air must never raise the paws, even by a fraction of a frame.
      const u = a.down;
      const path = this.reduced ? curve(0, 1, u) : u * u * (1.77 - 0.77 * u);
      a.height = u === 1 ? 0 : a.air * (1 - path);
      a.falling = mix(a.brace, 1, curve(0, 0.62, u));
      return;
    }
    a.ground += dt;
    const t = a.ground;
    a.compression = mix(0.19, 0.94, a.motion) * a.strength * curve(0, 0.105, t) * curve(0.49, 0.105, t);
    if (t >= 0.49) {
      this.lift = null;
      this.enter('awake');
    }
  }
  perform(dt) {
    super.perform(dt);
    if (!this.lift) return;
    if (this.snowing) this.cover = Math.max(0, this.cover - dt / 0.88);
    const steps = Math.ceil(dt * 120);
    for (let i = 0; this.lift && i < steps; i++) {
      const a = this.lift,
        step = dt / steps;
      a.time += step;
      a.motion = clamp(a.motion + step * (this.reduced ? -4 : 4), 0, 1);
      if (this.mode === 'carry' || (a.quick && a.time <= 0.24)) this.raise(a, step);
      else this.land(a, step);
    }
  }
  animate(cat) {
    if (this.lift) carryPose(cat, this.lift);
    else super.animate(cat);
  }
  dressLegs() {
    this.stockings(this.lift ? this.lift.height * curve(0, 0.32, this.elapsed) : 0);
  }
  pose(cat, ball) {
    const phase = super.pose(cat, ball);
    this.dressLegs();
    return phase;
  }
}
