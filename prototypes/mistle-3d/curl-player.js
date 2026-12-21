import { carryPlayer } from './carry-player.js';
import { hugControls } from './hug-player.js';
import { FlungSnow } from './pounce-snow.js';
import { Nester } from './curl.js';
import { curlFrames } from './curl-pose.js';
import { curlContact, drawCurl } from './curl-film.js';
import { curve } from './shape.js';

export function curlPlayer(input) {
  const { winter, limited } = input;
  const spray = new FlungSnow(winter.stage);
  const c = new Nester(winter.stage.cat, limited, Math.random, spray);
  const prior = hugControls(input, c, spray);
  const contact = curlContact(winter.stage);
  c.pillow = contact;
  const button = document.getElementById('curl');
  return carryPlayer(input, {
    ...prior,
    frameView(cat, id, w, h, wide, ratio, az, walkFrame) {
      // Turn with the head. The camera still projects the ball, paw prints
      // and pointer hit targets from the same garden coordinates.
      const turn = c.nesting && c.orbit ? curve(146, 275, c.frame) * curve(715, 592, c.frame) : 0;
      return prior.frameView(cat, id, w, h, wide, ratio, az - 35 * turn, walkFrame);
    },
    reviews: {
      curl: { name: 'Yumak', frames: curlFrames, draw: (state) => drawCurl(winter, contact, state) },
      ...prior.reviews,
    },
    release() {
      prior.release();
      contact();
    },
    label: prior.label + ' Kıvrılıp uyuması ve uyanması için M.',
    get prompt() {
      return matchMedia('(pointer: coarse)').matches
        ? 'Kıvrıl düğmesine dokun.'
        : 'Kıvrılması için M’ye bas.';
    },
    bind(command) {
      button.onclick = () => command(() => c.curl());
      return { ...prior.bind(command), m: button };
    },
    sync() {
      prior.sync();
      const sleeping = c.mode === 'curled';
      button.disabled = !c.ballReady && !sleeping;
      button.dataset.playing = String(c.nesting);
      const label = sleeping ? 'Uyan' : 'Kıvrıl';
      if (button.title === label + ' (M)') return;
      button.querySelector('span').textContent = label;
      button.title = label + ' (M)';
    },
  });
}
