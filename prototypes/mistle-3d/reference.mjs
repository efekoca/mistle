import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { out } from './runtime.mjs';
import { frames } from './motion.js';

// The self-contained player also acts as a portable copy of the alpha
// reference. A clean rebuild needs no access to the original temporary dump.
export async function embeddedSequence() {
  try {
    const page = await readFile(join(out, 'Mistle-3D.html'), 'utf8');
    const match = page.match(/<script id="ref" type="application\/json">([^<]*)<\/script>/);
    const images = match && JSON.parse(match[1]);
    return images?.length === frames ? images : [];
  } catch (e) {
    if (e.code !== 'ENOENT') throw e;
    return [];
  }
}
