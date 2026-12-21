import { writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { withCanvas, out } from './runtime.mjs';
import { encoder } from './encode.mjs';
import { clips } from './clips.js';
import { backgrounds } from './landscape.mjs';

const shots = {
  play: ['Kartopu', [0, 105, 140, 170, 225, 315, 337, 355, 362, 371, 400, 483]],
  walk: ['Yuruyus', [0, 66, 115, 155, 213, 245, 310, 373, 416, 456, 520, 555]],
  family: ['Dort-Renk', [0, 94, 165, 250, 365, 457]],
};
const stills = process.argv.includes('--stills');
const names = process.argv.slice(2).filter((arg) => arg !== '--stills');
const photos = await backgrounds();
for (const id of names.length ? names : Object.keys(shots)) {
  const [name, indices] = shots[id];
  const total = clips[id === 'family' ? 'rest' : id].frames;
  await withCanvas(async (page, load) => {
    await load("import {prepare} from './winter-film.js';window.prepare=prepare");
    await page.evaluate(
      async (opts) => {
        window.frame = await window.prepare(...opts);
      },
      [id, photos],
    );
    const video = stills ? null : encoder(name);
    try {
      for (const f of stills ? indices : Array.from({ length: total }, (_, f) => f)) {
        const data = await page.evaluate(([f, save]) => window.frame(f, save), [f, stills]);
        if (stills)
          await writeFile(
            join(out, id + '-' + String(f).padStart(4, '0') + '.png'),
            Buffer.from(data, 'base64'),
          );
        else await video.send(data);
        if (f % 120 === 0) console.log(name, f, total);
      }
      await video?.finish();
    } catch (e) {
      video?.abort();
      throw e;
    }
  });
}
