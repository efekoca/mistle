import assert from 'node:assert/strict';

export const sizes = [
  [1600, 900],
  [1461, 900],
  [1440, 820],
  [1280, 800],
  [1181, 704],
  [1180, 768],
  [1081, 700],
  [950, 560],
  [845, 620],
  [832, 540],
  [720, 519],
  [691, 530],
  [685, 644],
  [541, 655],
  [510, 310],
  [552, 330],
  [621, 379],
  [690, 371],
  [750, 355],
  [320, 568],
  [360, 609],
  [390, 844],
  [505, 696],
  [430, 823],
  [980, 450],
  [1200, 499],
];

export async function checkLayout(page) {
  const { width, height } = page.viewportSize();
  const issues = await page.evaluate(() => {
    const list = [...document.querySelectorAll('button,input,#hint,#brand,#coat')].filter(
      (e) => e.offsetWidth > 1,
    );
    const issues = [];
    const id = (e) => e.id || e.dataset.clip || e.dataset.coat;
    if (
      document.documentElement.scrollWidth > innerWidth ||
      document.documentElement.scrollHeight > innerHeight
    )
      issues.push('overflow');
    for (const [i, e] of list.entries()) {
      const a = e.getBoundingClientRect();
      if (
        a.left < 0 ||
        a.right > innerWidth + 0.1 ||
        a.bottom > innerHeight + 0.1 ||
        a.top < 0 ||
        e.scrollWidth > e.offsetWidth + 1
      )
        issues.push(id(e));
      for (const o of list.slice(i + 1)) {
        const b = o.getBoundingClientRect();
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
  assert.deepEqual(issues, [], width + '×' + height + ' ' + JSON.stringify(issues));
}
