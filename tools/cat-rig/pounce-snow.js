import { Object3D } from 'three';
import { powderMesh } from './powder.js';
import { fps } from './motion.js';
import { pouncePose } from './pounce-pose.js';
import { snowball } from './play.js';
import { curve, mix, tau, v } from './shape.js';

// Record the contact positions once, in the same local coordinates as the
// rig. Sampling a clip in reverse should lift the exact same grains.
export function kicks(cat) {
  const events = [];
  const [near, far] = cat.joint.legs;
  const add = (frame, pad, spread, speed, count) => {
    pouncePose(cat, frame);
    const origin = pad.p.clone();
    origin.y = 0;
    events.push({ frame, origin, spread, speed, count });
  };
  add(115, far.foot, 0.48, -1.48, 23);
  add(116, near.foot, 0.72, -1.89, 32);
  add(132, far.paw, 1.21, 0.97, 24);
  add(134, far.foot, 1.6, 0.74, 15);
  add(136, near.foot, 1.8, 0.82, 21);
  const contact = (frame, speed, count) => {
    const origin = snowball.point(frame);
    origin.y = 0;
    events.push({ frame, origin, spread: 0.92, speed, count });
  };
  contact(snowball.catchAt, -0.62, 12);
  contact(snowball.hitAt, 1.15, 19);
  const { releaseAt, vy, gravity, radius } = snowball;
  const fall = Math.sqrt(vy * vy + 2 * gravity * (snowball.point(releaseAt).y - radius));
  contact(releaseAt + (vy + fall) / gravity, 0.66, 13);
  pouncePose(cat, 0);
  return events;
}

function scatter(cat) {
  let seed = 769;
  const random = () => (seed = (Math.imul(1664525, seed) + 1013904223) >>> 0) / 4294967296;
  const chips = [];
  for (const { frame, origin, count, speed, spread } of kicks(cat)) {
    for (let i = 0; i < count; i++) {
      const angle = (2 * random() - 1) * spread;
      const radius = 0.008 + 0.027 * random() ** 2;
      const energy = (0.56 + 0.86 * random()) * Math.abs(speed);
      const push = v(Math.sin(angle), 0, Math.sign(speed) * Math.cos(angle));
      const start = origin.clone().addScaledVector(push, 0.072 + 0.125 * random());
      const velocity = push.multiplyScalar(energy * (0.82 + 0.85 * random()));
      velocity.x += (random() - 0.5) * 1.3;
      velocity.y = 0.45 + energy * (0.71 + 0.98 * random());
      const drag = mix(3.2, 1.08, radius / 0.04);
      chips.push({ frame: frame + 2.7 * random(), start, velocity, radius, drag, spin: random() * tau });
    }
  }
  return chips;
}

export class FlungSnow {
  constructor(stage) {
    this.chips = scatter(stage.cat);
    this.grains = powderMesh(this.chips.length);
    this.grains.name = 'Paw spray';
    this.item = new Object3D();
    stage.scene.add(this.grains);
  }
  update(frame = -1) {
    const { grains, item } = this;
    grains.count = 0;
    if (frame < 110 || frame > 430) return;
    for (const chip of this.chips) {
      const time = (frame - chip.frame) / fps;
      if (time < 0 || time > 0.78) continue;
      // Linear air resistance and gravity, in seconds. Short, low arcs
      // keep the powdered snow below the face, even from a side view.
      const { drag, spin } = chip;
      const travel = -Math.expm1(-time * drag) / drag;
      const p = item.position.copy(chip.start).addScaledVector(chip.velocity, travel);
      p.y -= (14.8 / drag) * (time - travel);
      const r = chip.radius * curve(0, 0.035, time) * curve(-0.09, 0.035, p.y);
      if (r < 0.0008) continue;
      p.y = Math.max(r * 0.47, p.y);
      item.rotation.set(spin + time * 8, 3 * spin + time * 12, 2 * spin - time * 9);
      item.scale.set(r, r * 0.72, r * 0.89);
      item.updateMatrix();
      grains.setMatrixAt(grains.count++, item.matrix);
    }
    if (grains.count) grains.instanceMatrix.needsUpdate = true;
  }
}
