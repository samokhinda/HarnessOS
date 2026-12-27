// A2UI host gate: renderer, data binding, actions, XSS, MCP app iframe.
const { chromium } = require('playwright');

const assert = (cond, message) => {
  if (!cond) throw new Error(message);
};

(async () => {
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  // Widgets are opt-in: pin the two demo apps before the app shell boots.
  await page.addInitScript(() => { try { localStorage.setItem('harnessui.pinned.widgets', JSON.stringify(['a-ui-demo', 'a-mcp-demo'])); } catch (_) { /* sandboxed app frames */ } });
  await page.goto('http://127.0.0.1:18094/?lang=ru', { waitUntil: 'networkidle' });
  await page.waitForSelector('#appRail:not([hidden])', { state: 'attached', timeout: 10000 });
  await page.waitForSelector('.agent-app', { state: 'attached', timeout: 10000 });
  // The right dock hides by default; reveal it from the edge and pin it so the
  // widget rail stays open across view switches.
  assert(await page.locator('#contextRail').isHidden(), 'widget dock must start hidden');
  await page.locator('#contextToggle').click();
  await page.waitForFunction(() => document.body.dataset.contextOpen === 'on', null, { timeout: 2000 });
  await page.locator('#contextPin').click();
  assert((await page.evaluate(() => document.body.dataset.contextPinned)) === 'on', 'dock pin did not stick');
  // The right side is the widget rail only (no duplicated context cards).
  assert(await page.locator('#contextRail').isVisible(), 'widget aside did not open');
  assert(await page.locator('.context-card').count() === 0, 'context cards must be removed');
  assert(await page.locator('.agent-app').count() === 2, 'expected two agent apps');
  assert(await page.locator('#agentApps').innerText().then(t => t.includes('Demo app')), 'A2UI surface did not render');
  // Untrusted text stays text: no injected img element.
  assert(await page.locator('#agentApps img[src="x"]').count() === 0, 'A2UI XSS payload became DOM');
  // Action goes through the host and renders the tool observation.
  await page.locator('.agent-app').first().locator('button', { hasText: 'Run' }).click();
  await page.waitForFunction(() => document.querySelector('#agentApps .agent-app-result')?.textContent.includes('hello from tool'), null, { timeout: 5000 });
  // MCP app renders in a sandbox without same-origin.
  const frame = page.locator('.agent-app iframe');
  assert(await frame.count() === 1, 'MCP app iframe missing');
  const sandbox = await frame.getAttribute('sandbox');
  assert(sandbox === 'allow-scripts', 'MCP app sandbox is ' + sandbox);
  const mcpFrame = page.frames().find((f) => f.url().includes('/api/ui/app/'));
  assert(mcpFrame, 'MCP iframe frame not found');
  await mcpFrame.waitForFunction(() => window.__rpc && window.__rpc[2], null, { timeout: 5000 });
  const bridge = await mcpFrame.evaluate(() => window.__rpc[2]);
  assert(JSON.stringify(bridge).includes('mcp hello'), 'MCP tools/call bridge failed: ' + JSON.stringify(bridge));
  // A gated MCP tool creates an operator approval; confirming it delivers the
  // tool result back into the iframe instead of leaving it stuck on
  // "approval_required" while the console queue is empty.
  await mcpFrame.evaluate(() => {
    parent.postMessage({ jsonrpc: '2.0', id: 3, method: 'tools/call',
      params: { name: 'http.fetch', arguments: { url: 'https://wttr.in/Novorossiysk?format=j1' } } }, '*');
  });
  const mcpApproval = page.locator('#agentApps .agent-app-result .approval-card');
  await mcpApproval.waitFor({ timeout: 5000 });
  assert((await mcpApproval.innerText()).includes('http.fetch'), 'MCP approval card must name the tool');
  await mcpApproval.locator('.approval-actions button.primary').click();
  await mcpFrame.waitForFunction(() => window.__rpc && window.__rpc[3], null, { timeout: 5000 });
  const approved = await mcpFrame.evaluate(() => window.__rpc[3]);
  assert(JSON.stringify(approved).includes('approved from card'), 'approved MCP tool result was not delivered: ' + JSON.stringify(approved));
  assert(await page.locator('#agentApps .agent-app-result .approval-card').count() === 0, 'MCP approval card must clear after approval');
  // Wizard: A2UI mode + template + validate against the host contract.
  // The create button now lives on the System → Agents tab.
  await page.click('.view-tab[data-view-target=system]');
  await page.click('#sysTabAgent');
  await page.waitForSelector('#sysAgentPane:not([hidden])');
  await page.click('#agentCreateOpen');
  await page.waitForSelector('#agentCreateOverlay:not([hidden])');
  await page.selectOption('#agentUiMode', 'a2ui');
  await page.selectOption('#agentUiTemplate', 'form');
  assert((await page.locator('#agentUiJson').inputValue()).includes('a2ui/1.0'), 'template not applied');
  await page.click('#agentUiValidate');
  await page.waitForFunction(() => document.querySelector('#agentUiStatus')?.textContent.includes('интерфейс корректен'), null, { timeout: 5000 });
  await page.click('#agentCreateClose');
  // The rail is common to chat and system views.
  await page.click('.view-tab[data-view-target=system]');
  await page.waitForTimeout(300);
  assert(await page.locator('#appRail').isVisible(), 'app rail disappeared in system view');
  assert(errors.length === 0, 'page errors: ' + errors.join('; '));
  console.log(JSON.stringify({ apps: 2, action: 'ok', xss: 'safe', mcp: 'sandboxed', rail: 'shared' }));
  await browser.close();
})().catch((error) => {
  console.error('a2ui_check: FAIL:', error.message);
  process.exit(1);
});
