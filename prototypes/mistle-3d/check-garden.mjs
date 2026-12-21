import { checkLayout } from './tests/layout.mjs';
import assert from 'node:assert/strict';
import { withCanvas, out } from './runtime.mjs';
import { pathToFileURL } from 'node:url';
import { join } from 'node:path';
const sizes = [
  [1440, 900],
  [1280, 800],
  [1190, 670],
  [1024, 768],
  [920, 625],
  [809, 540],
  [748, 620],
  [691, 540],
  [665, 394],
  [510, 310],
  [320, 568],
  [390, 844],
];

await withCanvas(
  async (page) => {
    const requests = [];
    page.on('request', (r) => {
      if (/^https?:/.test(r.url())) requests.push(r.url());
    });
    page.on('pageerror', (e) => console.log(e.message));
    const loc = (id) => page.locator('#' + id);
    const wait = (selector) => page.locator(selector).waitFor({ timeout: 26000 });
    const mode = (name) => wait('#interaction[data-mode="' + name + '"]');
    const cue = (text) =>
      page.waitForFunction((t) => document.getElementById('hint').textContent.includes(t), text, {
        timeout: 5000,
      });
    const cut = async (name) => {
      await page.evaluate(
        () => new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(ok))),
      );
      if (process.env.SHOTS) await page.screenshot({ path: join(process.env.SHOTS, name + '.png') });
    };
    const click = (id) => loc(id).click();
    const key = (k) => page.keyboard.press(k);
    const tab = (id) => page.locator('[data-clip="' + id + '"]').click();
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto(pathToFileURL(join(out, 'Mistle-Bahce.html')).href);
    await mode('awake');
    await wait('[data-coat="black"]:enabled');
    await cut('garden');
    await wait('#auto[aria-pressed=true]');
    await mode('stroll');
    await wait('#interaction[data-resting=true]');
    await click('roam');
    assert.equal(await loc('roam').innerText(), 'Devam');
    await tab('live');
    assert.equal(await loc('roam').innerText(), 'Devam');
    await cut('standing');
    await key('s');
    await cue('Keyfi');
    await cut('greeting');
    await page.locator('[data-coat="black"]').click();
    await wait('#interaction[data-resting=true]');
    await key('a');
    await wait('#auto[aria-pressed=false]');
    await key('g');
    await wait('#interaction[data-resting=false]');
    await mode('awake');
    await cut('home');
    await click('sleep');
    await mode('down');
    await key('s');
    await mode('sleep');
    await cue('Derin');
    await cut('snooze');
    await key('u');
    await mode('awake');
    await key('r');
    await mode('stretch');
    await page.locator('[data-coat="grey"]').click();
    await mode('awake');
    await page.mouse.move(1115, 567);
    await page.mouse.down();
    await mode('held');
    await page.mouse.move(1030, 422, { steps: 6 });
    await key('Escape');
    await page.mouse.up();
    await mode('awake');
    await key('t');
    await mode('toss');
    await tab('rest');
    await wait('#player');
    assert(await loc('auto').isHidden());
    await tab('live');
    await mode('awake');
    await wait('#auto[aria-pressed=false]');
    await key('g');
    await mode('stroll');
    await click('wide');
    await click('day');
    await click('rig');
    await cut('desktop');
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await wait('#auto:disabled');
    await wait('#snow[aria-pressed=false]');
    await mode('stroll');
    // Select a new clip and advance it before the next paint.
    await page.evaluate(() => {
      const press = (key) => window.dispatchEvent(new KeyboardEvent('keydown', { key }));
      document.querySelector('[data-clip="play"]').click();
      press('ArrowRight');
      press('ArrowRight');
      press('ArrowLeft');
    });
    await wait('#player');
    await cut('review');
    assert.equal(await loc('frame').inputValue(), '1');
    await tab('live');
    await mode('awake');
    await click('wide');
    await click('day');
    await click('rig');
    await page.locator('[data-coat="white"]').click();
    for (const [width, height] of sizes) {
      await page.setViewportSize({ width, height });
      await cut('size-' + width);
      await checkLayout(page);
    }
    await page.touchscreen.tap(191, 450);
    await cue('Keyfi');
    await page.touchscreen.tap(332, 530);
    await mode('toss');
    assert.deepEqual(requests, []);
  },
  { hasTouch: true },
);
console.log(
  'Autonomy, stop, pet, resume, nap, stretch, play, mobile touch, all coats, 12 layouts, offline',
);
