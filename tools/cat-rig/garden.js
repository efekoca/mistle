import { Companion } from './companion.js';
import { fps } from './motion.js';
import { Stroll, paths } from './stroll.js';
import { stretchPose, stretchFrames } from './stretch.js';

// This clock advances only while the scene is visible. Explicit sleep
// stays asleep. Only a cat that took its own nap will wake by itself.
export class Garden extends Companion {
  constructor(cat, reduced = false, random = Math.random) {
    super(cat, reduced);
    this.random = random;
    this.enabled = true;
  }
  reset() {
    super.reset();
    this.trip = null;
    this.trips = 0;
    this.next = 'stroll';
    this.due = 6.5;
    this.sigh = false;
    this.nap = false;
  }
  get auto() {
    return this.enabled && !this.reduced;
  }
  get settled() {
    // A held pose can stop repainting under reduced motion. Timed stops
    // must keep ticking, even with the same four paws on the ground.
    return this.trip ? this.trip.parked && this.trip.attention === 1 : super.settled;
  }
  get canPet() {
    return super.canPet || this.mode === 'stroll' || this.mode === 'down';
  }
  get phase() {
    if (this.mode === 'stroll') {
      if (this.pet > 0.15 && this.trip.waiting) return 'Content';
      if (this.trip.waiting) return this.trip.parked ? 'Waiting for you.' : 'Looking around.';
      return this.trip.frame < 68
        ? 'Standing up...'
        : this.trip.frame > 510
          ? 'Sitting back down...'
          : 'Strolling in the snow.';
    }
    if (this.mode === 'stretch') return 'Stretching...';
    return super.phase;
  }
  setMotion(value) {
    if (value === this.reduced) return;
    super.setMotion(value);
    this.defer(6);
  }
  toggleAuto() {
    if (this.reduced) return;
    this.enabled = !this.enabled;
    if (this.enabled) this.due = this.clock + (this.mode === 'sleep' ? 11 : 3.5);
  }
  defer(seconds) {
    this.due = Math.max(this.due, this.clock + seconds);
  }
  engage() {
    if (this.mode === 'awake') this.defer(4.5);
  }
  stroke(side = 0) {
    if (this.mode === 'down') {
      this.sigh = true;
      return true;
    }
    if (!super.stroke(side)) return false;
    if (this.mode === 'stroll') {
      this.trip.stop(false);
      this.petUntil = Math.max(this.petUntil, this.clock + this.trip.arrival / this.pace + 0.53);
    } else this.defer(this.mode === 'sleep' ? 5.4 : 6);
    return true;
  }
  get pace() {
    return this.reduced ? 0.57 : 0.84;
  }
  walk() {
    if (this.mode === 'stroll') {
      if (this.trip.parked) {
        this.trip.resume();
        return true;
      }
      return this.trip.stop(true);
    }
    if (!this.ballReady) return false;
    // Alternate the route and the spot where Mistle looks back.
    const lookouts = [1, 18, 5, 4, 0, 19];
    const index = this.trips % paths.length;
    const stop = lookouts[this.trips % lookouts.length];
    this.trips++;
    this.trip = new Stroll(index, stop, 1.39 + this.random() * 0.84);
    this.enter('stroll');
    return true;
  }
  stretch() {
    if (!this.ballReady) return false;
    this.enter('stretch');
    return true;
  }
  sleep(automatic = false) {
    if (!super.sleep()) return false;
    this.nap = automatic && this.mode === 'down';
    return true;
  }
  after(mode) {
    const time = (lo, hi) => this.clock + lo + this.random() * (hi - lo);
    if (this.mode === 'sleep') {
      this.due = time(19, 33);
      if (this.sigh) {
        this.sigh = false;
        this.stroke();
      }
      return;
    }
    if (this.mode !== 'awake') return;
    if (mode === 'up') {
      this.next = 'stretch';
      this.due = time(2.1, 3.3);
    } else if (mode === 'stroll') {
      this.next = 'nap';
      this.due = time(8, 14);
    } else {
      this.next = 'stroll';
      this.due = mode === 'stretch' ? time(4.5, 9) : time(9, 15);
    }
  }
  tick(dt) {
    const before = this.mode;
    super.tick(dt);
    this.perform(dt);
    if (before !== this.mode) this.after(before);
    if (this.auto && this.clock >= this.due && !this.held && !this.pet && this.petUntil <= this.clock)
      this.idle();
  }
  perform(dt) {
    if (this.mode === 'stroll') {
      this.trip.tick(dt * this.pace);
      if (this.trip.finished) {
        this.trip = null;
        this.enter('awake');
      }
    } else if (this.mode === 'stretch' && this.elapsed >= stretchFrames / fps) this.enter('awake');
  }
  idle() {
    if (this.mode === 'sleep' && this.nap) this.sleep();
    else if (this.mode === 'awake') {
      if (this.next === 'nap') this.sleep(true);
      else if (this.next === 'stretch') this.stretch();
      else this.walk();
    }
  }
  animate(cat) {
    if (this.mode === 'stroll') this.trip.pose(cat, this);
    else if (this.mode === 'stretch') stretchPose(cat, this.elapsed * fps);
    else super.animate(cat);
  }
}
