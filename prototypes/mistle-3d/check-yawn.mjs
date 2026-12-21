import assert from 'node:assert/strict';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { out, withCanvas } from './runtime.mjs';
import { checkLayout, sizes } from './tests/layout.mjs';
import { yawnAt, yawnFilmFrames } from './yawn-film.js';
import { yawnFrames } from './yawn-pose.js';

const screens = [
  ...sizes,
  [351, 685],
  [442, 730],
  [533, 308],
  [535, 347],
  [636, 371],
  [765, 640],
  [910, 621],
  [1051, 640],
  [1151, 665],
  [1400, 860],
];
await withCanvas(
  async (page) => {
    const online = [];
    page.on('request', (req) => {
      if (/^https?:/.test(req.url())) online.push(req.url());
    });
    const el = (id) => page.locator('#' + id);
    const tab = (id) => page.locator('[data-clip="' + id + '"]').click();
    const mode = (id) => page.locator('#interaction[data-mode="' + id + '"]').waitFor({ timeout: 10000 });
    const paint = () =>
      page.evaluate(() => new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(ok))));
    const key = (k) => page.keyboard.press(k);
    const shot = async (name) => {
      await paint();
      if (process.env.SHOTS) await page.screenshot({ path: join(process.env.SHOTS, name + '.png') });
    };
    const pixels = async () => {
      await paint();
      return el('screen').evaluate((canvas) => canvas.toDataURL());
    };
    const size = async (width, height) => {
      await page.setViewportSize({ width, height });
      await paint();
    };
    const seek = async (f) => {
      await el('frame').evaluate((e, f) => {
        e.value = f;
        e.dispatchEvent(new Event('input'));
      }, f);
      await paint();
    };
    const layouts = async () => {
      for (const [width, height] of screens) {
        await size(width, height);
        await checkLayout(page);
      }
    };
    await size(1280, 800);
    await page.goto(pathToFileURL(join(out, 'Mistle-Uyanis.html')).href);
    await mode('awake');
    assert.equal(await page.title(), 'Mistle · Uyanış');
    assert.equal(await el('auto').getAttribute('aria-pressed'), 'true');
    await mode('yawn');
    assert.equal(await el('yawn').getAttribute('data-playing'), 'true');
    for (const id of ['lift', 'pet', 'catch', 'shake', 'roam', 'yawn', 'stretch', 'roll', 'sleep'])
      assert(await el(id).isDisabled(), id);
    await page.waitForFunction(() => document.getElementById('hint').textContent === 'Esniyor…');
    await page.waitForTimeout(520);
    await shot('auto');
    await mode('stretch');
    await tab('rest');
    await tab('live');
    await mode('awake');
    await key('a');
    await key('e');
    await mode('yawn');
    await key('b');
    await mode('yawn');
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await mode('awake');
    assert(await el('auto').isDisabled());
    assert(await el('yawn').isEnabled());
    await shot('seated');
    await key('b');
    await mode('carry');
    assert(await el('yawn').isDisabled());
    await key('b');
    await mode('awake');
    await layouts();
    await size(390, 844);
    await el('yawn').tap();
    await mode('yawn');
    await page.waitForTimeout(960);
    await shot('phone');
    await tab('yawn');
    assert(await el('yawn').isHidden());
    assert.equal(await el('frame').getAttribute('max'), String(yawnFilmFrames - 1));
    await seek(yawnAt + 55);
    assert.equal(await el('phase').textContent(), 'Esneme');
    await shot('phone-review');
    await layouts();
    await size(1280, 800);
    await key('ArrowRight');
    await paint();
    assert.equal(await el('frame').inputValue(), String(yawnAt + 56));
    await key('ArrowLeft');
    await paint();
    assert.equal(await el('frame').inputValue(), String(yawnAt + 55));
    await shot('review');
    await el('day').click();
    for (const id of ['grey', 'black', 'white', 'ginger']) {
      await page.locator('[data-coat="' + id + '"]').click();
      await shot(id);
    }
    await page.mouse.move(615, 418);
    await page.mouse.down();
    await page.mouse.move(845, 418, { steps: 6 });
    await page.mouse.up();
    await shot('profile');
    await page.mouse.dblclick(658, 409);
    await el('wide').click();
    await shot('desktop');
    await el('wide').click();
    await seek(yawnAt + yawnFrames);
    assert.equal(await el('phase').textContent(), 'Gerinme');
    await key('Home');
    await paint();
    assert.equal(await el('phase').textContent(), 'Uyku');
    // Compare canvas pixels rather than the phase label. Leaving the pose
    // at full aperture must also release its tongue, lids and jaw targets.
    const start = await pixels();
    await seek(yawnAt + 55);
    const peak = await pixels();
    assert(start !== peak);
    await seek(0);
    assert(start === (await pixels()), 'sleep after reverse seek');
    for (const id of ['rest', 'carry', 'flurry', 'play', 'walk']) {
      await tab(id);
      const before = await pixels();
      await tab('yawn');
      await seek(yawnAt + 55);
      assert(peak === (await pixels()), 'peak after ' + id);
      await tab(id);
      assert(before === (await pixels()), 'residue on ' + id);
    }
    await tab('live');
    await mode('awake');
    await el('yawn').click();
    await mode('yawn');
    await mode('awake');
    assert.equal(await el('yawn').getAttribute('data-playing'), 'false');
    await key('r');
    await mode('stretch');
    assert.deepEqual(online, []);
    console.log({
      layouts: screens.length,
      coats: 4,
      offline: true,
      auto: true,
      touch: true,
      keyboard: true,
      tabReset: true,
    });
  },
  { hasTouch: true, deviceScaleFactor: 2 },
);
