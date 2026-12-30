// UI gate: chat model selection belongs to the session, agent default belongs
// to the agent passport, and the system model is only a bootstrap value.
const { chromium } = require('playwright');

const url = process.argv[2] || 'http://127.0.0.1:18161/?lang=ru';
const assert = (cond, message) => { if (!cond) throw new Error(message); };

(async () => {
  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const errors = [];
  const requests = [];
  page.on('pageerror', (error) => errors.push(String(error)));
  page.on('request', (request) => {
    if (request.method() !== 'POST') return;
    requests.push(request.url());
  });

  await page.goto(url, { waitUntil: 'networkidle' });
  await page.waitForSelector('.agent-window[data-agent-id="a-assistant"]', { timeout: 5000 });
  const assistant = page.locator('.agent-window[data-agent-id="a-assistant"]');
  const model = assistant.locator('.agent-window-composer .agent-window-model');

  const status = async () => page.evaluate(async () => {
    const response = await fetch('/api/status');
    return response.json();
  });
  const agentDefault = (s) => {
    const resolution = (s.harness.model_resolutions || []).find((r) => r.agent === 'a-assistant');
    return resolution && (resolution.default_profile || resolution.profile);
  };

  // New chat/application opening uses the agent passport default.
  assert((await model.inputValue()) === 'local', 'new chat must use the agent default model');
  assert(agentDefault(await status()) === 'local', 'fixture agent default must start as local');

  // Changing the model in a chat changes only the session, not the agent
  // default, and must not go through the system/agent-default endpoint.
  const before = requests.length;
  const createdResponse = page.waitForResponse((response) =>
    response.url().includes('/api/sessions/create') && response.request().method() === 'POST');
  await model.selectOption('deepseek');
  const created = await (await createdResponse).json();
  await page.waitForFunction((el) => el.value === 'deepseek', await model.elementHandle(), { timeout: 5000 });
  assert(created.source === 'agent_default', 'new session must be initialized from the agent default');
  assert((await agentDefault(await status())) === 'local', 'session switch changed the agent default');
  assert(!requests.slice(before).some((item) => item.includes('/api/agents/model')),
    'session model change must not call the agent-default endpoint');

  // The root-owned session record follows the chat selection.
  const sessionState = await page.evaluate(async ({ agentId, sessionId }) => {
    const response = await fetch('/api/sessions/model?id=' + encodeURIComponent(agentId) + '&session=' + encodeURIComponent(sessionId));
    return response.json();
  }, { agentId: 'a-assistant', sessionId: created.session });
  assert(sessionState.profile === 'deepseek' && sessionState.source === 'user',
    'session model was not persisted as a user choice: ' + JSON.stringify(sessionState));

  // A brand-new chat in the same application returns to the passport default.
  await assistant.locator('.agent-window-more').click();
  await page.locator('.agent-window-popup .access-item').first().click();
  await page.waitForFunction((el) => el.value === 'local', await model.elementHandle(), { timeout: 5000 });
  assert((await model.inputValue()) === 'local', 'new chat did not return to the agent default');

  // Make the second session explicitly local, then change the agent default.
  // The existing session must keep its own selection.
  const secondResponse = page.waitForResponse((response) =>
    response.url().includes('/api/sessions/create') && response.request().method() === 'POST');
  await model.selectOption('deepseek');
  const second = await (await secondResponse).json();
  await model.selectOption('local');
  await page.waitForFunction((el) => el.value === 'local', await model.elementHandle(), { timeout: 5000 });

  await page.click('.view-tab[data-view-target=system]');
  await page.click('#sysTabAgent');
  await page.waitForSelector('#sysAgentPane:not([hidden])');
  const agentDefaultResponse = page.waitForResponse((response) =>
    response.url().includes('/api/agents/model') && response.request().method() === 'POST');
  await page.selectOption('#agentsTable select', 'deepseek');
  await agentDefaultResponse;
  await page.waitForFunction(async () => {
    const response = await fetch('/api/status');
    const data = await response.json();
    const resolution = (data.harness.model_resolutions || []).find((r) => r.agent === 'a-assistant');
    return resolution && (resolution.default_profile || resolution.profile) === 'deepseek';
  }, null, { timeout: 5000 });

  await page.click('.view-tab[data-view-target=desktop]');
  await page.waitForTimeout(300);
  assert((await model.inputValue()) === 'local', 'agent default change altered an existing session');
  const existingState = await page.evaluate(async ({ agentId, sessionId }) => {
    const response = await fetch('/api/sessions/model?id=' + encodeURIComponent(agentId) + '&session=' + encodeURIComponent(sessionId));
    return response.json();
  }, { agentId: 'a-assistant', sessionId: second.session });
  assert(existingState.profile === 'local' && existingState.source === 'user',
    'existing session selection was not preserved: ' + JSON.stringify(existingState));

  // New chats now inherit the new agent default.
  await assistant.locator('.agent-window-more').click();
  await page.locator('.agent-window-popup .access-item').first().click();
  await page.waitForFunction((el) => el.value === 'deepseek', await model.elementHandle(), { timeout: 5000 });
  assert((await model.inputValue()) === 'deepseek', 'new chat did not inherit the updated agent default');

  // Regression: terminated built-in app-manager with a stale launch
  // allowed_profiles snapshot (and no fresh agent_models entry) must still
  // offer every current OS model in the settings row. The backend remains the
  // policy authority.
  let injectStale = true;
  await page.route('**/api/status*', async (route) => {
    const response = await route.fetch();
    const data = await response.json();
    const harness = data.harness || {};
    harness.agents = harness.agents || [];
    if (!harness.agents.some((rec) => rec && rec.acb && rec.acb.id === 'a-app-manager')) {
      harness.agents.push({ acb: {
        id: 'a-app-manager', kind: 'system', trust: 'T2', state: 'terminated',
        pid: null, generation: 1, model: { profile: 'local', max_tokens: 8192 }, parent: null,
      } });
    }
    harness.agent_models = (harness.agent_models || []).filter((item) => item.agent !== 'a-app-manager');
    if (injectStale) {
      injectStale = false;
      harness.model_resolutions = (harness.model_resolutions || []).filter((item) => item.agent !== 'a-app-manager');
      harness.model_resolutions.push({
        agent: 'a-app-manager', profile: 'local', default_profile: 'local',
        source: 'agent_default', allowed_profiles: ['local'], data_egress: false, thinking: null,
      });
    }
    data.harness = harness;
    await route.fulfill({ response, json: data });
  });
  await page.addInitScript(() => { try { window.EventSource = undefined; } catch (_) {} });
  await page.reload({ waitUntil: 'networkidle' });
  await page.waitForSelector('.agent-window', { timeout: 5000 });
  await page.click('.view-tab[data-view-target=system]');
  await page.click('#sysTabAgent');
  await page.waitForSelector('#sysAgentPane:not([hidden])');
  const appManagerRow = page.locator('#agentsTable tbody tr[data-agent-id="a-app-manager"]');
  await appManagerRow.waitFor({ timeout: 5000 });
  await appManagerRow.locator('button', { hasText: /изменить|edit/i }).click();
  await page.waitForSelector('#agentEditOverlay:not([hidden])');
  await page.waitForFunction(() => document.querySelectorAll('#agentEditModel option').length > 0, null, { timeout: 5000 });
  const appManagerSelect = page.locator('#agentEditModel');
  const appManagerOptions = await appManagerSelect.locator('option').allInnerTexts();
  assert(appManagerOptions.some((label) => label.includes('deepseek')),
    'stale allowed_profiles hid the cloud model: ' + appManagerOptions.join(','));
  await appManagerSelect.selectOption('deepseek');
  const appManagerResponse = page.waitForResponse((response) =>
    response.url().includes('/api/agents/update') && response.request().method() === 'POST');
  await page.click('#agentEditSave');
  await appManagerResponse;
  await page.waitForSelector('#agentEditOverlay', { state: 'hidden', timeout: 5000 });
  await page.waitForFunction(async () => {
    const response = await fetch('/api/status');
    const data = await response.json();
    const resolution = (data.harness.model_resolutions || []).find((r) => r.agent === 'a-app-manager');
    return resolution && (resolution.default_profile || resolution.profile) === 'deepseek';
  }, null, { timeout: 5000 });

  if (errors.length) throw new Error('page errors: ' + errors.join('; '));
  console.log(JSON.stringify({
    session: 'isolated',
    passport: 'default-preserved',
    existingSession: 'preserved',
    newChat: 'inherits-default',
    terminatedAgentStaleProfile: 'cloud-option-available',
    pageErrors: errors.length,
  }));
  await browser.close();
})().catch((error) => { console.error('model_scope_check: FAIL:', error.message); process.exit(1); });
