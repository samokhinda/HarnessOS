// A2UI action approval: card in the app, approve/deny and pending API.
const { chromium } = require('playwright');

const url = process.argv[2] || 'http://127.0.0.1:18153/?lang=ru';
const assert = (cond, message) => { if (!cond) throw new Error(message); };

(async () => {
  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const errors = [];
  page.on('pageerror', (error) => errors.push(String(error)));
  await page.goto(url, { waitUntil: 'networkidle' });
  await page.waitForSelector('.agent-window[data-agent-id="a-ui-demo"]', { timeout: 5000 });
  await page.locator('.taskbar-item[data-agent-id="a-ui-demo"] .taskbar-agent').click();
  const win = page.locator('.agent-window[data-agent-id="a-ui-demo"]');
  await win.locator('.agent-window-app-slot').waitFor({ state: 'visible', timeout: 5000 });
  await win.locator('button', { hasText: 'Approve test' }).click();
  await page.waitForFunction(() => {
    const w = document.querySelector('.agent-window[data-agent-id="a-ui-demo"]');
    return w && w.querySelector('.agent-window-app-slot .approval-card');
  }, null, { timeout: 5000 });
  const pending = await page.evaluate(async () => {
    const r = await fetch('/api/approvals/pending?agent=a-ui-demo&session=ui-a-ui-demo');
    return r.json();
  });
  assert(pending['ui-a-ui-demo'] && pending['ui-a-ui-demo'].kind === 'ui_action', 'pending API missing action');
  const slot = win.locator('.agent-window-app-slot');
  await slot.locator('button', { hasText: 'Подтвердить действие' }).click();
  await page.waitForFunction(() => {
    const w = document.querySelector('.agent-window[data-agent-id="a-ui-demo"]');
    return w && w.querySelector('.agent-window-app-slot').innerText.includes('approved from card');
  }, null, { timeout: 5000 });
  assert(await win.locator('.approval-card').count() === 0, 'approval card did not close');
  // A second action approved outside the card (console/harnessctl) must be
  // picked up by polling the pending list and the action.result transcript.
  await win.locator('button', { hasText: 'Approve test' }).click();
  await page.waitForFunction(() => {
    const w = document.querySelector('.agent-window[data-agent-id="a-ui-demo"]');
    return w && w.querySelector('.agent-window-app-slot .approval-card');
  }, null, { timeout: 5000 });
  await page.evaluate(async () => {
    const r = await fetch('/api/approvals', {
      method: 'POST',
      headers: {'Content-Type': 'application/json', 'X-Harness-UI-Action': '1'},
      body: JSON.stringify({session: 'ui-a-ui-demo', allow: true, state_digest: 'a'.repeat(64), scope: 'once', agent: 'a-ui-demo'}),
    });
    if (!r.ok) throw new Error('external approve failed');
  });
  await page.waitForFunction(() => {
    const w = document.querySelector('.agent-window[data-agent-id="a-ui-demo"]');
    return w && w.querySelector('.agent-window-app-slot').innerText.includes('approved from console');
  }, null, { timeout: 6000 });
  // Editable local apps must expose every installed model choice in agent
  // settings, not only local (the backend updates egress with the manifest).
  await win.locator('.agent-window-gear').click();
  await page.waitForSelector('#agentEditOverlay:not([hidden])', { timeout: 5000 });
  await page.locator('#agentEditModel option').first().waitFor({ state: 'attached', timeout: 5000 });
  const modelValues = await page.locator('#agentEditModel option').evaluateAll(opts => opts.map(o => o.value));
  assert(modelValues.includes('deepseek'), 'agent settings did not offer cloud model: ' + JSON.stringify(modelValues));
  assert(modelValues.includes('local'), 'agent settings did not offer local model');
  await page.click('#agentEditClose');
  assert(errors.length === 0, 'page errors: ' + errors.join('; '));
  console.log(JSON.stringify({ approval: 'action-card', pendingApi: true, approve: 'ok', externalApprove: 'ok', modelSettings: modelValues, pageErrors: 0 }));
  await browser.close();
})().catch((error) => {
  console.error('ui_approval_check: FAIL:', error.message);
  process.exit(1);
});
