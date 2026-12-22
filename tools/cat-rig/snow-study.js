import { winterView } from './framing.js';
import { curve, rad } from './shape.js';
import { reachFrames, touchFrame, thawFrame, meltFrame, soakFrame, reachPose } from './reach.js';
import { shakeFrames, shakePose } from './shake.js';

const duration = reachFrames + shakeFrames;

function framing(cat, id, w, h, wide, ratio, az) {
  const layout = winterView(cat, id, w, h, wide, ratio, az);
  if (wide) return layout;
  const camera = layout.camera;
  camera.x = -0.15;
  camera.z = 0.25;
  camera.height = Math.max(4.16, (5.6 * h) / w);
  camera.el = 8;
  camera.focus = ((layout.center / h - 0.5) * camera.height) / Math.cos(camera.el * rad);
  return layout;
}

function phase(f) {
  if (f < 123) return 'Takip';
  if (f < touchFrame) return 'Uzanma';
  if (f < thawFrame) return 'Temas';
  if (f < meltFrame) return 'Erime';
  if (f < soakFrame) return 'Damla';
  if (f < reachFrames) return 'Dönüş';
  return f < reachFrames + 88 ? 'Silkinme' : 'Oturuş';
}

// Reconstruct the fur and all airborne grains from the requested frame.
// Scrubbing in either direction must never advance the live garden clock.
export function snowStudy(winter, snow) {
  return {
    name: 'Kar tanesi',
    frames: duration,
    draw(state) {
      const f = state.frame;
      return winter.draw({
        ...state,
        duration,
        framing,
        act(cat, ball) {
          ball.visible = false;
          if (f < reachFrames) {
            const crystal = reachPose(cat, f);
            snow.update(
              {
                mode: 'reach',
                actionFrame: f,
                crystal,
                cover: curve(0, reachFrames - 12, f),
                collecting: true,
              },
              state,
            );
          } else {
            const t = f - reachFrames;
            shakePose(cat, t);
            snow.update({ mode: 'shake', actionFrame: t, cover: 1 }, state);
          }
          return phase(f);
        },
      });
    },
  };
}
