import assert from 'node:assert/strict';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { out, withCanvas } from './runtime.mjs';
import { checkLayout, sizes } from './tests/layout.mjs';
import { playFrames, snowball } from './play.js';

const screens = [
  ...sizes,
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
    const mode = (id) => page.locator('#interaction[data-mode="' + id + '"]').waitFor({ timeout: 13000 });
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
    await page.goto(pathToFileURL(join(out, 'Mistle-Pusu.html')).href);
    await mode('awake');
    assert.equal(await page.title(), 'Mistle · Pusu');
    await key('a');
    assert.equal(await el('auto').getAttribute('aria-pressed'), 'false');
    await shot('garden');
    await key('p');
    await mode('pounce');
    for (const id of ['lift', 'pet', 'catch', 'shake', 'roam', 'yawn', 'stretch', 'pounce', 'roll', 'sleep'])
      assert(await el(id).isDisabled(), id);
    assert.equal(await el('pounce').getAttribute('data-playing'), 'true');
    await page.waitForFunction(() => document.getElementById('hint').textContent === 'Hazırlık');
    await shot('crouch');
    await page.waitForFunction(() => document.getElementById('hint').textContent === 'Sarılma');
    await shot('hug');
    await mode('awake');
    assert.equal(await el('pounce').getAttribute('data-playing'), 'false');
    await key('t');
    await mode('toss');
    await tab('play');
    await tab('live');
    await mode('awake');
    await paint();
    // At 1280×800 the home ball is projected at (1002, 572). Move it
    // slowly along the snow, with a fresh velocity sample at release.
    await page.mouse.move(1002, 572);
    await page.mouse.down();
    await mode('held');
    await page.waitForTimeout(125);
    await page.mouse.move(986, 571);
    await page.mouse.up();
    await mode('pounce');
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await mode('toss');
    await mode('awake');
    assert(await el('auto').isDisabled());
    assert.equal((await el('pounce').textContent()).trim(), 'İt');
    await key('b');
    await mode('carry');
    assert(await el('pounce').isDisabled());
    await key('b');
    await mode('awake');
    await layouts();
    await size(390, 844);
    await el('pounce').tap();
    await mode('toss');
    await shot('gentle');
    await tab('pounce');
    assert(await el('pounce').isHidden());
    assert.equal(await el('frame').getAttribute('max'), String(playFrames - 1));
    await seek(123);
    assert.equal(await el('phase').textContent(), 'Atılış');
    await shot('phone');
    await layouts();
    await size(1280, 800);
    await key('ArrowRight');
    await paint();
    assert.equal(await el('frame').inputValue(), '124');
    await key('ArrowLeft');
    await paint();
    assert.equal(await el('frame').inputValue(), '123');
    await shot('bound');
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
      [snowball.hitAt, 'Vuruş'],
      [391, 'Sekiş'],
    ]) {
      await seek(frame);
      assert.equal(await el('phase').textContent(), name);
      await shot('frame-' + frame);
    }
    await key('Home');
    await paint();
    assert.equal(await el('phase').textContent(), 'Takip');
    const start = await pixels();
    await seek(123);
    const peak = await pixels();
    assert(start !== peak);
    await seek(0);
    assert(start === (await pixels()), 'reverse seek');
    for (const id of ['yawn', 'carry', 'rest', 'flurry', 'play', 'walk']) {
      await tab(id);
      const clean = await pixels();
      await tab('pounce');
      await seek(123);
      assert(peak === (await pixels()), 'peak after ' + id);
      await tab(id);
      assert(clean === (await pixels()), 'residue on ' + id);
    }
    await tab('live');
    await mode('awake');
    await page.emulateMedia({ reducedMotion: 'no-preference' });
    await paint();
    await el('pounce').tap();
    await mode('pounce');
    await tab('pounce');
    await tab('live');
    await key('e');
    await mode('yawn');
    assert.deepEqual(network, []);
    console.log({
      layouts: screens.length,
      coats: 4,
      keyboard: true,
      slowRoll: true,
      touch: true,
      offline: true,
      tabReset: true,
    });
  },
  { hasTouch: true, deviceScaleFactor: 2 },
);
