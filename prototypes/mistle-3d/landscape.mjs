import { readFile } from 'node:fs/promises';
import { join } from 'node:path';

export async function backgrounds() {
  const wallpaper = '../../assets/art/wallpapers/winter/pine-valley';
  const frame = async (id) =>
    'data:image/jpeg;base64,' + (await readFile(join(wallpaper, 'preview-' + id + '.jpg'), 'base64'));
  return { day: await frame('day'), night: await frame('night') };
}
