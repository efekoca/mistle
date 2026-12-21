import assert from 'node:assert/strict';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { out, withCanvas } from './runtime.mjs';
import { checkLayout, sizes } from './tests/layout.mjs';
import { curlFrames } from './curl-pose.js';

const screens = [
  ...sizes,
  [1100, 620],
  [1101, 620],
  [690, 510],
  [691, 510],
  [320, 610],
  [480, 320],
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
    await page.goto(pathToFileURL(join(out, 'Mistle-Yumak.html')).href);
    await mode('awake');
    assert.equal(await page.title(), 'Mistle · Yumak');
    await key('a');
    assert.equal(await el('auto').getAttribute('aria-pressed'), 'false');
    await shot('garden');
    assert.equal(await page.locator('nav [data-clip]').count(), 10);
    const button = el('curl');
    const label = () => button.locator('span').textContent();
    assert.equal(await label(), 'Kıvrıl');
    await key('m');
    await mode('nest');
    for (const id of [
      'lift',
      'curl',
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
    await mode('curled');
    assert.equal(await label(), 'Uyan');
    assert(await button.isEnabled());
    assert(await el('pet').isEnabled());
    assert(await el('sleep').isDisabled());
    await shot('sleeping');
    await key('s');
    await page.waitForFunction(() => document.getElementById('hint').textContent.includes('nefes'));
    await key('m');
    await mode('uncurl');
    await mode('awake');
    assert.equal(await label(), 'Kıvrıl');
    await key('h');
    await mode('pounce');
    assert.equal(await el('hug').getAttribute('data-playing'), 'true');
    assert(await button.isDisabled());
    await tab('curl');
    await tab('live');
    await mode('awake');
    await layouts();
    await size(390, 844);
    await shot('phone');
    await button.tap();
    await mode('nest');
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await mode('curled');
    await checkLayout(page);
    await shot('phone-asleep');
    await button.tap();
    await mode('uncurl');
    await mode('awake');
    await key('u');
    await mode('down');
    await tab('curl');
    assert(await button.isHidden());
    assert.equal(await el('frame').getAttribute('max'), String(curlFrames - 1));
    const peak = 340;
    await seek(peak);
    assert.equal(await el('phase').textContent(), 'Derin uyku');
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
      [60, 'Patileri toplama'],
      [132, 'Dinlenme'],
      [221, 'Kıvrılma'],
      [399, 'Rüya'],
      [566, 'Derin uyku'],
      [641, 'Uyanış'],
      [731, 'Doğrulma'],
      [839, 'Oturuş'],
    ]) {
      await seek(frame);
      assert.equal(await el('phase').textContent(), name);
      await shot('frame-' + frame);
    }
    await key('Home');
    await paint();
    assert.equal(await el('phase').textContent(), 'Oturuş');
    const start = await pixels();
    await seek(peak);
    const turn = await pixels();
    assert(start !== turn);
    await seek(0);
    assert(start === (await pixels()), 'reverse seek');
    for (const id of ['hug', 'pounce', 'yawn', 'carry', 'rest', 'flurry', 'play', 'walk']) {
      await tab(id);
      const clean = await pixels();
      await tab('curl');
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
    await tab('curl');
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
