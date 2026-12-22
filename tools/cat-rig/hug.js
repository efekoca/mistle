import { fps } from './motion.js';
import { playFrames, snowball } from './play.js';
import { curve, q } from './shape.js';
import { Hunter, pouncePhase } from './pounce.js';
import { catchTime, embrace, holdAt, hugFur, hugPose } from './hug-pose.js';

export function hugPhase(f) {
  const t = f - holdAt;
  if (t <= 0 || t >= embrace) return pouncePhase(catchTime(f));
  if (t < 64) return 'Rolling over';
  if (t < 138) return 'Paw play';
  if (t < 177) return 'Snuggling';
  return 'Sitting up';
}

// Preserve the approach from wherever the player left the ball, and
// resume its return trajectory only when it has settled on the snow.
function pauseRoll(path) {
  const start = path.duration - (playFrames - holdAt) / fps;
  const pause = embrace / fps;
  return {
    ...path,
    original: path,
    duration: path.duration + pause,
    at(time) {
      if (time <= start) return path.at(time);
      if (time < start + pause)
        return { frame: holdAt + (time - start) * fps, point: snowball.point(holdAt) };
      const sample = path.at(time - pause);
      sample.frame += embrace;
      return sample;
    },
  };
}

export function turnBall(ball, grasp, offset = 0) {
  const [snow, shade] = ball.children;
  snow.quaternion.copy(grasp.spin).multiply(q(offset / snowball.radius));
  shade.material.opacity *= curve(0.72, 0, ball.position.y - snowball.radius);
}

export class Snuggle extends Hunter {
  get hugging() {
    return this.mode === 'pounce' && !!this.path?.original;
  }
  get playFrame() {
    return this.hugging ? catchTime(this.frame) : super.playFrame;
  }
  get phase() {
    return this.hugging ? hugPhase(this.frame) : super.phase;
  }
  hug() {
    if (this.reduced || !this.pounce()) return false;
    this.path = pauseRoll(this.path);
    return true;
  }
  setMotion(value) {
    // Until the roll starts we can take the ordinary landing instead.
    // Mid-roll, keep the grip and ease back to the floor at reduced speed.
    if (value && this.hugging && this.frame <= holdAt) {
      const base = this.playFrame;
      this.elapsed -= (this.frame - base) / fps;
      this.frame = base;
      this.path = this.path.original;
    }
    super.setMotion(value);
  }
  animate(cat) {
    this.grasp = null;
    if (!this.hugging) return super.animate(cat);
    this.grasp = hugPose(cat, this.frame, this.ball);
    if (this.grasp) this.ball.copy(this.grasp.point);
  }
  dressLegs() {
    if (this.grasp) hugFur(this.stockings, this.frame);
    else super.dressLegs();
  }
  pose(cat, ball) {
    const label = super.pose(cat, ball);
    if (this.grasp) turnBall(ball, this.grasp, this.offset);
    this.contact?.(this.hugging ? this.frame : 0, this.grasp?.point);
    return label;
  }
}
