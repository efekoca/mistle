import assert from 'node:assert/strict';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { withCanvas, out } from './runtime.mjs';
import { checkLayout } from './tests/layout.mjs';
import { reachFrames, touchFrame, thawFrame, meltFrame, soakFrame } from './reach.js';
import { shakeFrames } from './shake.js';

const sizes = [
  [1440, 900],
  [1391, 850],
  [1280, 800],
  [1190, 670],
  [1181, 734],
  [1180, 682],
  [1081, 660],
  [1024, 768],
  [920, 625],
  [845, 623],
  [809, 540],
  [748, 620],
  [691, 540],
  [690, 820],
  [665, 394],
  [551, 311],
  [510, 310],
  [320, 568],
  [345, 590],
  [354, 612],
  [390, 844],
  [420, 780],
];

await withCanvas(
  async (page) => {
    const requests = [];
    page.on('request', (r) => {
      if (/^https?:/.test(r.url())) requests.push(r.url());
    });
    const el = (id) => page.locator('#' + id);
    const wait = (selector) => page.locator(selector).waitFor({ timeout: 24000 });
    const mode = (m) => wait('#interaction[data-mode="' + m + '"]');
    const cue = (t) =>
      page.waitForFunction((text) => document.getElementById('hint').textContent.includes(text), t, {
        timeout: 13000,
      });
    const click = (id) => el(id).click();
    const key = (k) => page.keyboard.press(k);
    const coat = (name) => page.locator('[data-coat="' + name + '"]').click();
    const tab = (name) => page.locator('[data-clip="' + name + '"]').click();
    const cut = async (name) => {
      await page.evaluate(() => new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(ok))));
      if (process.env.SHOTS) await page.screenshot({ path: join(process.env.SHOTS, name + '.png') });
    };
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto(pathToFileURL(join(out, 'Mistle-Kar-Tanesi.html')).href);
    await mode('awake');
    await wait('#auto[aria-pressed=true]');
    await mode('reach');
    for (const id of ['roll', 'roam', 'shake', 'catch', 'sleep', 'stretch'])
      assert(await el(id).isDisabled());
    await cue('Yakaladı');
    await cut('first');
    await coat('black');
    await mode('awake');
    await mode('shake');
    await cut('black');
    await mode('awake');
    await key('a');
    await wait('#auto[aria-pressed=false]');
    await click('day');
    await coat('white');
    await page.mouse.click(186, 131);
    await mode('reach');
    await wait('#catch[data-playing=true]');
    await cut('left');
    await cue('Yakaladı');
    await cut('day');
    await tab('walk');
    assert(await el('catch').isHidden());
    await click('toggle');
    await cut('review');
    await tab('live');
    await mode('awake');
    await wait('#auto[aria-pressed=false]');
    await click('snow');
    await key('k');
    await mode('reach');
    await click('wide');
    await click('rig');
    await cut('desktop');
    await tab('rest');
    await tab('live');
    await click('wide');
    await click('rig');
    await click('day');
    await click('snow');
    await coat('grey');
    await key('u');
    await mode('sleep');
    await key('s');
    await cue('Derin');
    await key('d');
    await key('k');
    await mode('sleep');
    await cut('grey');
    await key('u');
    await mode('awake');
    await key('d');
    await mode('shake');
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await wait('#auto:disabled');
    await wait('#snow[aria-pressed=false]');
    await wait('#shake:disabled');
    await mode('awake');
    await key('d');
    await mode('awake');
    // A complete reverse seek restores the paw, loose grains and light.
    // The review shares its snow layer with the garden but not with Sleep.
    const pixels = () => el('screen').evaluate((e) => e.toDataURL());
    const seek = async (n, phase) => {
      await el('frame').evaluate((e, n) => {
        e.value = n;
        e.dispatchEvent(new Event('input'));
      }, n);
      await cut('frame-' + n);
      assert.equal(await el('phase').textContent(), phase);
    };
    await tab('rest');
    await cut('before');
    const resting = await pixels();
    await tab('flurry');
    await wait('#player');
    await key('ArrowLeft');
    await cut('last');
    assert.equal(await el('frame').inputValue(), String(reachFrames + shakeFrames - 1));
    await key('ArrowRight');
    await cut('start');
    assert.equal(await el('frame').inputValue(), '0');
    await seek(touchFrame, 'Temas');
    const contact = await pixels();
    await seek((thawFrame + meltFrame) / 2, 'Erime');
    const melting = await pixels();
    await seek(meltFrame - 30, 'Erime');
    const lastIce = await pixels();
    await seek(meltFrame, 'Damla');
    const water = await pixels();
    assert(water !== contact && water !== melting);
    assert(lastIce !== water && lastIce !== melting);
    await seek(soakFrame, 'Dönüş');
    await seek(reachFrames + 42, 'Silkinme');
    const shaking = await pixels();
    assert(contact !== shaking);
    await seek(meltFrame, 'Damla');
    assert((await pixels()) === water);
    await seek(meltFrame - 30, 'Erime');
    assert((await pixels()) === lastIce);
    await seek((thawFrame + meltFrame) / 2, 'Erime');
    assert((await pixels()) === melting);
    await seek(touchFrame, 'Temas');
    assert((await pixels()) === contact);
    await page.mouse.move(480, 350);
    await page.mouse.down();
    await page.mouse.move(666, 350, { steps: 3 });
    await page.mouse.up();
    await cut('angle');
    assert((await pixels()) !== contact);
    await page.mouse.dblclick(666, 350);
    await seek(reachFrames + 42, 'Silkinme');
    assert((await pixels()) === shaking);
    await click('rate');
    await click('rate');
    assert.equal(await el('rate').textContent(), '0,25×');
    await tab('rest');
    await cut('after');
    assert((await pixels()) === resting);
    await tab('live');
    await mode('awake');
    for (const [width, height] of sizes) {
      await page.setViewportSize({ width, height });
      await cut('layout-' + width);
      await checkLayout(page);
    }
    await page.setViewportSize({ width: 390, height: 844 });
    await page.touchscreen.tap(92, 224);
    await mode('reach');
    await cut('touch');
    await cue('Yakaladı');
    await cut('portrait');
    await mode('awake');
    await page.touchscreen.tap(192, 456);
    await cue('Keyfi');
    await page.touchscreen.tap(331, 530);
    await mode('toss');
    await tab('play');
    await tab('live');
    await mode('awake');
    await page.emulateMedia({ reducedMotion: 'no-preference' });
    await wait('#auto:enabled');
    await wait('#shake:enabled');
    await click('shake');
    await mode('shake');
    await mode('awake');
    await click('catch');
    await mode('reach');
    assert.deepEqual(requests, []);
  },
  { hasTouch: true },
);
console.log(
  'Offline, catch, shake, reverse seek, orbit, touch, mouse, keyboard, sleep, reduced motion, all coats and ' +
    sizes.length +
    ' layouts',
);
