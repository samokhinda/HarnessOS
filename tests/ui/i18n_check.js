// UI gate for the Agent Forge polish + ru/en i18n.
// Run through tests/ui/run_i18n.sh (deterministic mock server).
const { chromium } = require('playwright');

const url = process.argv[2] || 'http://127.0.0.1:18091/';
const fail = (message) => {
  throw new Error(message);
};

(async () => {
  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
  const errors = [];
  page.on('pageerror', (error) => errors.push(String(error)));

  const withLang = (value) => url + (url.includes('?') ? '&' : '?') + 'lang=' + value;
  await page.goto(withLang('en'), { waitUntil: 'networkidle' });
  await page.waitForTimeout(600);

  const text = async (selector) => page.locator(selector).first().innerText();
  const assert = (condition, message) => { if (!condition) fail(message); };

  assert(await page.locator('.view-tab[data-view-target=chat]').count() === 0, 'global Chat tab must be removed');
  assert((await text('.view-tab[data-view-target=desktop]')) === 'Desktop', 'desktop tab is not EN');
  assert((await text('.view-tab[data-view-target=system]')) === 'System', 'system tab is not EN');
  assert((await text('#agentCreateOpen')).toLowerCase().includes('create'), 'create button is not EN');

  // Favicon: the OS brand mark is served and linked from the document head.
  const favicon = await page.request.get(url.replace(/\/$/, '') + '/favicon.svg');
  assert(favicon.ok(), 'favicon.svg is not served');
  assert((favicon.headers()['content-type'] || '').includes('image/svg+xml'), 'favicon is not SVG');
  assert((await page.locator('link[rel=icon]').getAttribute('href')) === '/favicon.svg', 'favicon link missing');

  // Chat right side is widgets only: no duplicated runtime/model/security cards,
  // and the whole aside stays hidden while there is nothing to show.
  assert(await page.locator('.context-card, #sideRuntime, #sideModel, #chatContext').count() === 0, 'context cards must be removed');
  assert(await page.locator('#contextRail').isHidden(), 'widget aside must be hidden without widgets');

  // Sessions: preview + rounded age, no visible id and no event counter.
  assert(await page.locator('.session-row').count() === 2, 'expected two session rows');
  assert((await text('.session-title')) === 'What time is it in Moscow?', 'session preview missing');
  assert((await text('.session-age')) === '3h', 'relative age is not rounded to hours');
  const ages = await page.locator('.session-age').allInnerTexts();
  assert(ages[1] === '1d', 'relative age is not rounded to days: ' + ages[1]);
  const firstRow = page.locator('.session-row').first();
  const visible = await firstRow.innerText();
  assert(!visible.includes('s-demo-3h'), 'session id must not be visible');
  assert((await firstRow.getAttribute('title')).includes('s-demo-3h'), 'session id must stay in title');
  assert(!visible.includes('6'), 'event counter must not be visible');

  // Agents live in System → Agents only: a table with state, model select and
  // per-row actions (the rail no longer duplicates the list).
  assert(await page.locator('#rail #agents').count() === 0, 'agent list must not be in the rail');
  await page.click('.view-tab[data-view-target=system]');
  await page.click('#sysTabAgent');
  await page.waitForSelector('#sysAgentPane:not([hidden])');
  assert((await text('#sysTabAgent')).toUpperCase() === 'AGENTS', 'agents tab is not EN');
  const agentRows = page.locator('#agentsTable tbody tr');
  assert(await agentRows.count() === 3, 'expected three agent rows, got ' + await agentRows.count());
  const headers = (await page.locator('#agentsTable thead th').allInnerTexts()).map((h) => h.toUpperCase());
  assert(headers.join('|') === 'AGENT|STATE|MODEL|PID|GENERATION|TRUST|ACTIONS', 'agents table headers: ' + headers.join('|'));
  const tableText = await text('#agentsTable');
  assert(tableText.includes('a-assistant') && tableText.includes('a-worker-18f09bea5b1a0140') && tableText.includes('a-xlsx-worker'), 'agent ids missing');
  assert(tableText.includes('running') && tableText.includes('failed') && tableText.includes('stopped'), 'agent states missing');
  assert(await page.locator('#agentsTable select').count() === 1, 'only launched agents get a model select');
  assert((await page.locator('#agentsTable select').first().inputValue()) === 'local', 'per-agent model is not preselected');
  assert(await page.locator('#agentsTable button', { hasText: 'restart' }).count() >= 1, 'restart action missing');
  assert(await page.locator('#agentsTable button', { hasText: 'start' }).count() >= 1, 'start action missing');
  // Model selection is per agent and survives the status refresh (saved, applied
  // on the next launch).
  await page.selectOption('#agentsTable select', 'deepseek');
  await page.waitForTimeout(500);
  assert((await page.locator('#agentsTable select').inputValue()) === 'deepseek', 'saved model choice did not stick');

  // English strings must not force horizontal scrolling at the narrow layout.
  await page.setViewportSize({ width: 1024, height: 700 });
  await page.waitForTimeout(200);
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth > window.innerWidth + 1
  );
  assert(!overflow, 'horizontal overflow at 1024px');
  await page.setViewportSize({ width: 1280, height: 900 });

  // Create button is highlighted.
  const background = await page.locator('#agentCreateOpen').evaluate(
    (node) => getComputedStyle(node).backgroundColor
  );
  assert(background !== 'rgba(0, 0, 0, 0)' && background !== 'transparent', 'create button has no background');

  // Agent wizard: model profiles come from /api/status.
  await page.click('#agentCreateOpen');
  await page.waitForSelector('#agentCreateOverlay:not([hidden])');
  assert((await text('#agentCreateTitle')) === 'Create agent', 'wizard title is not EN');
  await page.waitForFunction(() => document.querySelectorAll('#agentModel option').length > 0, null, { timeout: 5000 });
  const options = await page.locator('#agentModel option').allInnerTexts();
  assert(options.length === 4, 'expected local/DMR/cloud catalog entries, got ' + options.join(','));
  assert(options.some((label) => label.includes('deepseek (cloud)')), 'cloud profile missing: ' + options.join(','));
  assert(options.some((label) => label.includes('dmr-smollm2 (dmr)')), 'DMR profile missing: ' + options.join(','));
  assert(options.some((label) => label.includes('(local)')), 'local model missing: ' + options.join(','));
  assert((await page.locator('#agentModel').inputValue()) === 'deepseek', 'active profile is not preselected');
  const lifecycle = await page.locator('#agentLifecycle option').allInnerTexts();
  assert(lifecycle.includes('ephemeral (one-shot)') && lifecycle.includes('persistent'), 'lifecycle options are not EN');
  const exposure = await page.locator('#agentExposure option').allInnerTexts();
  assert(exposure.includes('hidden — task only (none)'), 'exposure options are not EN');
  await page.waitForFunction(() => document.querySelectorAll('#agentToolList input[type=checkbox]').length > 0, null, { timeout: 5000 });
  const tools = await page.locator('#agentToolList input[type=checkbox]').count();
  assert(tools === 3, 'privileged tools must be filtered, got ' + tools);
  const checked = await page.locator('#agentToolList input:checked').evaluateAll(
    (nodes) => nodes.map((node) => node.value)
  );
  assert(checked.includes('fs.read') && checked.includes('fs.write'), 'default tools are not checked');

  // No untranslated UI strings outside user data.
  const cyrillic = await page.evaluate(() => {
    const bad = [];
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    while (walker.nextNode()) {
      const node = walker.currentNode;
      const value = (node.nodeValue || '').trim();
      if (!value || !/[А-Яа-яЁё]/.test(value)) continue;
      const parent = node.parentElement;
      if (!parent) continue;
      if (parent.closest('.bubble,.session-title,.tool,pre,code,[data-no-i18n]')) continue;
      bad.push(value.slice(0, 60));
    }
    return bad;
  });
  assert(cyrillic.length === 0, 'untranslated UI strings: ' + JSON.stringify(cyrillic.slice(0, 5)));

  // System view: log/tools tabs.
  await page.locator('#agentCreateClose').click();
  await page.click('.view-tab[data-view-target=system]');
  await page.waitForTimeout(300);
  await page.setViewportSize({ width: 1024, height: 700 });
  const tabsLayout = await page.evaluate(() => {
    const el = document.querySelector('.sys-tabs');
    return {
      documentOverflow: document.documentElement.scrollWidth > window.innerWidth + 1,
      scrollable: el ? ['auto', 'scroll'].includes(getComputedStyle(el).overflowX) : false
    };
  });
  assert(!tabsLayout.documentOverflow, 'system view overflows the document at 1024px');
  assert(tabsLayout.scrollable, 'system tabs must scroll horizontally when they do not fit');
  await page.setViewportSize({ width: 1280, height: 900 });
  assert((await text('#sysTabLogs')).toUpperCase() === 'LOGS', 'logs tab is not EN');
  assert((await text('#sysTabTools')).toUpperCase() === 'TOOLS', 'tools tab is not EN');
  assert((await text('#sysTabModels')).toUpperCase() === 'MODELS', 'models tab is not EN');
  assert((await text('#sysTabServices')).toUpperCase() === 'SERVICES', 'services tab is not EN');
  assert((await text('#sysTabTraces')).toUpperCase() === 'TRACES', 'traces tab is not EN');
  assert((await text('#sysTabAudit')).toUpperCase() === 'AUDIT', 'audit tab is not EN');
  assert((await text('#sysTabConfig')).toUpperCase() === 'CONFIG', 'config tab is not EN');
  assert(await page.locator('#sysToolsPane').isHidden(), 'tools pane must start hidden');
  assert(await page.locator('#sysModelsPane').isHidden(), 'models pane must start hidden');
  assert(await page.locator('#sysServicesPane').isHidden(), 'services pane must start hidden');
  await page.click('#sysTabTools');
  assert(await page.locator('#sysToolsPane').isVisible(), 'tools pane did not open');
  assert(await page.locator('#sysLogsPane').isHidden(), 'logs pane must hide');
  assert(await page.locator('#toolName').isVisible(), 'tools controls are not visible');
  await page.click('#sysTabCatalog');
  await page.click('#catalogRefresh');
  await page.waitForFunction(() => (document.querySelector('#catalog')?.innerText || '').includes('demo-app'), null, { timeout: 5000 });
  const pkgCatalogText = await page.locator('#catalog').innerText();
  assert(pkgCatalogText.includes('demo-pkg'), 'catalog package missing: ' + pkgCatalogText.slice(0, 200));
  assert(pkgCatalogText.includes('tools: fs.read') || pkgCatalogText.includes('description'), 'package details missing');
  await page.fill('#catalogSearch', 'demo-pkg');
  const filtered = await page.locator('#catalog').innerText();
  assert(filtered.includes('demo-pkg') && !filtered.includes('demo-app'), 'catalog search did not filter: ' + filtered.slice(0, 200));
  await page.fill('#catalogSearch', '');
  await page.click('#sysTabModels');
  assert(await page.locator('#sysModelsPane').isVisible(), 'models pane did not open');
  assert(await page.locator('#modelAddOpen').isVisible(), 'models controls are not visible');
  assert(await page.locator('#models').isVisible(), 'models list is not visible');
  // Each installed profile has a Configure action; the dialog edits cloud
  // endpoint/model/key settings and local llama parameters.
  const editButtons = page.locator('#models .mini', { hasText: 'configure' });
  assert(await editButtons.count() === 3, 'each editable model needs configure, got ' + await editButtons.count());
  const deepseekRow = page.locator('#models .row', { hasText: 'deepseek' }).first();
  await deepseekRow.locator('button', { hasText: 'configure' }).click();
  await page.waitForSelector('#modelEditOverlay:not([hidden])');
  assert((await text('#modelEditTitle')).includes('Configure model'), 'edit dialog title is not EN');
  assert((await page.locator('#modelEditBaseUrl').inputValue()) === 'https://api.deepseek.com/v1', 'base_url is not prefilled');
  assert((await page.locator('#modelEditTimeout').inputValue()) === '120', 'timeout is not prefilled');
  assert((await page.locator('#modelEditApiKey').inputValue()) === '', 'api key must start empty');
  await page.click('#modelEditClose');
  const dmrRow = page.locator('#models .row', { hasText: 'dmr-smollm2' }).first();
  await dmrRow.locator('button', { hasText: 'configure' }).click();
  await page.waitForSelector('#modelEditOverlay:not([hidden])');
  assert(await page.locator('#modelEditDmrFields').isVisible(), 'DMR fields are not visible');
  assert(await page.locator('#modelEditCloudFields').isHidden(), 'cloud fields must hide for DMR');
  assert((await page.locator('#modelEditDmrUrl').inputValue()) === 'http://10.0.2.2:12434', 'DMR url is not prefilled');
  assert((await page.locator('#modelEditDmrModel').inputValue()) === 'ai/smollm2', 'DMR model is not prefilled');
  await page.click('#modelEditClose');
  const localRow = page.locator('#models .row', { hasText: '(local)' }).first();
  await localRow.locator('button', { hasText: 'configure' }).click();
  await page.waitForSelector('#modelEditOverlay:not([hidden])');
  assert(await page.locator('#modelEditLocalFields').isVisible(), 'local fields are not visible');
  assert(await page.locator('#modelEditCloudFields').isHidden(), 'cloud fields must hide for local');
  assert(await page.locator('#modelEditDmrFields').isHidden(), 'DMR fields must hide for local');
  assert((await page.locator('#modelEditFile').inputValue()) === 'model.gguf', 'local file is not prefilled');
  assert((await page.locator('#modelEditTemperature').inputValue()) === '0', 'temperature is not prefilled');
  assert((await page.locator('#modelEditTopP').inputValue()) === '0.95', 'top_p is not prefilled');
  assert((await page.locator('#modelEditTopK').inputValue()) === '40', 'top_k is not prefilled');
  assert((await page.locator('#modelEditBatch').inputValue()) === '2048', 'batch size is not prefilled');
  assert((await page.locator('#modelEditParallel').inputValue()) === '4', 'parallel slots are not prefilled');
  assert((await page.locator('#modelEditFlashAttn').inputValue()) === 'auto', 'flash attention is not prefilled');
  assert((await page.locator('#modelEditLoadMode').inputValue()) === 'auto', 'load mode is not prefilled');
  assert((await page.locator('#modelEditLocalThinking').inputValue()) === 'disabled', 'local thinking is not prefilled');
  await page.selectOption('#modelEditFile', 'qwen3-0.6b.gguf');
  await page.fill('#modelEditCtx', '8192');
  await page.fill('#modelEditThreads', '4');
  await page.fill('#modelEditTemperature', '0.2');
  await page.fill('#modelEditBatch', '1024');
  await page.fill('#modelEditUbatch', '256');
  await page.fill('#modelEditParallel', '2');
  await page.selectOption('#modelEditFlashAttn', 'on');
  await page.selectOption('#modelEditLoadMode', 'mmap');
  await page.selectOption('#modelEditLocalThinking', 'enabled');
  await page.click('#modelEditForm button[type=submit]');
  await page.waitForFunction(() => document.querySelector('#modelEditOverlay').hidden, null, { timeout: 5000 });
  await page.click('#sysTabServices');
  assert(await page.locator('#sysServicesPane').isVisible(), 'services pane did not open');
  assert(await page.locator('#services').isVisible(), 'services list is not visible');
  await page.click('#sysTabTraces');
  assert(await page.locator('#sysTracesPane').isVisible(), 'traces pane did not open');
  assert(await page.locator('#traces').isVisible(), 'traces list is not visible');
  assert(await page.locator('#traceRefresh').isVisible(), 'traces controls are not visible');
  await page.click('#sysTabAudit');
  assert(await page.locator('#sysAuditPane').isVisible(), 'audit pane did not open');
  assert(await page.locator('#audit').isVisible(), 'audit list is not visible');
  await page.click('#sysTabConfig');
  assert(await page.locator('#sysConfigPane').isVisible(), 'config pane did not open');
  assert(await page.locator('#config').isVisible(), 'config view is not visible');
  const extraTabs = [
    ['#sysTabRuntime', 'RUNTIME', '#sysRuntimePane', '#runtime'],
    ['#sysTabProfile', 'MODEL PROFILE', '#sysProfilePane', '#effective'],
    ['#sysTabAgent', 'AGENTS', '#sysAgentPane', '#agentsTable'],
    ['#sysTabSysAgents', 'SYSTEM AGENTS', '#sysSysAgentsPane', '#systemAgents'],
    ['#sysTabCatalog', 'CATALOG', '#sysCatalogPane', '#catalog'],
    ['#sysTabDebug', 'DEBUG', '#sysDebugPane', '#raw']
  ];
  for (const [tab, label, pane, content] of extraTabs) {
    assert((await text(tab)).toUpperCase() === label, tab + ' is not EN');
    await page.click(tab);
    assert(await page.locator(pane).isVisible(), pane + ' did not open');
    assert(await page.locator(content).isVisible(), content + ' is not visible');
  }
  await page.click('#sysTabModels');
  const addBg = await page.locator('#modelAddOpen').evaluate((n) => getComputedStyle(n).backgroundColor);
  const miniBg = await page.locator('#logRefresh').evaluate((n) => getComputedStyle(n).backgroundColor);
  assert(addBg === miniBg, '+ add must use the plain mini style: ' + addBg + ' vs ' + miniBg);
  await page.click('#sysTabLogs');
  assert(await page.locator('#sysLogsPane').isVisible(), 'logs pane did not return');
  await page.click('.view-tab[data-view-target=desktop]');

  // Switch to Russian: reload, persist, translate back.
  await page.locator('#langToggle').click();
  await page.waitForLoadState('networkidle');
  await page.waitForTimeout(400);
  assert(await page.evaluate(() => document.documentElement.lang) === 'ru', 'html lang is not ru');
  assert(await page.locator('.view-tab[data-view-target=chat]').count() === 0, 'global Chat tab must stay removed in RU');
  assert((await text('.view-tab[data-view-target=desktop]')) === 'Рабочий стол', 'desktop tab is not RU');
  await page.click('.view-tab[data-view-target=system]');
  await page.click('#sysTabAgent');
  await page.waitForSelector('#sysAgentPane:not([hidden])');
  assert((await text('#sysTabAgent')).toUpperCase() === 'АГЕНТЫ', 'agents tab is not RU: ' + await text('#sysTabAgent') + ' lang=' + await page.evaluate(() => document.documentElement.lang));
  assert((await text('#agentsTable')).toUpperCase().includes('СОСТОЯНИЕ'), 'agents table is not RU: ' + (await text('#agentsTable')).slice(0, 80));
  assert((await text('#agentCreateOpen')) === '＋ создать', 'create button is not RU');
  assert(await page.evaluate(() => localStorage.getItem('harnessui.lang')) === 'ru', 'language not persisted');
  await page.click('#agentCreateOpen');
  await page.waitForSelector('#agentCreateOverlay:not([hidden])');
  const lifecycleRu = await page.locator('#agentLifecycle option').allInnerTexts();
  assert(lifecycleRu.includes('одноразовый (ephemeral)') && lifecycleRu.includes('постоянный (persistent)'), 'lifecycle options are not RU: ' + lifecycleRu);
  const exposureRu = await page.locator('#agentExposure option').allInnerTexts();
  assert(exposureRu.includes('скрытый — только по задаче (none)'), 'exposure options are not RU: ' + exposureRu);
  await page.locator('#agentCreateClose').click();

  assert(errors.length === 0, 'page errors: ' + errors.join('; '));
  console.log(JSON.stringify({
    language_switch: 'ok',
    sessions: 'preview+rounded',
    agents: 'clean',
    model_options: options,
    page_errors: errors.length
  }));
  await browser.close();
})().catch((error) => {
  console.error('i18n_check: FAIL:', error.message);
  process.exit(1);
});
