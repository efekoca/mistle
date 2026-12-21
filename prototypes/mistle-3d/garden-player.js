import { Garden } from './garden.js';
import { gardenScene } from './garden-scene.js';
import { interaction } from './interaction.js';

export function gardenPlayer(input) {
  const c = new Garden(input.winter.stage.cat, input.limited);
  return interaction(input, { companion: c, draw: gardenScene(input.winter, c), ...gardenControls(c) });
}

export function gardenControls(c) {
  const $ = (id) => document.getElementById(id);
  const toggle = $('auto'),
    roam = $('roam'),
    stretch = $('stretch'),
    controls = $('interaction');
  const footer = controls.closest('footer');
  controls.before(toggle);
  let last;
  return {
    bind(command) {
      toggle.onclick = () => command(() => c.toggleAuto());
      roam.onclick = () => command(() => c.walk());
      stretch.onclick = () => command(() => c.stretch());
      return { a: toggle, g: roam, r: stretch };
    },
    select(active) {
      footer.classList.toggle('garden-open', active);
      toggle.hidden = !active;
    },
    sync() {
      const trip = c.trip;
      const state = [
        c.auto,
        c.reduced,
        c.ballReady,
        c.mode,
        trip?.parked,
        trip?.canStop,
        trip?.waiting,
      ].join();
      if (last === state) return;
      last = state;
      toggle.setAttribute('aria-pressed', String(c.auto));
      toggle.disabled = c.reduced;
      toggle.title = c.reduced
        ? 'Hareketi Azalt açık'
        : c.auto
          ? 'Kendiliğinden hareketleri kapat (A)'
          : 'Kendiliğinden hareketleri aç (A)';
      stretch.disabled = !c.ballReady;
      roam.disabled = trip ? !trip.canStop : !c.ballReady;
      const name = trip ? (trip.parked ? 'Devam' : 'Bekle') : 'Gezin';
      roam.querySelector('span').textContent = name;
      roam.classList.toggle('walking', name === 'Bekle');
      roam.title = name + ' (G)';
      controls.dataset.resting = String(!!trip?.waiting);
    },
  };
}
