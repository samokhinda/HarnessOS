const { chromium } = require('playwright');
const path = require('path');

const url = process.argv[2] || 'http://127.0.0.1:18091/';
const viewports = [
  [1024, 700],
  [1280, 800],
  [1440, 900],
  [1920, 1080],
];

(async () => {
  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage();
  const errors = [];
  page.on('pageerror', (error) => errors.push(String(error)));
  let failed = false;
  for (const [width, height] of viewports) {
    await page.setViewportSize({ width, height });
    await page.goto(url, { waitUntil: 'networkidle' });
    await page.waitForTimeout(800);
    const overflow = await page.evaluate(
      () => document.documentElement.scrollWidth > window.innerWidth
    );
    await page.addScriptTag({ path: path.join(__dirname, 'node_modules/axe-core/axe.min.js') });
    const result = await page.evaluate(async () => {
      return await axe.run(document, {
        runOnly: { type: 'tag', values: ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'] },
      });
    });
    const serious = result.violations.filter((v) =>
      ['critical', 'serious'].includes(v.impact)
    );
    const file = path.join(__dirname, 'screenshots', `p1-${width}x${height}.png`);
    await page.screenshot({ path: file, fullPage: true });
    console.log(JSON.stringify({
      viewport: `${width}x${height}`,
      horizontal_overflow: overflow,
      violations: result.violations.length,
      serious_or_critical: serious.map((v) => ({ id: v.id, impact: v.impact, nodes: v.nodes.length })),
      screenshot: file,
    }));
    if (overflow || serious.length) failed = true;
  }
  if (errors.length) {
    console.log(JSON.stringify({ page_errors: errors }));
    failed = true;
  }
  await browser.close();
  process.exit(failed ? 1 : 0);
})();
