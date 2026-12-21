// A2UI widget_messages surfaces: app-manager shows its surface in the window
// and the right dock uses the same widget_messages surface.
const { chromium } = require('playwright');

const url = process.argv[2] || 'http://127.0.0.1:18152/?lang=ru';
const assert = (cond, message) => { if (!cond) throw new Error(message); };

(async () => {
  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const errors = [];
  page.on('pageerror', (error) => errors.push(String(error)));
  await page.goto(url, { waitUntil: 'networkidle' });
  await page.waitForSelector('.agent-window[data-agent-id="a-app-manager"]', { timeout: 5000 });

  const win = page.locator('.agent-window[data-agent-id="a-app-manager"]');
  await page.waitForFunction(() => {
    const w = document.querySelector('.agent-window[data-agent-id="a-app-manager"]');
    const slot = w && w.querySelector('.agent-window-app-slot');
    return slot && slot.innerText.includes('Файловый менеджер · /work');
  }, null, { timeout: 5000 });
  const slotText = await win.locator('.agent-window-app-slot').innerText();
  assert(slotText.includes('Файловый менеджер · /work'), 'widget title missing in window');
  assert(slotText.includes('5') && slotText.includes('4'), 'widget data missing in window');

  // Pinning the agent exposes the same widget-only surface in the right dock.
  await page.locator('.taskbar-item[data-agent-id="a-app-manager"] .taskbar-agent').click();
  await win.locator('.agent-window-pin').click();
  await page.waitForFunction(() => {
    const card = document.querySelector('#agentApps .agent-app');
    return card && card.textContent.includes('Файловый менеджер · /work');
  }, null, { timeout: 5000 });
  const cardText = await page.locator('#agentApps .agent-app').textContent();
  assert(cardText.includes('Файловый менеджер · /work'), 'widget title missing in dock');
  assert(cardText.includes('5') && cardText.includes('4'), 'widget data missing in dock');
  assert(errors.length === 0, 'page errors: ' + errors.join('; '));
  console.log(JSON.stringify({ widgets: 'a2ui-widget-messages', window: true, dock: true, pageErrors: 0 }));
  await browser.close();
})().catch((error) => {
  console.error('widget_check: FAIL:', error.message);
  process.exit(1);
});
