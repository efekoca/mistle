import { carryPlayer } from './carry-player.js';
import { drawMorning, yawnFilmFrames } from './yawn-film.js';
import { Dawn } from './yawn.js';

export function yawnPlayer(input) {
  return carryPlayer(input, yawnControls(input, new Dawn(input.winter.stage.cat, input.limited)));
}

export function yawnControls(input, c) {
  const button = document.getElementById('yawn');
  return {
    companion: c,
    reviews: {
      yawn: {
        name: 'Uyanış',
        frames: yawnFilmFrames,
        draw: (state) => drawMorning(input.winter, c.jaw, state),
      },
    },
    release: () => c.jaw(),
    label: ' Esnemesi için E, gerinmesi için R.',
    get prompt() {
      if (c.next !== 'yawn') return 'Gövdesinden tutup taşı.';
      return matchMedia('(pointer: coarse)').matches ? 'Biraz uykusu var.' : 'Esnemesi için E’ye bas.';
    },
    bind(command) {
      button.onclick = () => command(() => c.yawn());
      return { e: button };
    },
    sync() {
      button.disabled = !c.ballReady;
      button.dataset.playing = String(c.mode === 'yawn');
    },
  };
}
