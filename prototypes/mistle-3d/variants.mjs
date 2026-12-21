import { withCanvas, out } from './runtime.mjs';
import { writeFile, mkdir, rename } from 'node:fs/promises';
import { join } from 'node:path';
import { coats } from './coats.js';

const dir = join(out, 'coats');
await mkdir(dir, { recursive: true });
await withCanvas(async (page, load) => {
  await load("import {bake} from './bake.js';window.bake=bake");
  for (const coat of Object.keys(coats)) {
    const bytes = await page.evaluate((id) => window.bake(id, true), coat);
    const path = join(dir, coat + '.glb');
    await writeFile(path + '.tmp', Buffer.from(bytes, 'base64'));
    await rename(path + '.tmp', path);
    console.log(coat, path);
  }
});
