import { withCanvas, out } from './runtime.mjs';
import { encoder } from './encode.mjs';
import { backgrounds } from './landscape.mjs';
import { gardenFrames } from './garden-film.js';
import { flurryFrames, stillFrames } from './flurry-film.js';
import { carryFrames, carryStills } from './carry-film.js';
import { yawnFilmFrames, yawnStills } from './yawn-film.js';
import { pounceFilmFrames, pounceStills } from './pounce-film.js';
import { hugStills } from './hug-film.js';
import { hugFrames } from './hug-pose.js';
import { curlStills } from './curl-film.js';
import { curlFrames } from './curl-pose.js';
import { join } from 'node:path';
import { writeFile } from 'node:fs/promises';

const stills = process.argv.includes('--stills');
const movies = {
  curl: ['Yumak', curlFrames, curlStills],
  hug: ['Sarilma', hugFrames, hugStills],
  pounce: ['Pusu', pounceFilmFrames, pounceStills],
  yawn: ['Uyanis', yawnFilmFrames, yawnStills],
  carry: ['Kucak', carryFrames, carryStills],
  flurry: ['Kar-Tanesi', flurryFrames, new Set(stillFrames)],
  garden: [
    'Bahce',
    gardenFrames,
    new Set([
      0,
      128,
      204,
      304,
      390,
      448,
      530,
      614,
      715,
      820,
      853,
      971,
      1100,
      1230,
      1350,
      1540,
      1772,
      1940,
      gardenFrames - 1,
    ]),
  ],
  live: [
    'Birlikte',
    1368,
    new Set([
      8, 34, 90, 144, 211, 251, 294, 324, 374, 428, 535, 549, 571, 681, 813, 930, 1027, 1175, 1277, 1355,
    ]),
  ],
};
const id = Object.keys(movies).find((key) => process.argv.includes('--' + key)) ?? 'live';
const [name, total, shots] = movies[id];
await withCanvas(async (page, load) => {
  const file = id + '-film';
  await load("import {prepare} from './" + file + ".js';window.prepare=prepare");
  await page.evaluate(
    async (urls) => {
      window.draw = await window.prepare(urls);
    },
    await backgrounds(),
  );
  const film = stills ? null : encoder(name);
  try {
    for (let f = 0; f < total; f++) {
      const sample = stills && !shots.has(f) ? null : stills;
      const data = await page.evaluate(([f, mode]) => window.draw(f, mode), [f, sample]);
      if (film) await film.send(data);
      else if (data)
        await writeFile(
          join(out, file.replace('-film', '-') + String(f).padStart(4, '0') + '.png'),
          Buffer.from(data, 'base64'),
        );
      if (f % 240 === 0) console.log(name, f, total);
    }
    await film?.finish();
  } catch (e) {
    film?.abort();
    throw e;
  }
});
