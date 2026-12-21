import { resolve } from 'node:path';
import { writeFile } from 'node:fs/promises';
import { withCanvas, out } from './runtime.mjs';

await withCanvas(async (page, load) => {
  if (process.argv[2] === '--glb') {
    await load("import {bake} from './bake.js'; window.bake=bake");
    const data = await page.evaluate(() => window.bake());
    await writeFile(resolve(out, 'Mistle.glb'), Buffer.from(data, 'base64'));
    return;
  }
  await load(
    "import {createStage} from './scene.js';window.stage=createStage(document.querySelector('canvas'))",
  );
  const w = +(process.env.W || 1152),
    h = +(process.env.H || 720);
  const draws = JSON.parse(process.argv[2] || '[[0],[70],[109],[220],[441],[480]]');
  await page.evaluate(([w, h]) => stage.size(w, h), [w, h]);
  for (const [i, [f, az, el, height, focus, x, z]] of draws.entries()) {
    const data = await page.evaluate(
      (params) => {
        stage.render(params.f, params);
        return stage.renderer.domElement.toDataURL().split(',')[1];
      },
      { f, az, el, height, focus, x, z },
    );
    await writeFile(resolve(out, 'f' + String(i).padStart(4, '0') + '.png'), Buffer.from(data, 'base64'));
  }
});
