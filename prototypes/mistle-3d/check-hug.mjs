import assert from 'node:assert/strict';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { out, withCanvas } from './runtime.mjs';
import { checkLayout, sizes } from './tests/layout.mjs';
import { embrace, holdAt, hugFrames } from './hug-pose.js';
import { snowball } from './play.js';

const screens = [
  ...sizes,
  [540, 512],
  [540, 510],
  [639, 510],
  [640, 510],
  [750, 510],
  [751, 531],
  [841, 511],
  [1260, 680],
  [1750, 790],
  [1751, 840],
  [341, 615],
  [351, 685],
  [442, 730],
  [509, 630],
  [531, 308],
  [541, 316],
  [620, 330],
  [639, 360],
  [640, 371],
  [765, 640],
  [844, 680],
  [910, 621],
  [1051, 640],
  [1151, 665],
  [1261, 770],
  [1651, 850],
];
await withCanvas(
  async (page) => {
    const network = [];
    page.on('request', (req) => {
      if (/^https?:/.test(req.url())) network.push(req.url());
    });
    const el = (id) => page.locator('#' + id);
    const tab = (id) => page.locator('[data-clip="' + id + '"]').click();
    const mode = (id) => page.locator('#interaction[data-mode="' + id + '"]').waitFor({ timeout: 19500 });
    const paint = () =>
      page.evaluate(() => new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(ok))));
    const key = (k) => page.keyboard.press(k);
    async function size(width, height) {
      await page.setViewportSize({ width, height });
      await paint();
    }
    async function shot(name) {
      await paint();
      if (process.env.SHOTS)
        await page.screenshot({ path: join(process.env.SHOTS, name + '.png'), scale: 'css' });
    }
    async function pixels() {
      await paint();
      return el('screen').evaluate((canvas) => canvas.toDataURL());
    }
    async function seek(f) {
      await el('frame').evaluate((e, f) => {
        e.value = f;
        e.dispatchEvent(new Event('input'));
      }, f);
      await paint();
    }
    async function layouts() {
      for (const dims of screens) {
        await size(...dims);
        await checkLayout(page);
      }
    }
    await size(1280, 800);
    await page.goto(pathToFileURL(join(out, 'Mistle-Sarilma.html')).href);
    await mode('awake');
    assert.equal(await page.title(), 'Mistle · Sarılma');
    await key('a');
    assert.equal(await el('auto').getAttribute('aria-pressed'), 'false');
    await shot('garden');
    await key('h');
    await mode('pounce');
    for (const id of [
      'lift',
      'pet',
      'catch',
      'shake',
      'roam',
      'yawn',
      'stretch',
      'pounce',
      'hug',
      'roll',
      'sleep',
    ])
      assert(await el(id).isDisabled(), id);
    assert.equal(await el('pounce').getAttribute('data-playing'), 'false');
    assert.equal(await el('hug').getAttribute('data-playing'), 'true');
    await page.waitForFunction(() => document.getElementById('hint').textContent === 'Pati oyunu');
    await shot('playing');
    await mode('awake');
    assert.equal(await el('hug').getAttribute('data-playing'), 'false');
    await key('p');
    await mode('pounce');
    assert.equal(await el('pounce').getAttribute('data-playing'), 'true');
    assert.equal(await el('hug').getAttribute('data-playing'), 'false');
    await tab('hug');
    await tab('live');
    await mode('awake');
    await layouts();
    await size(390, 844);
    await shot('phone');
    await el('hug').tap();
    await mode('pounce');
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await mode('toss');
    await mode('awake');
    await key('h');
    assert(await el('hug').isDisabled());
    assert.equal((await el('pounce').textContent()).trim(), 'İt');
    await mode('awake');
    await el('pounce').tap();
    await mode('toss');
    await tab('hug');
    assert(await el('hug').isHidden());
    assert.equal(await el('frame').getAttribute('max'), String(hugFrames - 1));
    const peak = holdAt + 96;
    await seek(peak);
    assert.equal(await el('phase').textContent(), 'Pati oyunu');
    await shot('small');
    await layouts();
    await size(1280, 800);
    await key('ArrowRight');
    await paint();
    assert.equal(await el('frame').inputValue(), String(peak + 1));
    await key('ArrowLeft');
    await paint();
    assert.equal(await el('frame').inputValue(), String(peak));
    await shot('eyes');
    await el('day').click();
    for (const id of ['grey', 'black', 'white', 'ginger']) {
      await page.locator('[data-coat="' + id + '"]').click();
      await shot(id);
    }
    await page.mouse.move(615, 418);
    await page.mouse.down();
    await page.mouse.move(762, 418, { steps: 6 });
    await page.mouse.up();
    await shot('profile');
    await page.mouse.dblclick(654, 401);
    await el('wide').click();
    await shot('desktop');
    await el('wide').click();
    for (const [frame, name] of [
      [snowball.catchAt, 'Yakalama'],
      [223, 'Sarılma'],
      [268, 'Yana yatış'],
      [385, 'Sokulma'],
      [428, 'Doğrulma'],
      [snowball.hitAt + embrace, 'Vuruş'],
      [391 + embrace, 'Sekiş'],
    ]) {
      await seek(frame);
      assert.equal(await el('phase').textContent(), name);
      await shot('frame-' + frame);
    }
    await key('Home');
    await paint();
    assert.equal(await el('phase').textContent(), 'Takip');
    const start = await pixels();
    await seek(peak);
    const turn = await pixels();
    assert(start !== turn);
    await seek(0);
    assert(start === (await pixels()), 'reverse seek');
    for (const id of ['pounce', 'yawn', 'carry', 'rest', 'flurry', 'play', 'walk']) {
      await tab(id);
      const clean = await pixels();
      await tab('hug');
      await seek(peak);
      assert(turn === (await pixels()), 'peak after ' + id);
      await tab(id);
      assert(clean === (await pixels()), 'residue on ' + id);
    }
    await tab('live');
    await mode('awake');
    await page.emulateMedia({ reducedMotion: 'no-preference' });
    await paint();
    await el('hug').tap();
    await mode('pounce');
    await tab('hug');
    await tab('live');
    await key('e');
    await mode('yawn');
    assert.deepEqual(network, []);
    console.log({
      layouts: screens.length,
      coats: 4,
      keyboard: true,
      touch: true,
      offline: true,
      tabReset: true,
    });
  },
  { hasTouch: true, deviceScaleFactor: 2 },
);
