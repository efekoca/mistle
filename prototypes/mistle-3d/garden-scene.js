import { curve, mix, rad, v } from './shape.js';
import { fps } from './motion.js';
import { playFrames } from './play.js';
import { winterView } from './framing.js';

// Leave extra room for the outer bend only as the cat crosses it.
// The right edge stays anchored to the ball on narrow screens.
export function gardenView(cat, id, w, h, wide, ratio, az = -63, walkFrame = 0) {
  const layout = winterView(cat, id, w, h, wide, ratio, az);
  layout.camera.followLight = true;
  if (wide) return layout;
  const follow = curve(167, 322, walkFrame) * (1 - curve(430, 565, walkFrame));
  const span = Math.max((4.04 * w) / h, mix(6.24, 7.94, follow));
  const scale = w / span;
  const el = 8;
  const lateral = Math.max(-0.31, 3.54 - span * 0.5),
    depth = 0.53;
  const a = az * rad;
  layout.camera = {
    ...layout.camera,
    el,
    x: lateral * Math.cos(a) + depth * Math.sin(a),
    z: depth * Math.cos(a) - lateral * Math.sin(a),
    height: h / scale,
    focus: (layout.center - h * 0.5) / (scale * Math.cos(el * rad)),
  };
  return layout;
}

function padShape() {
  const p = new Path2D();
  p.moveTo(0, -0.092);
  p.bezierCurveTo(0.127, -0.139, 0.127, -0.051, 0.056, -0.003);
  p.bezierCurveTo(0.022, 0.037, -0.022, 0.037, -0.056, -0.003);
  p.bezierCurveTo(-0.127, -0.051, -0.127, -0.139, 0, -0.092);
  for (const s of [-1, 1]) {
    for (const [dx, dz, r] of [
      [0.095, 0.046, 0.54],
      [0.035, 0.097, 0.21],
    ]) {
      p.moveTo(dx * s, dz);
      p.ellipse(dx * s, dz, 0.028, 0.043, r * s, 0, 2 * Math.PI);
    }
  }
  return p;
}

export class Tracks {
  constructor() {
    this.steps = [];
    this.ground = new Map();
  }
  sample(c) {
    if (c.reduced || c.clock < this.time) {
      this.steps = [];
      this.ground.clear();
    }
    this.time = c.clock;
    this.offset = c.offset ?? 0;
    this.steps = this.steps.filter((step) => c.clock - step.time < 14);
    if (c.mode !== 'stroll' || c.reduced) {
      this.ground.clear();
      return;
    }
    const { legs } = c.cat.joint;
    for (const leg of legs) {
      for (const paw of [leg.paw, leg.foot]) {
        const touching = paw.p.y <= 0.11731;
        if (touching && this.ground.get(paw) === false) {
          const axis = v(0, 0, 1).applyQuaternion(paw.q);
          this.steps.push({
            time: c.clock,
            x: paw.p.x,
            z: paw.p.z + this.offset,
            yaw: Math.atan2(axis.x, axis.z),
          });
        }
        this.ground.set(paw, touching);
      }
    }
  }
  // Stamp only on touchdown. Store snow coordinates, so changing size or
  // coat leaves each indentation where the paw actually touched the ground.
  draw(ctx, layout, day) {
    if (!this.steps.length) return;
    const { camera, base, ch } = layout;
    const angle = camera.az * rad;
    const scale = ch / camera.height;
    const compress = Math.sin(camera.el * rad);
    this.pad ??= padShape();
    const ca = Math.cos(angle),
      sa = Math.sin(angle);
    ctx.save();
    for (const step of this.steps) {
      const age = this.time - step.time;
      const fade = curve(0, 0.12, age) * (1 - curve(5, 14, age));
      const x = step.x - camera.x,
        z = step.z - this.offset - camera.z;
      const u = ctx.canvas.width / 2 + scale * (ca * x - sa * z),
        w = base + scale * compress * (sa * x + ca * z);
      const a = step.yaw - angle;
      const sin = scale * Math.sin(a),
        cos = scale * Math.cos(a);
      ctx.setTransform(cos, -compress * sin, sin, compress * cos, u, w + scale * 0.005);
      ctx.fillStyle = '#edfaff';
      ctx.globalAlpha = 0.28 * fade;
      ctx.fill(this.pad);
      ctx.setTransform(cos, -compress * sin, sin, compress * cos, u, w);
      ctx.fillStyle = day ? '#6689b4' : '#1d385d';
      ctx.globalAlpha = 0.29 * fade;
      ctx.fill(this.pad);
    }
    ctx.restore();
  }
}

export function gardenScene(winter, c, tracks = new Tracks(), effects, frameView = gardenView) {
  return (state = {}) =>
    winter.draw({
      ...state,
      id: 'play',
      frame: (c.clock * fps) % playFrames,
      az: -63,
      act: (cat, ball) => {
        const phase = c.pose(cat, ball);
        tracks.sample(c);
        effects?.update(c, state);
        return phase;
      },
      framing: (...args) => frameView(...args, c.trip?.frame ?? 0),
      ground: state.wide ? null : (ctx) => tracks.draw(ctx, winter.layout, state.day),
    });
}
