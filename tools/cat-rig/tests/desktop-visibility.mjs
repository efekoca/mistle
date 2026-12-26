import assert from 'node:assert/strict';
import { withCanvas } from '../runtime.mjs';

// Measure what the desktop camera can see, including skinned surfaces
// and depth ordering. An unbroken skeleton can still lose a whole paw.
await withCanvas(async (page, load) => {
  await load(`
    import { MeshBasicMaterial } from 'three';
    import { createStage } from './scene.js';
    import { captureStage, height, tracks, width } from './desktop.js';
    import { fallEntry, fallTracks } from './desktop-fall.js';
    const stage = createStage(document.querySelector('canvas'), 'black');
    const frame = captureStage(stage);
    stage.renderer.shadowMap.enabled = false;
    stage.scene.remove(stage.shade);
    frame('loaf', 0); // install the folded pelt before overriding the paint
    const mark = new MeshBasicMaterial({ color: 0xff0000 });
    const other = new MeshBasicMaterial({ color: 0x000000 });
    function paint(target) {
      let changed = false;
      stage.cat.root.traverse(o => {
        const m = o.isMesh && (o.name === target ? mark : other);
        if (m && o.material !== m) { o.material = m; changed = true; }
      });
      return changed;
    }
    paint('RearBootR');
    const plume = stage.cat.root.getObjectByName('Plume');
    function area(track, i, tail) {
      plume.visible = tail;
      const bytes = atob(frame(track, i)[0]);
      let sum = 0;
      for (let k = 0; k < bytes.length; k += 4) sum += bytes.charCodeAt(k);
      return sum / 255;
    }
    window.measure = track => Array.from({ length: tracks[track] },
      (_, i) => [area(track, i, true), area(track, i, false)]);
    // The thigh in every pose from which a cat lying down can fall, and as the fall begins.
    window.measureFalls = () => {
      paint('ThighR');
      return Array.from({ length: fallTracks.reachRest / 15 }, (_, row) => {
        const { id, phase } = fallEntry('reachRest', 15 * row);
        return [area(id, Math.round(phase * (tracks[id] - 1)), false), area('reachRest', 15 * row, false)];
      });
    };
    window.measureContinuity = (track, target, scale = 5) => {
      if (!stage.cat.root.getObjectByName(target)) throw Error('Missing mesh: ' + target);
      const w = width * scale, h = height * scale;
      const gl = stage.renderer.getContext();
      const px = new Uint8Array(w * h * 4), queue = new Int32Array(w * h);
      plume.visible = true;
      stage.size(w, h);
      paint(target);
      try {
        return Array.from({ length: tracks[track] }, (_, i) => {
          frame(track, i);
          if (paint(target)) stage.renderer.render(stage.scene, stage.camera);
          gl.readPixels(0, 0, w, h, gl.RGBA, gl.UNSIGNED_BYTE, px);
          let main = 0, detached = 0;
          for (let k = 0; k < w * h; k++) {
            if (px[k * 4] < 128) continue;
            px[k * 4] = 0;
            queue[0] = k;
            let count = 1;
            for (let head = 0; head < count; head++) {
              const p = queue[head], x = p % w, y = (p - x) / w;
              for (let ny = Math.max(0, y - 1); ny <= Math.min(h - 1, y + 1); ny++)
                for (let nx = Math.max(0, x - 1); nx <= Math.min(w - 1, x + 1); nx++) {
                  const j = ny * w + nx;
                  if (px[j * 4] >= 128) { px[j * 4] = 0; queue[count++] = j; }
                }
            }
            if (count > main) { detached = main; main = count; }
            else if (count > detached) detached = count;
          }
          return [main, detached];
        });
      } finally {
        stage.size(width, height);
      }
    };
  `);
  const area = [];
  for (const track of ['loaf', 'curl', 'sleep', 'dream', 'wake']) {
    const samples = await page.evaluate(id => window.measure(id), track);
    for (const [i, [visible, exposed]] of samples.entries()) {
      const label = track + '/' + i;
      const seated = area[0]?.[0] ?? visible;
      // The forepaw crosses part of the toes. The tail can then cover
      // almost all of them, but the belly must never swallow the pad.
      assert(exposed > 0.5 * seated, label + ' hind paw buried in body: ' + exposed);
      assert(visible > 0.03 * seated, label + ' hind paw disappeared behind the tail');
      const prev = area.at(-1);
      if (prev) {
        assert(Math.abs(visible - prev[0]) < 0.16 * seated, label + ' abrupt occlusion');
        assert(Math.abs(exposed - prev[1]) < 0.16 * seated, label + ' abrupt paw movement');
      }
      area.push([visible, exposed]);
    }
  }
  const min = k => Math.min(...area.map(pair => pair[k]));
  assert(min(0) < 0.25 * area[0][0], 'tail never swept in front of the toes');
  console.log('Hind paw visibility', {
    frames: area.length,
    seated: area[0][0],
    underTail: min(0),
    withoutTail: min(1),
  });

  // The lying coat hides the thigh. It must not cut through the stripes as soon as the ground is gone.
  const falls = await page.evaluate(() => window.measureFalls());
  const seatedThigh = falls[0][0];
  for (const [row, [lying, falling]] of falls.entries())
    assert(Math.abs(falling - lying) < 0.05 * seatedThigh, `reachRest row ${row} thigh: ${lying} to ${falling}`);
  console.log('Thigh in a fall', { poses: falls.length, seated: seatedThigh });

  // Raising the foreground foreleg must not fold SleeveR through the chest
  // so its upper shoulder breaks off as a separate visible island on screen.
  const wash = await page.evaluate(() => window.measureContinuity('wash', 'SleeveR'));
  const seatedSleeve = wash[0][0];
  let minVisible = Infinity, maxDetached = 0;
  const detached = [];
  for (const [i, [main, island]] of wash.entries()) {
    assert(main > 0.25 * seatedSleeve, `wash/${i} foreground sleeve hidden: ${main}`);
    if (main < minVisible) minVisible = main;
    if (island > maxDetached) maxDetached = island;
    if (island > 5) detached.push(`f${i}=${island}px`);
  }
  assert.equal(detached.length, 0, 'SleeveR detached during wash (5x mask): ' + detached.join(', '));
  console.log('Wash sleeve continuity', { frames: wash.length, seated: seatedSleeve, minVisible, maxDetached });
});
