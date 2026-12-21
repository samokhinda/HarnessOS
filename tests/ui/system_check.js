const { chromium } = require('playwright');
const path = require('path');
(async () => {
  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const errors = [];
  page.on('pageerror', (e) => errors.push(String(e)));
  await page.goto('http://127.0.0.1:18097/', { waitUntil: 'networkidle' });
  await page.locator('[data-view-target="system"]').first().click();
  await page.waitForSelector('.system-layout');
  if (!(await page.locator('#rail').isHidden())) {
    console.error('system_check: FAIL: left dialogs rail must be hidden in System');
    process.exit(1);
  }
  const ratio = await page.evaluate(() => {
    const split = document.querySelector('.system-split');
    const [top, bottom] = split.children;
    const a = top.getBoundingClientRect(), b = bottom.getBoundingClientRect();
    return a.height / (a.height + b.height);
  });
  // The right-hand aside is the widget rail only: with no agent UI apps the
  // whole column is hidden and there are no duplicated context cards.
  const context = await page.evaluate(() => {
    const aside = document.querySelector('#contextRail');
    const empty = document.querySelector('#widgetsEmpty');
    return {
      railPresent: !!aside && !aside.hidden,
      emptyBlock: !!empty && !empty.hidden,
      cards: aside ? aside.querySelectorAll('.context-card').length : 0,
    };
  });
  await page.locator('#terminalInput').fill('echo hello');
  await page.locator('#terminalForm').press('Enter');
  await page.waitForFunction(() => document.querySelector('#terminalOutput').textContent.includes('hello'));
  const text = await page.locator('#terminalOutput').innerText();
  await page.addScriptTag({ path: path.join(__dirname, 'node_modules/axe-core/axe.min.js') });
  const axeResult = await page.evaluate(async () => axe.run(document, { runOnly: { type: 'tag', values: ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'] } }));
  const serious = axeResult.violations.filter(v => ['critical', 'serious'].includes(v.impact));
  await page.screenshot({ path: path.join(__dirname, 'screenshots/system-1440x900.png') });
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth);
  console.log(JSON.stringify({ ratio: Number(ratio.toFixed(3)), context, terminal: text.includes('hello'), overflow, axe: serious.map(v => v.id), pageErrors: errors }));
  await browser.close();
  // styles.css sizes the split as 6fr/4fr (0.6) with a 10px gap.
  if (Math.abs(ratio - 0.6) > 0.03 || !context.railPresent || !context.emptyBlock || context.cards !== 0 || !text.includes('hello') || overflow || serious.length || errors.length) process.exit(1);
})();
