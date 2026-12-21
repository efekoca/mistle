import assert from 'node:assert/strict';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { withCanvas, out } from './runtime.mjs';
import { checkLayout, sizes } from './tests/layout.mjs';
import { carryView } from './carry-player.js';
import { rad } from './shape.js';

await withCanvas(
  async (page) => {
    const online = [];
    page.on('request', (r) => {
      if (/^https?:/.test(r.url())) online.push(r.url());
    });
    const el = (id) => page.locator('#' + id);
    const mode = (name) => page.locator('#interaction[data-mode="' + name + '"]').waitFor({ timeout: 14000 });
    const frame = async () =>
      page.evaluate(() => new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(ok))));
    const key = (k) => page.keyboard.press(k);
    const click = (id) => el(id).click({ timeout: 5000 });
    const tab = (name) => page.locator('[data-clip="' + name + '"]').click();
    const shot = async (name) => {
      await frame();
      if (process.env.SHOTS) await page.screenshot({ path: join(process.env.SHOTS, name + '.png') });
    };
    const size = async (width, height) => {
      await page.setViewportSize({ width, height });
      await frame();
    };
    // Project a particular point on the seated cat using only the layout
    // and public canvas size. No test state is exposed by the player.
    const point = async (x = 0, y = 0.67, z = -0.39, wide = false) => {
      const { width: w, height: h } = await el('screen').boundingBox();
      const { camera, base, ch } = carryView(0, { joint: {} }, 'play', w, h, wide, 1, -63);
      const s = ch / camera.height,
        ca = Math.cos(camera.az * rad),
        sa = Math.sin(camera.az * rad);
      const e = camera.el * rad;
      x -= camera.x;
      z -= camera.z;
      return [
        Math.round(w / 2 + s * (x * ca - z * sa)),
        Math.round(base + s * ((x * sa + z * ca) * Math.sin(e) - y * Math.cos(e))),
      ];
    };
    await size(1280, 800);
    await page.goto(pathToFileURL(join(out, 'Mistle-Kucak.html')).href);
    await mode('awake');
    await key('a');
    assert.equal(await el('auto').getAttribute('aria-pressed'), 'false');
    await shot('seated');
    const [x, y] = await point();
    const { mouse } = page;
    await mouse.click(x, y);
    await page.waitForFunction(() => document.getElementById('hint').textContent.includes('Keyfi'), null, {
      timeout: 3000,
    });
    await mode('awake');
    const head = await point(-0.085, 1.54, 0.61);
    await mouse.move(...head);
    await mouse.down();
    await mouse.move(head[0] - 51, head[1] + 3, { steps: 5 });
    await mode('awake');
    await mouse.up();
    await mouse.move(x, y);
    await mouse.down();
    await mouse.move(x - 3, y);
    await mode('awake');
    await mouse.move(x - 4, y);
    await mode('carry');
    await mouse.move(x - 164, y - 169, { steps: 21 });
    await page.waitForTimeout(520);
    await shot('lifted');
    assert.equal(await el('lift').innerText(), 'Bırak');
    for (const id of ['catch', 'shake', 'roll', 'roam', 'sleep', 'pet', 'stretch'])
      assert(await el(id).isDisabled(), id);
    await mouse.up();
    await mode('land');
    await mode('awake');
    await shot('moved');
    await key('t');
    await mode('toss');
    await tab('rest');
    assert(await el('lift').isHidden());
    await tab('live');
    await mode('awake');
    await key('b');
    await mode('carry');
    await key('ArrowRight');
    await key('ArrowRight');
    await key('ArrowDown');
    await page.waitForTimeout(650);
    await shot('keyboard');
    for (const coat of ['grey', 'black', 'white', 'ginger']) {
      await page.locator('[data-coat="' + coat + '"]').click();
      await mode('carry');
      await shot(coat);
    }
    await key('Escape');
    await mode('land');
    await mode('awake');
    await click('lift');
    await mode('carry');
    await page.waitForTimeout(450);
    await click('lift');
    await mode('land');
    await mode('awake');
    await click('day');
    await key('b');
    await page.waitForTimeout(470);
    await shot('day');
    await tab('carry');
    await key('Home');
    await el('frame').evaluate((e) => {
      e.value = 119;
      e.dispatchEvent(new Event('input'));
    });
    await frame();
    await key('ArrowRight');
    await frame();
    assert.equal(await el('frame').inputValue(), '120');
    await shot('review');
    await mouse.move(610, 475);
    await mouse.down();
    await mouse.move(324, 475, { steps: 8 });
    await mouse.up();
    await shot('side');
    await key('ArrowLeft');
    await frame();
    assert.equal(await el('frame').inputValue(), '119');
    await tab('flurry');
    await tab('live');
    await mode('awake');
    await click('wide');
    await frame();
    const [u, v] = await point(0, 0.67, -0.39, true);
    await mouse.move(u, v);
    await mouse.down();
    await mouse.move(u - 12, v - 40);
    await mode('carry');
    await page.waitForTimeout(620);
    await shot('desktop');
    await size(1230, 780);
    await mode('land');
    await mouse.up();
    await mode('awake');
    await click('wide');
    await click('day');
    await key('b');
    await mode('carry');
    await page.evaluate(() => window.dispatchEvent(new Event('blur')));
    await mode('awake');
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await frame();
    assert(await el('auto').isDisabled());
    await click('lift');
    await mode('carry');
    await page.waitForTimeout(630);
    await shot('calm');
    await key('b');
    await mode('land');
    await page.emulateMedia({ reducedMotion: 'no-preference' });
    await mode('awake');
    for (const [width, height] of sizes) {
      await size(width, height);
      await checkLayout(page);
    }
    await tab('carry');
    await key('Home');
    for (const [width, height] of sizes) {
      await size(width, height);
      await checkLayout(page);
    }
    await size(390, 844);
    await tab('rest');
    await tab('live');
    await frame();
    const [tx, ty] = await point();
    const client = await page.context().newCDPSession(page);
    const touch = (type, dx = 0, dy = 0) =>
      client.send('Input.dispatchTouchEvent', {
        type,
        touchPoints: type === 'touchCancel' || type === 'touchEnd' ? [] : [{ x: tx + dx, y: ty + dy }],
      });
    await touch('touchStart');
    await touch('touchMove', -23, -54);
    await mode('carry');
    await page.waitForTimeout(550);
    await shot('touch');
    await touch('touchCancel');
    await mode('land');
    await mode('awake');
    await key('k');
    await mode('reach');
    assert(await el('lift').isDisabled());
    await tab('rest');
    await tab('live');
    await mode('awake');
    assert.deepEqual(online, []);
    console.log({ layouts: sizes.length, mouse: true, touch: true, keyboard: true, offline: true });
  },
  { hasTouch: true, deviceScaleFactor: 2 },
);
