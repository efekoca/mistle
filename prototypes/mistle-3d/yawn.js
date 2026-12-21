import { Cradle } from './carry.js';
import { fps } from './motion.js';
import { yawnJaw } from './yawn-jaw.js';
import { yawnFrames, yawnPose } from './yawn-pose.js';

export class Dawn extends Cradle {
  constructor(cat, reduced, random) {
    super(cat, reduced, random);
    this.jaw = yawnJaw(cat);
  }
  reset() {
    super.reset();
    this.jaw?.();
    this.next = 'yawn';
    this.due = 2.8;
  }
  get phase() {
    if (this.mode !== 'yawn') return super.phase;
    return this.yawnTime < 15 ? 'Gözleri kapanıyor…' : this.yawnTime < 107 ? 'Esniyor…' : 'Keyfi yerinde.';
  }
  yawn(automatic = false) {
    if (!this.ballReady) return false;
    this.enter('yawn');
    this.yawnTime = 0;
    this.calm = Number(this.reduced);
    this.followWithStretch = automatic;
    return true;
  }
  perform(dt) {
    super.perform(dt);
    if (this.mode !== 'yawn') return;
    // Keep the breath in phase when motion preferences change mid-yawn.
    this.yawnTime += dt * (this.reduced ? yawnFrames / 2.6 : fps);
    this.calm = Math.min(1, Math.max(0, this.calm + dt * (this.reduced ? 3 : -3)));
    if (this.yawnTime + 1e-7 >= yawnFrames) {
      this.jaw();
      this.enter('awake');
    }
  }
  after(mode) {
    super.after(mode);
    if (mode === 'up') this.next = 'yawn';
    if (mode === 'up' || (mode === 'shake' && this.next === 'yawn')) this.due = this.clock + 0.55;
    if (mode === 'yawn' && this.followWithStretch) {
      this.next = 'stretch';
      this.due = this.clock + 0.56;
    }
  }
  idle() {
    if (this.next === 'stretch' && this.ballReady) return this.stretch();
    if (this.next !== 'yawn' || !this.ballReady) return super.idle();
    // Preserve the invitation while a full coat is shaken off first.
    if (this.snowing && this.cover >= 1 && this.clock >= this.shakeAfter) return this.shake();
    this.yawn(true);
  }
  animate(cat) {
    if (this.mode === 'yawn') this.jaw(yawnPose(cat, this.yawnTime, this.calm), this.yawnTime);
    else super.animate(cat);
  }
}
