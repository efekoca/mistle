import { Garden } from './garden.js';
import { fps } from './motion.js';
import { reachFrames, touchFrame, thawFrame, meltFrame, reachPose } from './reach.js';
import { shakeFrames, shakePose } from './shake.js';

// A shorter exposure than the desktop app lets a visitor see a whole
// snowfall in one sitting. All timings use visible elapsed seconds.
export const fillSeconds = 9;
export class SnowGarden extends Garden {
  reset() {
    super.reset();
    this.due = 3.25;
    this.cover = 0;
    this.snowing = !this.reduced;
    this.invite = true;
    this.shakeAfter = 0;
    this.crystal = this.origin = null;
  }
  get actionFrame() {
    return this.elapsed * fps;
  }
  get phase() {
    const f = this.actionFrame;
    if (this.mode === 'reach') {
      if (f < touchFrame * 0.59) return 'Watching a snowflake.';
      if (f < touchFrame) return 'Reaching out...';
      if (f < thawFrame) return 'Caught it!';
      return f < meltFrame ? 'Melting on a paw...' : 'The snowflake melted.';
    }
    if (this.mode === 'shake') return f < 88 ? 'Shaking off...' : 'Relieved.';
    return super.phase;
  }
  get moving() {
    return super.moving || (this.cover > 0 && !this.snowing);
  }
  setMotion(value) {
    if (value && this.mode === 'shake') {
      // Stop the oscillation now. The handoff keeps the last drawn pose
      // and eases back to a seated cat without restarting the shake.
      if (this.actionFrame > 28) this.cover = 0;
      this.enter('awake');
      this.after('shake');
    }
    super.setMotion(value);
    if (value) this.snowing = false;
  }
  setSnow(value) {
    this.snowing = value && !this.reduced;
  }
  catchFlake(origin = null) {
    if (!this.ballReady) return false;
    this.origin = origin;
    this.invite = false;
    this.enter('reach');
    return true;
  }
  shake() {
    if (!this.ballReady || this.reduced) return false;
    this.shakeAfter = this.clock + 42;
    this.enter('shake');
    return true;
  }
  get collecting() {
    return this.snowing && !this.held && (this.resting || this.mode === 'reach');
  }
  perform(dt) {
    if (this.mode === 'shake') {
      if (this.actionFrame + 1e-7 >= shakeFrames) {
        this.cover = 0;
        this.enter('awake');
      }
      return;
    }
    if (!this.snowing) this.cover = Math.max(0, this.cover - dt / 0.85);
    else if (this.mode === 'stroll' && !this.trip.waiting) this.cover = Math.max(0, this.cover - dt / 4);
    else if (this.mode === 'stretch' || this.mode === 'toss')
      this.cover = Math.max(0, this.cover - dt / 1.8);
    else if (this.collecting) {
      const rate = this.mode === 'reach' ? 0.52 : 1;
      this.cover = Math.min(1, this.cover + (dt * rate) / fillSeconds);
    }
    if (this.mode === 'reach') {
      if (this.actionFrame + 1e-7 >= reachFrames) {
        this.crystal = this.origin = null;
        this.enter('awake');
      }
    } else super.perform(dt);
  }
  after(mode) {
    if (mode === 'reach' || mode === 'shake') {
      // Snow can interrupt the idle sequence. Preserve the next walk,
      // post-nap stretch or rest rather than rescheduling all three.
      this.due = this.clock + (mode === 'reach' ? 2.9 : 3.5);
      return;
    }
    super.after(mode);
    if (mode === 'stretch') this.invite = true;
  }
  idle() {
    if (this.ballReady && this.snowing) {
      // Don't make the kitten shake right before a nap or repeat the
      // same flourish immediately after waking and stretching.
      if (this.cover >= 1 && this.next !== 'nap' && this.clock >= this.shakeAfter) return this.shake();
      if (this.invite && this.next === 'stroll') return this.catchFlake();
    }
    super.idle();
  }
  animate(cat) {
    if (this.mode === 'reach') this.crystal = reachPose(cat, this.actionFrame, this.origin);
    else if (this.mode === 'shake') shakePose(cat, this.actionFrame);
    else super.animate(cat);
  }
}
