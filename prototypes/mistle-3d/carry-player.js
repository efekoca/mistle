import { Cradle } from './carry.js';
import { carryFrames, rehearsal } from './carry-film.js';
import { flurryPlayer } from './flurry-player.js';
import { gardenView } from './garden-scene.js';
import { curve, rad } from './shape.js';

// Fit both ends of the lane without zooming during a grab. The apparent
// size of the desktop version stays at the native 20 points per unit.
export function carryView(offset, cat, id, w, h, wide, ratio, az, walkFrame = 0) {
  const layout = gardenView(cat, id, w, h, wide, ratio, az, walkFrame);
  const { camera } = layout;
  if (!wide) {
    const outer = curve(167, 322, walkFrame) * curve(565, 430, walkFrame);
    const span = 8.2 + 1.9 * outer;
    const top = Math.min(0.28 * h, (h / ratio <= 450 ? 67 : 97) * ratio);
    const scale = Math.min((layout.center - top) / 3.56, w / span);
    camera.height = h / scale;
    camera.focus = (layout.center - 0.5 * h) / (scale * Math.cos(camera.el * rad));
    camera.x = 0.53 * Math.sin(az * rad);
    camera.z = 0.53 * Math.cos(az * rad);
  }
  camera.z -= offset;
  return layout;
}

export function carryPlayer(input, extra) {
  const c = extra?.companion ?? new Cradle(input.winter.stage.cat, input.limited);
  const button = document.getElementById('lift');
  let seek;
  return flurryPlayer(input, {
    companion: c,
    release() {
      c.stockings();
      extra?.release();
    },
    reviews: {
      ...extra?.reviews,
      carry: {
        name: 'Kucak',
        frames: carryFrames,
        draw(state) {
          seek ??= rehearsal(c.cat, c.stockings);
          const pose = seek(state.frame);
          return input.winter.draw({
            ...state,
            id: 'play',
            duration: carryFrames,
            act: (cat, ball) => pose.pose(cat, ball),
            framing: (...args) => carryView(pose.offset, ...args),
          });
        },
      },
    },
    frameView: extra?.frameView ?? ((...args) => carryView(c.offset, ...args)),
    label:
      'Gövdesinden tutup taşı veya başını okşa. Kaldırmak ve bırakmak için B, taşımak için yön tuşları.' +
      (extra?.label ?? ''),
    prompt(mode, grip) {
      if (mode === 'awake') return extra?.prompt ?? 'Gövdesinden tutup taşı.';
      if (mode === 'carry') {
        if (grip) return 'Bıraktığında kara inecek.';
        return matchMedia('(pointer: coarse)').matches
          ? 'Gövdesini sürükleyerek taşı.'
          : 'Yön tuşlarıyla taşı, B ile bırak.';
      }
    },
    bind(command) {
      button.onclick = () => command(() => (c.mode === 'carry' ? c.lower() : c.pickUp()));
      return { ...extra?.bind(command), b: button };
    },
    navigate(key) {
      if (c.mode !== 'carry') return false;
      const { targetZ, targetY } = c.lift;
      if (key === 'ArrowLeft') c.guide(targetZ - 0.24, targetY);
      else if (key === 'ArrowRight') c.guide(targetZ + 0.24, targetY);
      else if (key === 'ArrowUp') c.guide(targetZ, targetY + 0.16);
      else if (key === 'ArrowDown') c.guide(targetZ, targetY - 0.16);
      else return false;
      return true;
    },
    sync() {
      extra?.sync();
      const raised = c.mode === 'carry';
      button.disabled = !c.ballReady && !raised;
      button.dataset.playing = String(raised);
      button.querySelector('span').textContent = raised ? 'Bırak' : 'Kaldır';
      button.title = raised ? 'Kara bırak (B)' : 'Kucağına al (B)';
    },
  });
}
