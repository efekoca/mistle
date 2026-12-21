import { withCanvas, out } from './runtime.mjs';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import assert from 'node:assert/strict';

await withCanvas(async (page) => {
  const capture = async (label) => {
    await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
    assert(
      await page.evaluate(
        () =>
          document.documentElement.scrollWidth <= innerWidth &&
          document.documentElement.scrollHeight <= innerHeight,
      ),
      label,
    );
    if (process.env.SHOTS) await page.screenshot({ path: join(process.env.SHOTS, label + '.png') });
  };
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto(pathToFileURL(join(out, 'Mistle-3D.html')).href);
  assert(await page.locator('#error').isHidden());
  await capture('default');
  await page.click('[data-angle="-45"]');
  await capture('portrait');
  await page.click('[data-frame="242"]');
  await page.waitForFunction(() => document.getElementById('phase').textContent === 'Uyku');
  await page.click('[data-angle="-90"]');
  await capture('sleep-side');
  await page.click('[data-angle="-130"]');
  assert(await page.locator('#app.close [data-angle="-130"][aria-pressed=true]').isVisible());
  await capture('profile');
  await page.keyboard.press('ArrowLeft');
  await page.waitForFunction(() => document.getElementById('frame').value === '241');
  await page.click('#speed');
  assert.equal(await page.textContent('#speed'), '0,5×');
  if (await page.locator('#compare').isVisible()) {
    await page.click('#compare');
    await page.waitForFunction(() =>
      document
        .getElementById('original')
        .getContext('2d')
        .getImageData(
          0,
          0,
          document.getElementById('original').width,
          document.getElementById('original').height,
        )
        .data.some((v) => v > 200),
    );
    await capture('both');
    await page.setViewportSize({ width: 390, height: 844 });
    await capture('mobile');
    await page.click('#solo');
  }
  await page.click('#play');
  await page.waitForFunction(() => Number(document.getElementById('frame').value) > 245);
  await page.click('#play');
  await page.click('[data-frame="0"]');
  await capture('mobile-solo');
  await page.setViewportSize({ width: 320, height: 640 });
  await page.click('[data-angle="-130"]');
  const tools = await page.locator('#tools').boundingBox();
  assert(tools.x >= 0 && tools.x + tools.width <= 320);
  await capture('mobile-profile');
  await page.click('[data-angle="-63"]');
  await page.setViewportSize({ width: 1030, height: 675 });
  await page.click('#bones');
  await capture('rig');
  const box = await page.locator('#cat').boundingBox();
  await page.mouse.move(box.x + box.width * 0.56, box.y + box.height * 0.5);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width * 0.87, box.y + box.height * 0.76);
  await page.mouse.up();
  assert.equal(await page.locator('#views button[aria-pressed=true]').count(), 0);
  await page.click('#bones');
  await capture('angle');
  await page.setViewportSize({ width: 844, height: 390 });
  await capture('landscape');
  console.log('Viewer OK');
});
