import assert from 'node:assert/strict';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { withCanvas, out } from './runtime.mjs';

await withCanvas(
  async (page) => {
    const requests = [];
    page.on('request', (r) => {
      if (/^https?:/.test(r.url())) requests.push(r.url());
    });
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto(pathToFileURL(join(out, 'Mistle-Oyun.html')).href);
    const settle = () =>
      page.evaluate(() => new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(ok))));
    const waitFor = async (mode) =>
      page.locator('#interaction[data-mode="' + mode + '"]').waitFor({ timeout: 18000 });
    const hint = (cue) =>
      page.waitForFunction((c) => document.getElementById('hint').textContent.includes(c), cue, {
        timeout: 4000,
      });
    const cut = async (name) => {
      await settle();
      if (process.env.SHOTS) await page.screenshot({ path: join(process.env.SHOTS, name + '.png') });
    };
    const click = (id) => page.locator('#' + id).click();
    const tab = async (id) => {
      await page.locator('[data-clip="' + id + '"]').click();
      await settle();
    };
    const m = page.mouse;
    await page.waitForSelector('#status', { state: 'hidden' });
    await page.waitForSelector('[data-coat="white"]:enabled');
    await waitFor('awake');
    await cut('opening');
    await m.move(65, 180);
    await cut('left');
    await m.move(650, 304);
    await m.down();
    await m.move(732, 304, { steps: 9 });
    await m.up();
    await hint('Keyfi');
    await cut('pet');
    await m.move(1054, 567);
    await m.down();
    await waitFor('held');
    await m.move(1130, 385, { steps: 4 });
    await cut('lift');
    await m.up();
    await waitFor('drop');
    await waitFor('awake');
    await tab('live');
    await m.move(1054, 567);
    await m.down();
    await m.move(910, 330, { steps: 6 });
    await page.keyboard.press('Escape');
    await m.up();
    await waitFor('drop');
    await waitFor('awake');
    await tab('live');
    await m.move(1054, 567);
    await m.down();
    await waitFor('held');
    await m.move(955, 422, { steps: 5 });
    await m.up();
    await waitFor('toss');
    assert(await page.locator('#roll').isDisabled());
    await page.locator('[data-coat="black"]').click();
    await page.keyboard.press('u');
    await waitFor('toss');
    await waitFor('awake');
    await cut('return');
    await page.keyboard.press('u');
    await waitFor('down');
    await waitFor('sleep');
    await m.click(738, 475);
    await hint('Derin nefes');
    await cut('sleeping');
    assert(await page.locator('#roll').isDisabled());
    await page.keyboard.press('t');
    await waitFor('sleep');
    await click('sleep');
    await waitFor('up');
    await waitFor('awake');
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await page.locator('#snow[aria-pressed="false"]').waitFor({ timeout: 5000 });
    assert.equal(await page.locator('#snow').getAttribute('aria-pressed'), 'false');
    for (const id of ['rest', 'walk', 'play']) {
      await tab(id);
      assert(await page.locator('#player').isVisible());
      assert(await page.locator('#interaction').isHidden());
      await page.keyboard.press('ArrowRight');
      await settle();
      assert.equal(await page.locator('#frame').inputValue(), '1');
      await tab('live');
      assert(await page.locator('#player').isHidden());
      assert.equal(await page.locator('[data-coat="black"]').getAttribute('aria-pressed'), 'true');
      await waitFor('awake');
    }
    await click('wide');
    await settle();
    await m.click(692, 708);
    await waitFor('toss');
    await waitFor('awake');
    await click('wide');
    await click('day');
    await page.locator('[data-coat="white"]').click();
    await click('rig');
    await cut('skeleton');
    await click('rig');
    await click('day');
    const sizes = [
      [1280, 800],
      [1024, 670],
      [845, 510],
      [710, 520],
      [640, 420],
      [510, 310],
      [320, 568],
      [390, 844],
    ];
    for (const [width, height] of sizes) {
      await page.setViewportSize({ width, height });
      await cut('size-' + width);
      const problems = await page.evaluate(() => {
        const list = [...document.querySelectorAll('button,input,#coat,#hint')].filter(
          (e) => e.offsetWidth > 1,
        );
        const issues = [];
        if (
          document.documentElement.scrollWidth > innerWidth ||
          document.documentElement.scrollHeight > innerHeight
        )
          issues.push('overflow');
        const box = (e) => e.getBoundingClientRect();
        const id = (e) => e.id || e.dataset.clip || e.dataset.coat;
        for (const [i, e] of list.entries()) {
          const a = box(e);
          if (a.left < 0 || a.right > innerWidth + 0.1 || a.bottom > innerHeight + 0.1 || a.top < 0)
            issues.push(id(e));
          for (const o of list.slice(i + 1)) {
            const b = box(o);
            if (
              a.left < b.right - 0.1 &&
              a.right > b.left + 0.1 &&
              a.top < b.bottom - 0.1 &&
              a.bottom > b.top + 0.1
            )
              issues.push([id(e), id(o)]);
          }
        }
        return issues;
      });
      assert.deepEqual(problems, [], width + '×' + height + ' ' + JSON.stringify(problems));
    }
    await page.touchscreen.tap(189, 451);
    await hint('Keyfi');
    await page.touchscreen.tap(337, 528);
    await waitFor('toss');
    await tab('live');
    await page.keyboard.press('s');
    await hint('Keyfi');
    await page.keyboard.press('t');
    await waitFor('toss');
    assert.deepEqual(requests, []);
  },
  { hasTouch: true },
);
console.log('Mouse, touch, keyboard, ball returns, sleeping pet, reduced motion, clips, 8 layouts, offline');
