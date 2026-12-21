import { rad } from './shape.js';

// Native texture at 2× backing scale, with 8 pt below the floor for shadows.
export const desktop = { width: 288, height: 80, baseline: 72, scale: 20 };
export function winterView(cat, id, w, h, wide = false, ratio = 1, az = -63) {
  const tracking = id === 'walk' && !wide;
  const follow = Math.max(0, Math.min(0.7, (1.9 - w / h) * 0.75));
  const span = id === 'play' ? 6.2 : id === 'walk' ? 8 - 3.45 * follow : 4.79;
  const scale = wide ? desktop.scale * ratio : Math.min(h / (id === 'walk' ? 4.18 : 3.92), w / span);
  const base = wide ? h - 2.8 * ratio : h * (0.835 - 0.09 * Math.min(1, Math.max(0, (1 - w / h) * 2)));
  const cw = wide ? Math.ceil(desktop.width * ratio) : w,
    ch = wide ? Math.ceil(desktop.height * ratio) : h;
  const center = wide ? desktop.baseline * ratio : base;
  const el = wide ? 1.5 : 6;
  const { hips, chest } = cat.joint;
  // On narrow screens follow part of the path. Wide screens show the
  // whole circuit with a fixed camera, so planted feet stay still.
  const x = wide ? 0 : tracking ? (follow * (hips.p.x + chest.p.x)) / 2 - (1 - follow) * 0.61 : -0.082;
  const z = wide
    ? 0
    : tracking
      ? (follow * (hips.p.z + chest.p.z)) / 2 + (1 - follow) * 0.74
      : id === 'play'
        ? 0.42
        : -0.17;
  const focus = (center - ch * 0.5) / (scale * Math.cos(el * rad));
  return {
    cw,
    ch,
    center,
    base,
    camera: { followLight: id === 'walk', height: ch / scale, az, el, focus, x, z },
  };
}

// Apply the same 1 pt load falloff as the 2D rig in effects-render.
export function supports(stage) {
  const feet = stage.cat.joint.legs.flatMap((leg) => [leg.paw.p, leg.foot.p]);
  const xs = feet.map((p) => p.clone().project(stage.camera).x * desktop.width * 0.5);
  const weights = feet.map((p) => Math.max(0, Math.min(1, 1 - desktop.scale * (p.y - 0.1173))));
  const total = weights.reduce((sum, n) => sum + n, 0);
  if (!total) throw Error('No supporting paw');
  return [xs, weights.map((n) => n / total)];
}
