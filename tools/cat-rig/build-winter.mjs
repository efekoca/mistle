import { readFile, writeFile, rename } from 'node:fs/promises';
import { join } from 'node:path';
import { bundle, out } from './runtime.mjs';
import { backgrounds } from './landscape.mjs';

// Each standalone edition inherits the controls of the preceding one.
// Bundle only the selected controller so older builds stay independent.
const layers = [
  { id: 'garden', title: 'Bahce', label: 'Kış bahçesi', anchor: 'roll' },
  { id: 'flurry', title: 'Kar-Tanesi', label: 'Kar tanesi', anchor: 'roam' },
  { id: 'carry', title: 'Kucak', label: 'Kucak', anchor: 'pet' },
  { id: 'yawn', title: 'Uyanis', label: 'Uyanış', anchor: 'stretch' },
  { id: 'pounce', title: 'Pusu', label: 'Pusu', anchor: 'roll' },
  { id: 'hug', title: 'Sarilma', label: 'Sarılma', anchor: 'roll' },
  { id: 'curl', title: 'Yumak', label: 'Yumak', anchor: 'sleep' },
];
const last = layers.findLastIndex(({ id }) => process.argv.includes('--' + id));
const edition = layers[last];
const live = edition || process.argv.includes('--live');
const player = edition ? edition.id + 'Player' : 'interaction';
const source = edition ? edition.id + '-player' : 'interaction';
const title = edition?.title ?? (live ? 'Oyun' : 'Kis');
const js = await bundle(
  "import {start} from './winter-player.js';" +
    (live ? 'import {' + player + "} from './" + source + ".js';start(" + player + ');' : 'start();'),
);
const worker = await bundle("import './coat-worker.js'");
let template = await readFile('winter.html', 'utf8');
if (live) {
  const styles = await readFile('interaction.css', 'utf8');
  const controls = await readFile('interaction.html', 'utf8');
  template = template
    .replace('Mistle · Kış', 'Mistle · ' + (edition?.label ?? 'Birlikte'))
    .replace('</head>', () => '<style>' + styles + '</style></head>')
    .replace(
      '</nav>',
      '<button id="together" data-clip="live">' + (edition ? 'Bahçe' : 'Birlikte') + '</button></nav>',
    )
    .replace('</footer>', () => controls + '</footer>');
}
for (const { id, anchor } of layers.slice(0, last + 1)) {
  const css = await readFile(id + '.css', 'utf8');
  const controls = await readFile(id + '.html', 'utf8');
  const insert = '<button id="' + anchor + '"';
  template = template
    .replace('</head>', () => '<style>' + css + '</style></head>')
    .replace(insert, () => controls + insert);
}
const license = await readFile('node_modules/three/LICENSE', 'utf8');
const urls = JSON.stringify(await backgrounds());
const safe = (s) => s.replaceAll('</script', '<\\/script');
const html = template
  .replace('<!--THREE-->', () => '<!--' + license + '-->')
  .replace('<!--PHOTOS-->', () => urls)
  .replace('<!--WORKER-->', () => safe(worker))
  .replace('<!--SCRIPT-->', () => safe(js));
const path = join(out, 'Mistle-' + title + '.html');
await writeFile(path + '.tmp', html);
await rename(path + '.tmp', path);
console.log(path, (html.length / 1e6).toFixed(2) + ' MB');
