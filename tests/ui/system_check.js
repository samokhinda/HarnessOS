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
  const layout = await page.evaluate(() => {
    const split = document.querySelector('.system-split');
    const log = document.querySelector('.log-panel');
    return {
      children: split.children.length,
      hasTerminal: !!document.querySelector('#terminalInput, .terminal-card, #terminalForm, #terminalOutput'),
      splitHeight: split.getBoundingClientRect().height,
      logHeight: log ? log.getBoundingClientRect().height : 0,
    };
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
  await page.addScriptTag({ path: path.join(__dirname, 'node_modules/axe-core/axe.min.js') });
  const axeResult = await page.evaluate(async () => axe.run(document, { runOnly: { type: 'tag', values: ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'] } }));
  const serious = axeResult.violations.filter(v => ['critical', 'serious'].includes(v.impact));
  await page.screenshot({ path: path.join(__dirname, 'screenshots/system-1440x900.png') });
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth);
  console.log(JSON.stringify({ layout, context, overflow, axe: serious.map(v => v.id), pageErrors: errors }));
  await browser.close();
  // The System view has no bash console: the log panel fills the split alone.
  if (layout.children !== 1 || layout.hasTerminal || layout.logHeight < layout.splitHeight * 0.9 || !context.railPresent || !context.emptyBlock || context.cards !== 0 || overflow || serious.length || errors.length) process.exit(1);
})();
