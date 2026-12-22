import { Dawn } from './yawn.js';
import { snowball, playPhases } from './play.js';
import { toss } from './throw.js';
import { pouncePose } from './pounce-pose.js';
import { curve } from './shape.js';

// Unfold the fur while the heel is still under the thigh, before the
// hind legs extend. Fold it back as the haunches settle over the toes.
export function pounceFur(dress, f) {
  dress(0.16 * curve(14, 38, f) * curve(138, 127, f), true);
}

export function pouncePhase(f) {
  if (f < 32) return 'Tracking';
  if (f < 67) return 'Crouching';
  if (f < 109) return 'Winding up';
  if (f < snowball.catchAt) return 'Pouncing';
  return playPhases.filter(([start]) => f >= start).at(-1)[1];
}

export class Hunter extends Dawn {
  constructor(cat, reduced, random, spray) {
    super(cat, reduced, random);
    this.spray = spray;
  }
  dressLegs() {
    if (this.stalkFrame) pounceFur(this.stockings, this.stalkFrame);
    else super.dressLegs();
  }
  get stalkFrame() {
    if (this.mode === 'pounce') return this.playFrame;
    return this.mode === 'toss' ? this.withdraw * curve(0.32, 0, this.elapsed) : 0;
  }
  get playFrame() {
    return this.frame;
  }
  reset() {
    super.reset();
    this.soft = null;
    this.withdraw = 0;
  }
  get phase() {
    return this.mode === 'pounce' ? pouncePhase(this.frame) : super.phase;
  }
  pounce() {
    if (this.reduced) return this.roll();
    return this.take() && this.release({ tap: true, pounce: true });
  }
  release(gesture = {}) {
    if (!this.held) return false;
    const { vz, vy = 0 } = gesture;
    const slow =
      !gesture.cancel &&
      !gesture.tap &&
      vz < -0.32 &&
      vz >= -1.6 &&
      this.ball.y <= snowball.radius + 0.04 &&
      Math.abs(vy) <= 0.6;
    if (this.reduced || (!slow && !gesture.pounce)) return super.release(gesture);
    this.held = false;
    const from = this.ball.clone();
    const launch = { ...gesture, pounce: true, limit: this.ballLimit };
    this.path = toss(from, launch);
    this.soft = () => toss(from, { ...launch, gentle: true });
    this.enter('pounce');
    return true;
  }
  setMotion(value) {
    // Both continuations share the approach and first touch. Before
    // takeoff, ease into a seated catch. Once airborne, land on the
    // planned spot, then return the ball with a grounded nudge.
    if (value && this.mode === 'pounce' && this.soft && this.frame < snowball.stopAt) {
      this.path = this.soft();
      this.soft = null;
      if (this.frame < 105) {
        const { elapsed, path, frame } = this;
        this.withdraw = frame;
        this.enter('toss');
        this.frame = frame;
        this.path = { caught: true, duration: path.duration - elapsed, at: (t) => path.at(elapsed + t) };
      }
    }
    super.setMotion(value);
  }
  perform(dt) {
    super.perform(dt);
    if (this.mode !== 'pounce') return;
    if (this.snowing) this.cover = Math.max(0, this.cover - dt / 1.8);
    if (!this.soft && this.frame >= snowball.catchAt) this.mode = 'toss';
  }
  after(mode) {
    if (mode === 'toss') this.withdraw = 0;
    if (mode === 'pounce') {
      this.soft = null;
      if (this.mode === 'toss') return;
    }
    super.after(mode);
  }
  animate(cat) {
    if (this.mode === 'pounce') pouncePose(cat, this.frame, this.ball);
    else super.animate(cat);
  }
  pose(cat, ball) {
    const phase = super.pose(cat, ball);
    this.spray?.update(this.mode === 'pounce' && !this.reduced ? this.playFrame : -1);
    return phase;
  }
}
