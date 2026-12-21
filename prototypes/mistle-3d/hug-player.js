import { carryPlayer } from './carry-player.js';
import { pounceControls } from './pounce-player.js';
import { FlungSnow } from './pounce-snow.js';
import { Snuggle } from './hug.js';
import { hugFrames } from './hug-pose.js';
import { drawHug } from './hug-film.js';
import { hugContact } from './hug-details.js';

export function hugPlayer(input) {
  const { winter, limited } = input;
  const spray = new FlungSnow(winter.stage);
  const c = new Snuggle(winter.stage.cat, limited, Math.random, spray);
  return carryPlayer(input, hugControls(input, c, spray));
}

export function hugControls(input, c, spray) {
  const { winter } = input;
  const contact = hugContact(winter.stage);
  c.contact = contact;
  const hunt = pounceControls(input, c, spray);
  const button = document.getElementById('hug');
  const pounce = document.getElementById('pounce');
  return {
    ...hunt,
    reviews: {
      hug: {
        name: 'Sarılma',
        frames: hugFrames,
        draw: (state) => drawHug(winter, spray, c.stockings, contact, state),
      },
      ...hunt.reviews,
    },
    release() {
      hunt.release();
      contact();
    },
    label: hunt.label + ' Kartopuna sarılması için H.',
    get prompt() {
      if (c.reduced) return hunt.prompt;
      return matchMedia('(pointer: coarse)').matches ? 'Sarıl düğmesine dokun.' : 'Sarılması için H’ye bas.';
    },
    bind(command) {
      button.onclick = () => command(() => c.hug());
      return { ...hunt.bind(command), h: button };
    },
    sync() {
      hunt.sync();
      button.disabled = !c.ballReady || c.reduced;
      button.dataset.playing = String(c.hugging);
      if (c.hugging) pounce.dataset.playing = 'false';
    },
  };
}
