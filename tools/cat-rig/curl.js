import { Snuggle } from './hug.js';
import { fillSeconds } from './flurry.js';
import { fps } from './motion.js';
import { releaseCoat } from './curl-coat.js';
import { asleepAt, curlFrames, curlPose, wakeAt } from './curl-pose.js';

export function curlPhase(f) {
  if (f < 12 || f >= 814) return 'Seated';
  if (f < 96) return 'Tucking paws';
  if (f < 165) return 'Resting';
  if (f < asleepAt) return 'Curling up';
  if (f < wakeAt) return f >= 388 && f < 420 ? 'Dreaming' : 'Deep sleep';
  if (f < 706) return 'Waking';
  return 'Sitting up';
}

// The film has a fixed sleep interval. In the garden Mistle stays
// tucked in until the second tap, even when automatic play is enabled.
export class Nester extends Snuggle {
  get nesting() {
    return this.mode === 'nest' || this.mode === 'curled' || this.mode === 'uncurl';
  }
  get settled() {
    return this.mode === 'curled' || super.settled;
  }
  get canPet() {
    return this.mode === 'curled' || super.canPet;
  }
  get collecting() {
    return super.collecting || (this.mode === 'curled' && this.snowing);
  }
  get phase() {
    if (this.mode === 'curled') return this.pet > 0.15 ? 'Taking a deep breath.' : 'Curled up asleep.';
    if (this.mode === 'nest') return this.frame < 115 ? 'Tucking paws...' : 'Curling up...';
    if (this.mode === 'uncurl') return 'Waking up...';
    return super.phase;
  }
  curl() {
    if (this.mode === 'curled') {
      this.enter('uncurl');
      this.frame = wakeAt;
      this.restTime = 0;
      return true;
    }
    if (!this.ballReady) return false;
    this.enter('nest');
    // Keep the chosen viewpoint for both halves of the transition.
    this.orbit = !this.reduced;
    this.grasp = null;
    this.calm = Number(this.reduced);
    this.restTime = 0;
    return true;
  }
  perform(dt) {
    const cover = this.cover;
    super.perform(dt);
    if (!this.nesting) return;
    this.calm = Math.min(1, Math.max(0, this.calm + dt * (this.reduced ? 4 : -4)));
    if (this.mode === 'curled') {
      if (!this.reduced) this.restTime += dt * fps;
      if (this.snowing) this.cover = Math.min(1, cover + (0.5 * dt) / fillSeconds);
      return;
    }
    if (this.snowing) this.cover = Math.max(0, this.cover - dt / 2);
    this.frame = (this.mode === 'nest' ? 0 : wakeAt) + this.actionFrame;
    if (this.mode === 'nest' && this.frame + 1e-7 >= asleepAt) {
      this.mode = 'curled';
      this.restTime = Math.max(0, this.frame - asleepAt);
      this.frame = asleepAt;
    } else if (this.frame + 1e-7 >= curlFrames) this.enter('awake');
  }
  after(mode) {
    super.after(mode);
    if (mode === 'uncurl') {
      this.next = 'yawn';
      this.due = this.clock + 0.75;
    }
  }
  animate(cat) {
    if (!this.nesting) {
      releaseCoat(cat);
      return super.animate(cat);
    }
    curlPose(cat, this.frame, this);
  }
  pose(cat, ball) {
    const label = super.pose(cat, ball);
    this.pillow?.(this.nesting ? this.frame : 0);
    return label;
  }
}
