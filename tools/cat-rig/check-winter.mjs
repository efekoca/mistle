import { withCanvas, out } from './runtime.mjs';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import assert from 'node:assert/strict';
import { clips } from './clips.js';
import { coats } from './coats.js';

await withCanvas(async (page) => {
  const requests = [];
  page.on('request', (r) => {
    if (/^https?:/.test(r.url())) requests.push(r.url());
  });
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto(pathToFileURL(join(out, 'Mistle-Kis.html')).href);
  const slider = page.locator('#frame');
  const settle = () =>
    page.evaluate(() => new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(ok))));
  const frame = async (n) => {
    await slider.evaluate((el, f) => {
      el.value = f;
      el.dispatchEvent(new Event('input'));
    }, n);
    await settle();
    assert.equal(await slider.inputValue(), String(n));
  };
  const check = async (label) => {
    await settle();
    const result = await page.evaluate(() => {
      const inside = (el) => {
        const b = el.getBoundingClientRect();
        return b.left >= 0 && b.top >= 0 && b.right <= innerWidth + 0.1 && b.bottom <= innerHeight + 0.1;
      };
      const visible = [...document.querySelectorAll('button,input')];
      const at = (el) => el.getBoundingClientRect();
      const overlap = (a, b) =>
        at(a).right > at(b).left + 0.1 &&
        at(a).bottom > at(b).top + 0.1 &&
        at(a).top < at(b).bottom - 0.1 &&
        at(a).left < at(b).right - 0.1;
      return {
        fit:
          document.documentElement.scrollWidth <= innerWidth &&
          document.documentElement.scrollHeight <= innerHeight &&
          visible.every(inside),
        overlap: visible.some((x, i) => visible.slice(i + 1).some((y) => overlap(x, y))),
      };
    });
    assert.deepEqual(result, { fit: true, overlap: false }, label);
    if (process.env.SHOTS) await page.screenshot({ path: join(process.env.SHOTS, label + '.png') });
  };
  await page.waitForSelector('#status', { state: 'hidden' });
  await page.waitForSelector('[data-coat="white"]:enabled');
  assert.equal(await page.locator('#toggle').getAttribute('aria-pressed'), 'false');
  assert.equal(await page.locator('#snow').getAttribute('aria-pressed'), 'false');
  await page.click('#snow');
  await check('rest');
  for (const [id, t] of [
    ['rest', 226],
    ['walk', 155],
    ['play', 225],
  ]) {
    await page.click('[data-clip="' + id + '"]');
    assert.equal(await slider.getAttribute('max'), String(clips[id].frames - 1));
    await frame(t);
    const phase = clips[id].phases.filter(([k]) => k <= t).at(-1)[1];
    assert.equal(await page.textContent('#phase'), phase);
    const looks = new Set();
    for (const key of Object.keys(coats)) {
      await page.click('[data-coat="' + key + '"]');
      await settle();
      assert.equal(await page.textContent('#coat'), coats[key].name);
      assert.equal(await slider.inputValue(), String(t));
      const image = await page.evaluate(() =>
        document.querySelector('canvas').toDataURL('image/jpeg', 0.65),
      );
      assert(image.length > 30000);
      looks.add(image);
      if (id !== 'rest' || key === 'ginger') await check(id + '-' + key);
    }
    assert.equal(looks.size, 4);
    await frame(0);
    await page.keyboard.press('ArrowLeft');
    await page.waitForFunction(
      (n) => Number(document.querySelector('#frame').value) === n,
      clips[id].frames - 1,
    );
    await page.keyboard.press('ArrowRight');
    await page.waitForFunction(() => document.querySelector('#frame').value === '0');
  }
  await page.click('[data-coat="ginger"]');
  await frame(365);
  await page.click('#rig');
  await check('skeleton');
  await page.click('#rig');
  await page.click('#day');
  await check('day');
  await page.mouse.move(510, 381);
  await page.mouse.down();
  await page.mouse.move(780, 379, { steps: 4 });
  await page.mouse.up();
  await check('orbit');
  await page.dblclick('canvas');
  await page.click('#day');
  await page.click('#wide');
  await check('desktop');
  await page.click('#wide');
  await page.click('#rate');
  assert.equal(await page.textContent('#rate'), '0,5×');
  await page.click('#toggle');
  await page.waitForFunction(() => Number(document.querySelector('#frame').value) > 368);
  await page.click('#toggle');
  assert.equal(await page.locator('#toggle').getAttribute('aria-pressed'), 'false');
  await page.click('[data-clip="walk"]');
  await frame(244);
  for (const [width, height] of [
    [690, 768],
    [746, 390],
    [516, 330],
    [390, 844],
    [320, 568],
  ]) {
    await page.setViewportSize({ width, height });
    await check('walk-' + width);
  }
  await page.click('[data-clip="play"]');
  await frame(222);
  await check('hug-phone');
  assert.deepEqual(requests, []);
  console.log('12 clip/coat combinations, controls, 6 viewport sizes, no external requests');
});
