import { withCanvas, out } from './runtime.mjs';
import { readFile, writeFile, mkdir } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { encoder } from './encode.mjs';
import { frames } from './motion.js';

import { embeddedSequence } from './reference.mjs';
const ref = process.env.REFERENCE;
const embedded = ref ? [] : await embeddedSequence();
if (!ref && !embedded.length) throw new Error('Set REFERENCE to the directory of numbered 2D PNGs.');
const sample = process.argv.includes('--stills');
const stills = [0, 66, 109, 164, 232, 445, 483];
const renders = sample ? stills : Array.from({ length: frames }, (_, i) => i);
const folder = resolve(out, 'stills');
await mkdir(folder, { recursive: true });
await withCanvas(async (page, load) => {
  await load("import {films} from './film.js'; window.frame=films()");
  const hero = sample ? null : encoder('Mistle-3D'),
    pair = sample ? null : encoder('Karsilastirma'),
    detail = sample ? null : encoder('Yakin-Plan');
  const metrics = [];
  try {
    for (const f of renders) {
      const label = String(f).padStart(4, '0');
      const refImage = ref
        ? 'data:image/png;base64,' + (await readFile(join(ref, label + '.png'), 'base64'))
        : embedded[f];
      const data = await page.evaluate(
        (x) => window.frame(...x),
        [f, refImage, stills.includes(f), !sample],
      );
      if (data.subject) {
        await writeFile(join(folder, 'cat-' + label + '.png'), Buffer.from(data.subject, 'base64'));
        await writeFile(join(folder, 'pair-' + label + '.png'), Buffer.from(data.compare, 'base64'));
        if (!f) await writeFile(resolve(out, 'Mistle.png'), Buffer.from(data.poster, 'base64'));
      }
      metrics.push(data.stats);
      const [, l, t, r, b, area] = data.stats;
      if (l < 3 || t < 3 || r > 508 || b > 316 || area < 6000)
        throw new Error('Invalid bounds ' + data.stats);
      if (!sample)
        await Promise.all([hero.send(data.hero), pair.send(data.pair), detail.send(data.detail)]);
      if (f % 60 === 0 || sample) console.log(data.stats.join(' '));
    }
    if (!sample) {
      await Promise.all([hero.finish(), pair.finish(), detail.finish()]);
      await writeFile(
        resolve(out, 'silhouette.csv'),
        'frame,left,top,right,bottom,area,delta\n' + metrics.join('\n') + '\n',
      );
    }
  } catch (e) {
    hero?.abort();
    pair?.abort();
    detail?.abort();
    throw e;
  }
});
