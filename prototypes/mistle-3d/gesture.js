import { rad } from './shape.js';
import { snowball } from './play.js';

// The desktop view sits on a smaller, bottom-aligned WebGL surface.
// Keep both the draw offset and the projected bone positions in backing pixels.
export function projection(screen, winter) {
  const { cw, ch, base, center, camera } = winter.layout;
  const scale = ch / camera.height;
  const project = (world) => {
    const n = world.clone().project(winter.stage.camera);
    return {
      x: Math.round((screen.width - cw) / 2) + ((1 + n.x) * cw) / 2,
      y: Math.round(base - center) + ((1 - n.y) * ch) / 2,
    };
  };
  const az = camera.az * rad,
    el = camera.el * rad;
  function displacement(dx, dy) {
    const dz = dx / (-scale * Math.sin(az));
    return { dz, dy: (-dy / scale + dz * Math.cos(az) * Math.sin(el)) / Math.cos(el) };
  }
  return { project, displacement, scale };
}

export function hitTest(view, pt, companion, pad) {
  const { scale, project } = view;
  const hit = (p, w, h = w, extra = pad) => {
    const { x, y } = project(p);
    return ((pt.x - x) / (w * scale + extra)) ** 2 + ((pt.y - y) / (h * scale + extra)) ** 2 <= 1;
  };
  if (companion.ballReady && hit(companion.ball, snowball.radius + 0.03)) return 'ball';
  const carrying = companion.mode === 'carry';
  if (!companion.canPet && !carrying) return null;
  const { head, ears, hips, chest, ribs, legs, tail } = companion.cat.joint;
  const body = (extra) =>
    hit(hips.p, 0.65, 0.6, extra) || hit(chest.p, 0.51, 0.56, extra) || hit(ribs.p, 0.59, 0.52, extra);
  if (carrying) return body(pad) ? 'body' : null;
  // At desktop scale the minimum touch target around the head would
  // cover the back. Resolve real overlaps before adding touch padding.
  const lift = companion.pickUp && companion.ballReady;
  if (lift && body(0) && !hit(head.p, 0.81, 0.62, 0)) return 'body';
  if (hit(head.p, 0.81, 0.62) || ears.some((e) => hit(e.p, 0.23, 0.33))) return 'pet';
  if (body(pad)) return lift ? 'body' : 'pet';
  return legs.some(
    (l) => hit(l.paw.p, 0.25, 0.17) || hit(l.foot.p, 0.24, 0.16) || hit(l.elbow.p, 0.19, 0.29),
  ) || tail.some((b) => hit(b.p, 0.153))
    ? 'pet'
    : null;
}

// Keep a short pointer trail even when the sphere is at the limit of its
// reach. A paused hand drops the ball without recycling an earlier flick.
export class Drag {
  constructor(view, start, time, origin, ratio) {
    this.view = view;
    this.start = start;
    this.ratio = ratio;
    this.origin = origin.clone();
    this.trail = [{ time, dz: 0, dy: 0 }];
    this.moved = false;
  }
  move(point, time) {
    const dx = point.x - this.start.x,
      dy = point.y - this.start.y;
    if (Math.hypot(dx, dy) >= 4 * this.ratio) this.moved = true;
    const d = this.view.displacement(dx, dy);
    const last = this.trail.at(-1);
    if (last.dz !== d.dz || last.dy !== d.dy) {
      this.trail.push({ ...d, time });
      while (this.trail.length > 2 && time - this.trail[1].time > 60) this.trail.shift();
    }
    return { z: this.origin.z + d.dz, y: this.origin.y + d.dy };
  }
  release(time) {
    if (!this.moved) return { tap: true };
    const a = this.trail[0],
      b = this.trail.at(-1);
    if (time - b.time > 50 || b.time <= a.time) return { cancel: true };
    const rate = 1000 / Math.max(12, b.time - a.time);
    return { vz: (b.dz - a.dz) * rate, vy: (b.dy - a.dy) * rate };
  }
}
