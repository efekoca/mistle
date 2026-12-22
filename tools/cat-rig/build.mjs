import { readFile, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { bundle, out, withCanvas } from './runtime.mjs';
import { frames } from './motion.js';

// Keep the 2D sequence optional. The rig never uses image frames as inputs.
import { embeddedSequence } from './reference.mjs';
let images = [];
if (process.env.REFERENCE) {
  await withCanvas(async (page) => {
    for (let start = 0; start < frames; start += 20) {
      const pngs = await Promise.all(
        Array.from({ length: Math.min(20, frames - start) }, (_, i) =>
          readFile(join(process.env.REFERENCE, String(i + start).padStart(4, '0') + '.png'), 'base64'),
        ),
      );
      const urls = await page.evaluate(
        async (pngs) =>
          Promise.all(
            pngs.map(async (encoded) => {
              const im = new Image();
              im.src = 'data:image/png;base64,' + encoded;
              await im.decode();
              const c = document.createElement('canvas');
              c.width = im.width;
              c.height = im.height;
              const ctx = c.getContext('2d');
              ctx.drawImage(im, 0, 0);
              return c.toDataURL('image/webp', 0.98);
            }),
          ),
        pngs,
      );
      images.push(...urls);
    }
  });
} else {
  images = await embeddedSequence();
}
const code = await bundle("import './viewer.js'");
const template = await readFile('viewer.html', 'utf8');
const license = await readFile('node_modules/three/LICENSE', 'utf8');
const result = template
  .replace('<!--THREE-->', () => '<!--' + license + '-->')
  .replace('<!--OLD-->', () => JSON.stringify(images))
  .replace('<!--CODE-->', () => code.replaceAll('</script', '<\\/script'));
await writeFile(join(out, 'Mistle-3D.html'), result);
console.log(
  'Mistle-3D.html, ' + images.length + ' reference frames, ' + (result.length / 1e6).toFixed(2) + ' MB',
);
