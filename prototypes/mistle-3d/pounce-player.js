import { carryPlayer, carryView } from './carry-player.js';
import { yawnControls } from './yawn-player.js';
import { playFrames } from './play.js';
import { Hunter } from './pounce.js';
import { drawPounce } from './pounce-film.js';
import { FlungSnow } from './pounce-snow.js';
import { curve } from './shape.js';

// Leave room for the extended tail if Mistle was set down at the far
// left of the garden. Ease the view back with the follow-through.
export function huntView(c, cat, id, w, h, wide, ratio, az, walkFrame) {
  const layout = carryView(c.offset, cat, id, w, h, wide, ratio, az, walkFrame);
  if (!wide && c.offset < -0.46 && c.stalkFrame) {
    const f = c.stalkFrame;
    layout.camera.z += (c.offset + 0.46) * curve(0, 54, f) * curve(138, 111, f);
  }
  return layout;
}

export function pouncePlayer(input) {
  const { winter, limited } = input;
  const spray = new FlungSnow(winter.stage);
  const c = new Hunter(winter.stage.cat, limited, Math.random, spray);
  return carryPlayer(input, pounceControls(input, c, spray));
}

export function pounceControls(input, c, spray) {
  const { winter } = input;
  const wake = yawnControls(input, c);
  const button = document.getElementById('pounce');
  return {
    companion: c,
    frameView: (...args) => huntView(c, ...args),
    reviews: {
      pounce: {
        name: 'Pusu',
        frames: playFrames,
        draw: (state) => drawPounce(winter, spray, c.stockings, state),
      },
      ...wake.reviews,
    },
    release() {
      wake.release();
      spray.update();
    },
    label: wake.label + ' Pusu için P, kartopunu yuvarlamak için T.',
    get prompt() {
      return c.reduced ? 'Topu usulca yuvarla.' : 'Topu yavaşça yuvarla.';
    },
    bind(command) {
      button.onclick = () => command(() => c.pounce());
      return { ...wake.bind(command), p: button };
    },
    sync() {
      wake.sync();
      button.disabled = !c.ballReady;
      button.dataset.playing = String(c.mode === 'pounce');
      button.querySelector('span').textContent = c.reduced ? 'İt' : 'Pusu';
      button.title = c.reduced ? 'Patisiyle geri itsin (P)' : 'Kartopuna atılsın (P)';
    },
  };
}
