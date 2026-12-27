const { chromium } = require('playwright');
const path = require('path');
(async () => {
  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const errors = [];
  page.on('pageerror', (e) => errors.push(String(e)));
  page.on('dialog', (dialog) => { errors.push('unexpected dialog: ' + dialog.message()); dialog.dismiss(); });
  await page.goto('http://127.0.0.1:18096/?lang=ru', { waitUntil: 'networkidle' });
  await page.waitForSelector('.agent-window[data-agent-id="a-assistant"]', { timeout: 5000 });
  const win = page.locator('.agent-window[data-agent-id="a-assistant"]');
  await win.locator('.agent-window-input').fill('approval-test');
  await win.locator('.agent-window-input').press('Enter');
  const slot = win.locator('.agent-window-approval');
  await slot.locator('.approval-card').waitFor({ timeout: 5000 });
  const text = await slot.locator('.approval-card').innerText();
  const button = await slot.locator('.approval-actions button.primary').innerText();
  await page.screenshot({ path: 'tests/ui/screenshots/approval-1440x900.png' });
  // Hold the approval response briefly so the in-flight working state is
  // observable: the card heading, turn timer and Stop button must all react.
  await page.route('**/api/approvals', async route => {
    await new Promise(resolve => setTimeout(resolve, 700));
    await route.continue();
  });
  await slot.locator('.approval-actions button.primary').click();
  await page.waitForFunction(() => {
    const w = document.querySelector('.agent-window[data-agent-id="a-assistant"]');
    const card = w && w.querySelector('.approval-card');
    const st = w && w.querySelector('.turn-status');
    const stop = w && w.querySelector('.agent-window-stop');
    return card && !card.classList.contains('is-working') === false
      && /выполняет|executing/i.test(card.textContent || '')
      && st && !st.hidden && !st.querySelector('.turn-timer').hidden
      && stop && !stop.disabled;
  }, null, { timeout: 5000 });
  await page.waitForFunction(() => {
    const w = document.querySelector('.agent-window[data-agent-id="a-assistant"]');
    const st = w && w.querySelector('.turn-status');
    return !st || st.hidden;
  }, null, { timeout: 8000 });
  const after = await slot.innerText();
  const statusHidden = await win.locator('.turn-status').evaluate(el => el.hidden);
  const stopDisabled = await win.locator('.agent-window-stop').isDisabled();
  console.log(JSON.stringify({ button, hasCard: text.includes('Требуется подтверждение'), after, statusHidden, stopDisabled, pageErrors: errors }));
  await browser.close();
  if (!text.includes('Требуется подтверждение') || button !== 'Подтвердить действие' || !after.includes('подтверждено') || !statusHidden || !stopDisabled || errors.length) process.exit(1);
})();
