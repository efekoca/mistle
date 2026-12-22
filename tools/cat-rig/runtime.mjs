import { build } from 'esbuild';
import { chromium } from 'playwright-core';
import { mkdir } from 'node:fs/promises';
import { resolve } from 'node:path';

export const out = resolve(process.env.OUT || 'out');
await mkdir(out, { recursive: true });

export async function bundle(contents) {
  const js = await build({
    stdin: { contents, resolveDir: process.cwd() },
    write: false,
    bundle: true,
    minify: true,
    legalComments: 'inline',
    target: 'es2020',
  });
  return js.outputFiles[0].text;
}

// This is an offline renderer. It never needs a web server or remote assets.
export async function withCanvas(run, contextOptions = {}) {
  const engine = await chromium.launch({
    executablePath: process.env.CHROME || '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
    headless: true,
    args: ['--enable-gpu', '--disable-background-networking', '--disable-extensions'],
  });
  try {
    const page = await engine.newPage(contextOptions);
    const errors = [];
    page.on('console', (e) => {
      if (e.type() === 'error') errors.push(e.text().slice(0, 700));
      else if (!e.text().includes('GPU stall')) console.log(e.text().slice(0, 300));
    });
    page.on('pageerror', (e) => errors.push(e.message.slice(0, 700)));
    await page.route(/^https?:/, (route) => route.abort());
    await page.setContent('<!doctype html><meta charset="utf-8"><canvas></canvas>');
    await run(page, async (code) => page.addScriptTag({ content: await bundle(code) }));
    if (errors.length) throw new Error(errors.join('\n'));
  } finally {
    // Chrome sometimes exits without Playwright noticing.
    let timer;
    await Promise.race([engine.close(), new Promise((done) => (timer = setTimeout(done, 5000)))]);
    clearTimeout(timer);
  }
}
