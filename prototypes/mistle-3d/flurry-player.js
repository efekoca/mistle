import { interaction } from './interaction.js';
import { gardenControls } from './garden-player.js';
import { gardenScene } from './garden-scene.js';
import { SnowGarden } from './flurry.js';
import { SnowScene } from './snow-scene.js';
import { snowStudy } from './snow-study.js';
import { v } from './shape.js';

export function flurryPlayer(input, carry) {
  const { winter } = input;
  const c = carry?.companion ?? new SnowGarden(winter.stage.cat, input.limited);
  const snow = new SnowScene(winter.stage);
  const garden = gardenControls(c);
  const flake = document.getElementById('catch');
  const shake = document.getElementById('shake');
  const title = shake.title;
  let last;
  return interaction(input, {
    companion: c,
    reviews: { ...carry?.reviews, flurry: snowStudy(winter, snow) },
    draw: gardenScene(winter, c, undefined, snow, carry?.frameView),
    navigate: carry?.navigate,
    label: carry?.label ?? 'Gökyüzüne dokun, başını okşa veya kartopunu kediye doğru sürükle.',
    prompt(mode, grip) {
      if (carry) return carry.prompt(mode, grip);
      if (mode === 'awake') return 'Kar tanesi için gökyüzüne dokun.';
    },
    bind(command) {
      flake.onclick = () => command(() => c.catchFlake());
      shake.onclick = () => command(() => c.shake());
      return { ...garden.bind(command), ...carry?.bind(command), k: flake, d: shake };
    },
    select(active) {
      garden.select(active);
      if (!active) carry?.release();
      snow.layer.visible = active;
    },
    sky(p, view) {
      if (!c.ballReady) return false;
      // Unproject the touch onto the plane in which the flake first
      // becomes visible. Only clear sky above the ears is interactive.
      const eye = winter.stage.camera;
      const point = v(-0.52, 3.2, 1.88);
      const start = view.project(point);
      const dx = (p.x - start.x) / view.scale,
        dy = (start.y - p.y) / view.scale;
      point.add(v(dx, dy, 0).applyQuaternion(eye.quaternion));
      if (point.y < 2.22) return false;
      // Outside the small desktop viewport, enter through its upper edge.
      if (winter.layout.cw !== input.screen.width && (Math.abs(dx) > 4.4 || point.y > 3.29))
        return c.catchFlake();
      return c.catchFlake(point);
    },
    sync() {
      garden.sync();
      const mode = c.held ? 'held' : c.mode;
      const state = mode + c.reduced;
      if (state === last) return;
      last = state;
      carry?.sync();
      flake.disabled = !c.ballReady;
      shake.disabled = !c.ballReady || c.reduced;
      shake.title = c.reduced ? 'Hareketi Azalt açık' : title;
      flake.dataset.playing = String(mode === 'reach');
      shake.dataset.playing = String(mode === 'shake');
    },
  });
}
