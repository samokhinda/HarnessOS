// Desktop main screen gate: agent icons, launch on double-click, A2UI windows,
// in-window chat, OS-style taskbar and the hover/pin applications dock.
const { chromium } = require('playwright');

const url = process.argv[2] || 'http://127.0.0.1:18150/?lang=ru';
const assert = (cond, message) => { if (!cond) throw new Error(message); };

(async () => {
  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const errors = [];
  const aguiBodies = [];
  const spawnBodies = [];
  const stopBodies = [];
  page.on('pageerror', (error) => errors.push(String(error)));
  page.on('request', (request) => {
    if (request.method() !== 'POST') return;
    const body = (() => { try { return JSON.parse(request.postData() || '{}'); } catch (_) { return {}; } })();
    if (request.url().includes('/api/agui')) aguiBodies.push(body);
    if (request.url().includes('/api/agents/spawn')) spawnBodies.push(body);
    if (request.url().includes('/api/agents/stop')) stopBodies.push(body);
  });
  await page.goto(url, { waitUntil: 'networkidle' });
  await page.waitForSelector('.agent-window', { timeout: 5000 });

  // The desktop is the default screen; the global Chat tab is gone (chat lives
  // in every agent window).
  assert(await page.locator('#desktopView').isVisible(), 'desktop is not the default view');
  assert(await page.locator('#chatView').isHidden(), 'global chat view must stay hidden');
  assert(await page.locator('.view-tab[data-view-target=chat]').count() === 0, 'global Chat tab must be removed');
  assert((await page.locator('.view-tab[data-view-target=desktop]').getAttribute('aria-selected')) === 'true', 'desktop tab is not active');
  assert(await page.locator('#rail').isHidden(), 'left dialogs rail must be hidden on Desktop');
  assert(await page.locator('#newChat').isHidden(), 'New dialog button must not be on Desktop');

  // Icons cover every installed agent, including stopped ones; only running
  // agents get windows and taskbar entries.
  const iconIds = await page.locator('.desktop-icon').evaluateAll((nodes) => nodes.map((n) => n.dataset.agentId).sort());
  assert(iconIds.join(',') === 'a-app-manager,a-assistant,a-mcp-demo,a-ui-demo,a-xlsx-worker,mcp-catalog', 'desktop icons: ' + iconIds.join(','));
  const folder=page.locator('.desktop-icon[data-agent-id="mcp-catalog"]');
  assert(await folder.locator('.desktop-icon-glyph svg').count() === 1, 'MCP folder icon is missing');
  await folder.dblclick();
  await page.waitForSelector('#mcpCatalogOverlay:not([hidden])', { timeout: 5000 });
  await page.waitForSelector('#mcpCatalogList .tool-group', { timeout: 5000 });
  const catalogGroup=page.locator('#mcpCatalogList .tool-group').first();
  assert(await catalogGroup.locator('.mcp-catalog-tools').isHidden(), 'MCP catalog groups must start collapsed');
  await catalogGroup.locator('.tool-group-collapse').click();
  assert(await catalogGroup.locator('.mcp-catalog-tools').isVisible(), 'MCP catalog group must expand');
  const catalogText=await page.locator('#mcpCatalogList').innerText();
  assert(catalogText.includes('mcp-demo') && catalogText.includes('mcp.mcp-demo.weather'), 'MCP catalog must list demo weather tool: ' + catalogText.slice(0, 400));
  assert(catalogText.includes('mcp.mcp-demo.echo') && catalogText.includes('mcp.mcp-demo.weather'), 'MCP catalog must list installed demo tools: ' + catalogText.slice(0, 400));
  await page.click('#mcpCatalogClose');
  assert(await page.locator('#mcpCatalogOverlay').isHidden(), 'MCP catalog did not close');
  assert(await page.locator('.desktop-icon[data-agent-id="a-ui-demo"] .desktop-icon-glyph img').count() === 1, 'manifest icon did not render on the desktop');
  const iconSrc = await page.locator('.desktop-icon[data-agent-id="a-ui-demo"] .desktop-icon-glyph img').getAttribute('src');
  assert(iconSrc.startsWith('data:image/svg+xml;base64,'), 'manifest SVG icon was not encoded: ' + iconSrc.slice(0, 40));
  assert(await page.locator('.desktop-icon[data-agent-id="a-assistant"] .desktop-icon-glyph img').count() === 0, 'agent without icon must use the letter fallback');
  const stoppedIcon = page.locator('.desktop-icon[data-agent-id="a-xlsx-worker"]');
  assert((await stoppedIcon.getAttribute('class')).includes('is-running') === false, 'stopped agent icon marked running');
  const ids = await page.locator('.agent-window').evaluateAll((nodes) => nodes.map((n) => n.dataset.agentId).sort());
  assert(ids.join(',') === 'a-app-manager,a-assistant,a-mcp-demo,a-ui-demo', 'running agent windows: ' + ids.join(','));
  assert(await page.locator('.taskbar-agent').count() === 4, 'taskbar must list only running agents');
  const taskbarText = await page.locator('#taskbar').innerText();
  assert(taskbarText.includes('assistant') && taskbarText.includes('ui-demo') && taskbarText.includes('mcp-demo') && taskbarText.includes('app-manager'), 'taskbar names missing: ' + taskbarText);
  assert(!taskbarText.includes('xlsx-worker'), 'stopped agent must not be in the taskbar');
  assert(await page.locator('#desktopEmpty').isHidden(), 'empty state must hide with installed agents');

  // Application windows contain the A2UI manifest surface and chat, not the
  // old runtime status/facts/session metadata block.
  const assistant = page.locator('.agent-window[data-agent-id="a-assistant"]');
  const windowText = await assistant.innerText();
  for (const needle of ['PID', 'Поколение', 'Жизненный цикл', 'Доступ', 'Сессии']) {
    assert(!windowText.includes(needle), 'window must not show metadata: ' + needle);
  }
  assert(await page.locator('.agent-window .agent-window-meta, .agent-window .agent-window-facts, .agent-window .agent-window-sessions').count() === 0, 'old window metadata nodes still exist');

  const uiWin = page.locator('.agent-window[data-agent-id="a-ui-demo"]');
  await page.waitForFunction(() => {
    const w = document.querySelector('.agent-window[data-agent-id="a-ui-demo"]');
    const app = w && w.querySelector('.agent-window-app-slot .agent-window-app-content');
    return app && app.innerText.includes('Demo app');
  }, null, { timeout: 5000 });
  const appText = await uiWin.locator('.agent-window-app-slot').innerText();
  assert(appText.includes('Demo app'), 'A2UI app did not render inside its window');

  // Installed applications (the "Install programs" list) belong to the
  // app-manager window only. Other windows are their app + chat.
  const manager = page.locator('.agent-window[data-agent-id="a-app-manager"]');
  assert(await manager.locator('.agent-window-apps .window-app-icon').count() === 4, 'app-manager must list other installed applications');
  assert(await manager.locator('.window-app-icon[data-agent-id="a-ui-demo"] .window-app-icon-glyph img').count() === 1, 'manifest icon did not render in the app-manager list');
  assert(await manager.locator('.window-app-icon[data-agent-id="a-app-manager"]').count() === 0, 'app-manager must not list itself');
  assert(await manager.locator('.agent-window-apps-title').count() === 0, 'app-manager apps area must not show the Install programs title');
  assert(!(await manager.innerText()).includes('Установка программ'), 'Install programs text must be gone');
  assert(await assistant.locator('.agent-window-apps').count() === 0, 'regular agent window must not contain the installed-apps list');
  assert(await uiWin.locator('.agent-window-apps').count() === 0, 'app window must not contain the installed-apps list');
  assert(await page.locator('#agentApps .agent-app').count() === 0, 'widgets must be opt-in (none pinned yet)');
  assert((await page.evaluate(() => document.body.dataset.context)) === 'on', 'widget dock must always be available');
  assert(await page.evaluate(() => !!document.querySelector('#widgetsEmpty') && !document.querySelector('#widgetsEmpty').hidden), 'empty widget block must be visible');
  assert(await manager.locator('.agent-window-pin').isVisible(), 'app-manager window needs a pin button');
  assert((await manager.locator('.agent-window-sidebar-new').textContent()).includes('Новый диалог'), 'app-manager sidebar button must say New chat');
  const appAdd=manager.locator('.agent-window-apps .window-app-add');
  assert(await appAdd.isVisible(), 'Add application button must be in the apps area');
  assert((await appAdd.textContent()).includes('Добавить приложение'), 'Add application button label missing');
  assert(await manager.locator('.agent-window-apps > :first-child').evaluate(node => node.classList.contains('window-app-add')), 'Add application button must be the first item in the apps area');
  assert((await manager.locator('.agent-window-chat-empty').textContent()).includes('Менеджер приложений готов'), 'app-manager greeting missing');
  assert((await manager.locator('.agent-window-chat-empty').textContent()).includes('Создай приложение для заметок'), 'app-manager starter hints missing');
  assert(await assistant.locator('.agent-window-pin').isVisible(), 'assistant window needs a pin button');
  // Lifecycle group sits immediately before the journal button, which sits
  // immediately before pin: stop enabled, start disabled while running.
  assert(await assistant.locator('.agent-window-lifecycle').isVisible(), 'window lifecycle group missing');
  assert(await assistant.locator('.agent-window-lifecycle-stop svg.bi-pause').count() === 1, 'stop icon missing');
  assert(await assistant.locator('.agent-window-lifecycle-start svg.bi-play').count() === 1, 'start icon missing');
  assert(await assistant.locator('.agent-window-journal').evaluate((node) => !!(node.previousElementSibling && node.previousElementSibling.classList.contains('agent-window-lifecycle'))), 'lifecycle group must precede the journal button');
  assert(await assistant.locator('.agent-window-pin').evaluate((node) => !!(node.previousElementSibling && node.previousElementSibling.classList.contains('agent-window-journal'))), 'journal button must precede the pin button');
  assert(await assistant.locator('.agent-window-lifecycle-stop').isEnabled(), 'stop must be enabled for a running agent');
  assert(await assistant.locator('.agent-window-lifecycle-start').isDisabled(), 'start must be disabled for a running agent');
  // Settings gear sits immediately after pin and opens the agent edit modal.
  assert(await assistant.locator('.agent-window-gear').isVisible(), 'assistant window needs a settings gear');
  assert(await assistant.locator('.agent-window-pin').evaluate((node) => !!(node.nextElementSibling && node.nextElementSibling.classList.contains('agent-window-gear'))), 'settings gear must follow the pin button');
  assert(await assistant.locator('.agent-window-gear svg.bi-gear').count() === 1, 'settings gear icon missing');
  await assistant.locator('.agent-window-gear').click();
  await page.waitForSelector('#agentEditOverlay:not([hidden])', { timeout: 5000 });
  assert(await page.locator('#agentEditOverlay').isVisible(), 'agent settings modal did not open');
  assert((await page.locator('#agentEditTitle').innerText()).includes('Настроить агента'), 'agent settings modal title missing');
  await page.waitForSelector('#agentEditToolList .tool-group', { timeout: 5000 });
  await page.waitForSelector('#agentEditPinnedList .tool-group', { timeout: 5000 });
  await page.waitForSelector('#agentEditMcpList .tool-group', { timeout: 5000 });
  assert(await page.locator('#agentEditToolList .tool-group').count() >= 2, 'tools must be grouped');
  assert(await page.locator('#agentEditToolGroupsList input[type=checkbox]').count() >= 2, 'group filter dropdown missing');
  const firstGroup=page.locator('#agentEditToolList .tool-group').first();
  assert(await firstGroup.locator('.tool-group-grid').isHidden(), 'tool groups must start collapsed');
  assert((await firstGroup.locator('.tool-group-collapse').getAttribute('aria-expanded')) === 'false', 'collapsed aria-expanded must be false');
  await firstGroup.locator('.tool-group-collapse').click();
  assert(await firstGroup.locator('.tool-group-grid').isVisible(), 'tool group must expand');
  assert((await firstGroup.locator('.tool-group-collapse').getAttribute('aria-expanded')) === 'true', 'expanded aria-expanded must be true');
  await firstGroup.locator('.tool-group-collapse').click();
  assert(await firstGroup.locator('.tool-group-grid').isHidden(), 'tool group must collapse');
  assert(await page.locator('#agentEditPinnedList .tool-group-grid input').count() >= 4, 'pinned picker missing tools');
  assert(await page.locator('#agentEditPinnedList .tool-group[data-group^="mcp:"]').count() === 0, 'MCP tools must not duplicate in the pinned picker');
  assert(await page.locator('#agentEditMcpList .tool-group[data-mcp-server=mcp-demo]').count() === 1, 'MCP server section missing');
  await page.click('#agentEditMcpConnect');
  assert(await page.locator('#agentEditMcpList .mcp-server-toggle:checked').count() === 1, 'MCP connect button did not select installed server');
  await page.locator('#agentEditClose').click();
  assert(await page.locator('#agentEditOverlay').isHidden(), 'agent settings modal did not close');
  // app-manager role-default forge tools must be visible and locked in Pinned.
  await page.locator('.taskbar-item[data-agent-id="a-app-manager"] .taskbar-agent').evaluate(node => node.click());
  await manager.locator('.agent-window-gear').evaluate(node => node.click());
  await page.waitForSelector('#agentEditOverlay:not([hidden])', { timeout: 5000 });
  await page.waitForSelector('#agentEditPinnedList .tool-group', { timeout: 5000 });
  const roleDefine=page.locator('#agentEditPinnedList input[value="agent.define"]');
  const roleVerify=page.locator('#agentEditPinnedList input[value="app.verify"]');
  assert(await roleDefine.count() === 1 && await roleVerify.count() === 1, 'role-default pinned tools missing from Pinned');
  assert(await roleDefine.isChecked() && await roleVerify.isChecked(), 'role-default pinned tools must be checked');
  assert(await roleDefine.isDisabled() && await roleVerify.isDisabled(), 'role-default pinned tools must be locked');
  assert((await page.locator('#agentEditPinnedHint').innerText()).includes('agent.define'), 'Pinned hint must mention role-default tools');
  await page.locator('#agentEditClose').click();
  assert(await page.locator('#agentEditOverlay').isHidden(), 'app-manager settings modal did not close');
  await page.locator('.taskbar-item[data-agent-id="a-assistant"] .taskbar-agent').evaluate(node => node.click());

  // Every window has dialogue and prompt regions; the assistant greeting
  // matches the Chat view (brand mark, heading, description and suggestions).
  assert(await assistant.locator('.agent-window-dialogue .agent-window-thread').count() === 1, 'window dialogue area missing');
  assert(await assistant.locator('.agent-window-prompt textarea.agent-window-input').count() === 1, 'window prompt textarea missing');
  // The empty window greets the user like the Chat tab: brand mark, heading,
  // description and suggestion chips that fill the prompt textarea.
  const greeting = assistant.locator('.agent-window-chat-empty');
  assert(await greeting.locator('.empty-mark').count() === 1, 'window greeting mark missing');
  const greetingText = await greeting.innerText();
  assert(greetingText.includes('Агент готов к работе') && greetingText.includes('Опишите задачу'), 'window greeting text missing');
  assert(await greeting.locator('.suggestion').count() === 3, 'window greeting suggestions missing');
  const promptPlaceholder = await assistant.locator('.agent-window-input').getAttribute('placeholder');
  assert(promptPlaceholder.includes('Отправьте задачу'), 'window prompt placeholder does not match the chat composer');
  // Every application window has the chat composer controls: + menu, access
  // mode chip and model select.
  assert(await assistant.locator('.agent-window-composer .agent-window-more').count() === 1, 'window + menu missing');
  assert(await assistant.locator('.agent-window-composer .agent-window-mode').count() === 1, 'window access selector missing');
  const windowModel = assistant.locator('.agent-window-composer .agent-window-model');
  assert(await windowModel.count() === 1, 'window model selector missing');
  const modelOptions = await windowModel.locator('option').allInnerTexts();
  assert(modelOptions.length === 3 && modelOptions.some((label) => label.includes('deepseek (cloud)')) && modelOptions.some((label) => label.includes('(local)')), 'window model options missing: ' + modelOptions.join(','));
  await assistant.locator('.agent-window-more').click();
  const popup = page.locator('.agent-window-popup');
  assert(await popup.isVisible(), 'window + menu did not open');
  const popupText = await popup.innerText();
  assert(popupText.includes('Новый диалог') && popupText.includes('Система') && popupText.includes('Настройки'), 'window + menu items missing: ' + popupText);
  await page.keyboard.press('Escape');
  assert(await popup.count() === 0, 'window + menu did not close');
  await assistant.locator('.agent-window-mode').click();
  const accessPopup = page.locator('.agent-window-popup');
  assert(await accessPopup.locator('.access-item').count() === 3, 'window access menu must list three modes');
  assert((await accessPopup.innerText()).includes('Запись в рабочей области'), 'window access menu labels missing');
  await page.keyboard.press('Escape');
  assert(await page.locator('.agent-window-popup').count() === 0, 'window access menu did not close');
  await greeting.locator('.suggestion').first().click();
  assert((await assistant.locator('.agent-window-input').inputValue()).length > 0, 'greeting suggestion did not fill the prompt');
  await assistant.locator('.agent-window-input').fill('');
  // The app-manager's icon list opens applications on single click.
  await page.locator('.taskbar-item[data-agent-id="a-app-manager"] .taskbar-agent').click();
  await page.waitForTimeout(100);
  await manager.locator('.window-app-icon[data-agent-id="a-ui-demo"]').click();
  await page.waitForTimeout(150);
  assert(await uiWin.evaluate((node) => node.classList.contains('is-focused')), 'app-manager app icon did not open/focus the application');
  await page.locator('.taskbar-item[data-agent-id="a-assistant"] .taskbar-agent').click();
  await page.waitForTimeout(100);

  // Each window owns a real chat; the request carries this agent id so the
  // broker routes it to the agent's own socket.
  assert(await assistant.locator('.agent-window-chat .agent-window-input').count() === 1, 'agent window has no chat input');
  await assistant.locator('.agent-window-input').fill('Привет');
  await assistant.locator('.agent-window-input').press('Enter');
  await page.waitForFunction(() => {
    const b = document.querySelector('.agent-window[data-agent-id="a-assistant"] .agent-window-thread .msg.assistant .bubble');
    return b && b.textContent.includes('Привет');
  }, null, { timeout: 5000 });
  const chatUser = await assistant.locator('.agent-window-thread .msg.user .bubble').last().innerText();
  assert(chatUser === 'Привет', 'window chat user message missing');
  assert(aguiBodies.some((body) => body.agent === 'a-assistant' && body.message === 'Привет'), 'window chat did not send the agent id: ' + JSON.stringify(aguiBodies));

  // Each window owns the dialogs sidebar: new chat, this agent's sessions,
  // collapse and pin controls.
  const sidebar = assistant.locator('.agent-window-sidebar');
  assert(await sidebar.isVisible(), 'window session sidebar is missing');
  assert((await sidebar.locator('.agent-window-sidebar-new').innerText()).includes('Новый диалог'), 'window New chat button is missing');
  assert(await sidebar.locator('.agent-window-sidebar-pin svg').count() === 1, 'window sidebar pin icon is missing');
  await page.waitForFunction(() => document.querySelectorAll('.agent-window[data-agent-id="a-assistant"] .agent-window-session').length === 2, null, { timeout: 5000 });
  assert(await sidebar.locator('.agent-window-session').count() === 2, 'window sidebar did not list the agent sessions');
  await sidebar.locator('.agent-window-sidebar-collapse').click();
  assert(await sidebar.evaluate((node) => node.classList.contains('is-collapsed')), 'sidebar collapse did not apply');
  assert(await sidebar.locator('.agent-window-sidebar-expanded').isHidden(), 'collapsed sidebar still shows sessions');
  assert(await sidebar.locator('.agent-window-sidebar-expand').isVisible(), 'collapsed sidebar has no expand button');
  await sidebar.locator('.agent-window-sidebar-expand').click();
  assert(!(await sidebar.evaluate((node) => node.classList.contains('is-collapsed'))), 'sidebar expand did not apply');
  await sidebar.locator('.agent-window-sidebar-pin').click();
  assert((await sidebar.locator('.agent-window-sidebar-pin').getAttribute('aria-pressed')) === 'true', 'sidebar pin did not stick');
  await sidebar.locator('.agent-window-session').first().click();
  await page.waitForFunction(() => {
    const w = document.querySelector('.agent-window[data-agent-id="a-assistant"] .agent-window-thread');
    return w && w.textContent.includes('It is 12:00 in Moscow.');
  }, null, { timeout: 5000 });
  assert(await sidebar.locator('.agent-window-session.is-active').count() === 1, 'opened session is not highlighted in the sidebar');
  await sidebar.locator('.agent-window-sidebar-new').click();
  await page.waitForFunction(() => !!document.querySelector('.agent-window[data-agent-id="a-assistant"] .agent-window-chat-empty'), null, { timeout: 2000 });
  assert(await sidebar.locator('.agent-window-session.is-active').count() === 0, 'New chat did not clear the active session');

  // Double-click on a running icon restores/focuses its window.
  assert(await assistant.locator('.agent-window-min svg').count() === 1, 'window minimize icon is missing');
  assert((await assistant.locator('.agent-window-min svg').getAttribute('class')).includes('bi-fullscreen-exit'), 'minimize icon is not fullscreen-exit');
  assert((await assistant.locator('.agent-window-max svg').getAttribute('class')).includes('bi-fullscreen'), 'maximize icon is not fullscreen');
  assert(await assistant.locator('.agent-window-pin svg').count() === 1, 'window pin icon is not SVG');
  // Maximize fills the desktop area and restores the previous geometry.
  const beforeMax = await assistant.boundingBox();
  await assistant.locator('.agent-window-max').click();
  await page.waitForTimeout(120);
  const maxBox = await assistant.boundingBox();
  const hostBox = await page.locator('#desktopWindows').boundingBox();
  assert(Math.abs(maxBox.x - hostBox.x) < 2 && Math.abs(maxBox.y - hostBox.y) < 2
    && Math.abs(maxBox.width - hostBox.width) < 2 && Math.abs(maxBox.height - hostBox.height) < 2, 'maximize did not fill the desktop area: ' + JSON.stringify({ maxBox, hostBox }));
  assert(await assistant.evaluate((node) => node.classList.contains('is-maximized')), 'window is not marked maximized');
  await assistant.locator('.agent-window-max').click();
  await page.waitForTimeout(120);
  const restoredBox = await assistant.boundingBox();
  assert(Math.abs(restoredBox.width - beforeMax.width) < 2 && Math.abs(restoredBox.height - beforeMax.height) < 2, 'maximize did not restore window size');
  await assistant.locator('.agent-window-min').click();
  assert(await assistant.isHidden(), 'minimize button did not hide the window');
  assert(await page.locator('.taskbar-agent').count() === 4, 'taskbar must keep hidden agents');
  await page.locator('.desktop-icon[data-agent-id="a-assistant"]').dblclick();
  assert(await assistant.isVisible(), 'double-click on a running icon did not restore the window');

  // Double-click on a stopped icon launches it and opens its window.
  await stoppedIcon.dblclick();
  await page.waitForFunction(() => {
    const w = document.querySelector('.agent-window[data-agent-id="a-xlsx-worker"]');
    return w && !w.hidden;
  }, null, { timeout: 5000 });
  assert(spawnBodies.some((body) => body.manifest === 'a-xlsx-worker'), 'double-click did not spawn the agent: ' + JSON.stringify(spawnBodies));
  assert(await page.locator('.taskbar-agent').count() === 5, 'launched agent must appear in the taskbar');
  const launchedIcon = await page.locator('.desktop-icon[data-agent-id="a-xlsx-worker"]').getAttribute('class');
  assert(launchedIcon.includes('is-running'), 'launched icon is not marked running');

  // Drag geometry still persists.
  const before = await assistant.boundingBox();
  const barBox = await assistant.locator('.agent-window-bar').boundingBox();
  await page.mouse.move(barBox.x + 50, barBox.y + 14);
  await page.mouse.down();
  await page.mouse.move(barBox.x + 130, barBox.y + 64, { steps: 4 });
  await page.mouse.up();
  const after = await assistant.boundingBox();
  assert(Math.round(after.x - before.x) === 80 && Math.round(after.y - before.y) === 50, 'window drag did not move the window');
  const stored = await page.evaluate(() => localStorage.getItem('harnessui.desktop.windows'));
  assert(stored && JSON.parse(stored).windows['a-assistant'], 'desktop layout was not persisted');

  // Pin the two A2UI apps as right-dock widgets from their windows.
  const mcpWin = page.locator('.agent-window[data-agent-id="a-mcp-demo"]');
  await page.locator('.taskbar-item[data-agent-id="a-ui-demo"] .taskbar-agent').click();
  await uiWin.locator('.agent-window-pin').click();
  assert((await uiWin.locator('.agent-window-pin').getAttribute('aria-pressed')) === 'true', 'pin button did not toggle on');
  await page.locator('.taskbar-item[data-agent-id="a-mcp-demo"] .taskbar-agent').click();
  await mcpWin.locator('.agent-window-pin').click();
  await page.waitForTimeout(150);
  assert(await page.locator('#agentApps .agent-app').count() === 2, 'pinned apps must appear as two widgets');
  assert((await page.evaluate(() => document.body.dataset.context)) === 'on', 'widget dock must stay on after pinning');
  assert(await page.evaluate(() => document.querySelector('#widgetsEmpty').hidden), 'empty widget block must hide with pinned widgets');

  // Right widgets dock: hidden by default, revealed by hovering the edge,
  // and stays open while pinned.
  assert((await page.evaluate(() => document.body.dataset.contextPinned)) === 'off', 'dock must start unpinned');
  assert(await page.locator('#contextRail').isHidden(), 'dock must start hidden');
  await page.mouse.move(1432, 300);
  await page.waitForFunction(() => document.body.dataset.contextOpen === 'on', null, { timeout: 2000 });
  assert(await page.locator('#contextRail').isVisible(), 'hovering the right edge did not reveal the dock');
  await page.mouse.move(700, 300);
  await page.waitForFunction(() => document.body.dataset.contextOpen === 'off', null, { timeout: 2000 });
  await page.waitForFunction(() => getComputedStyle(document.querySelector('#contextRail')).visibility === 'hidden', null, { timeout: 2000 });
  assert(await page.locator('#contextRail').isHidden(), 'dock did not hide after the pointer left');
  await page.locator('#contextToggle').click();
  await page.waitForFunction(() => document.body.dataset.contextOpen === 'on', null, { timeout: 2000 });
  assert(await page.locator('#contextPin svg').count() === 1, 'dock pin icon is not SVG');
  await page.locator('#contextPin').click();
  assert((await page.evaluate(() => document.body.dataset.contextPinned)) === 'on', 'pin did not stick');
  await page.mouse.move(700, 300);
  await page.waitForTimeout(350);
  assert(await page.locator('#contextRail').isVisible(), 'pinned dock closed after the pointer left');
  assert(await page.locator('#agentApps .agent-app').count() === 2, 'pinned dock lost app widgets');
  await page.mouse.move(1432, 300);
  await page.locator('#contextPin').click();
  await page.mouse.move(700, 300);
  await page.waitForFunction(() => document.body.dataset.contextOpen === 'off', null, { timeout: 2000 });
  await page.waitForFunction(() => getComputedStyle(document.querySelector('#contextRail')).visibility === 'hidden', null, { timeout: 2000 });

  // Close only hides the window: the agent keeps running and stays in the
  // taskbar; a stale status tick must not reopen the closed window.
  await page.waitForFunction(() => document.querySelector('.taskbar-item[data-agent-id="a-xlsx-worker"]'), null, { timeout: 5000 });
  await page.locator('.taskbar-item[data-agent-id="a-xlsx-worker"] .taskbar-agent').click();
  await page.waitForTimeout(100);
  const workerWin = page.locator('.agent-window[data-agent-id="a-xlsx-worker"]');
  assert((await workerWin.locator('.agent-window-hide').getAttribute('title')) === 'Закрыть окно', 'close button is not labelled Close window');
  assert((await workerWin.locator('.agent-window-close svg').getAttribute('class')).includes('bi-x-lg'), 'close icon is not x-lg');
  await workerWin.locator('.agent-window-hide').click();
  await page.waitForFunction(() => !document.querySelector('.agent-window[data-agent-id="a-xlsx-worker"]'), null, { timeout: 5000 });
  assert(!stopBodies.some((body) => body.id === 'a-xlsx-worker'), 'close must not call /api/agents/stop: ' + JSON.stringify(stopBodies));
  assert(await page.locator('.taskbar-agent').count() === 5, 'closing the window must keep the running agent in the taskbar');
  const closedIcon = await page.locator('.desktop-icon[data-agent-id="a-xlsx-worker"]').getAttribute('class');
  assert(closedIcon.includes('is-running'), 'closing the window must not stop the agent');
  await page.waitForTimeout(1500);
  assert(await page.locator('.agent-window[data-agent-id="a-xlsx-worker"]').count() === 0, 'closed window reopened from a status tick');
  // Double-clicking the running icon reopens the closed window.
  await page.locator('.desktop-icon[data-agent-id="a-xlsx-worker"]').dblclick();
  await page.waitForFunction(() => {
    const w = document.querySelector('.agent-window[data-agent-id="a-xlsx-worker"]');
    return w && !w.hidden;
  }, null, { timeout: 5000 });
  const reopenedWin = page.locator('.agent-window[data-agent-id="a-xlsx-worker"]');
  assert(await reopenedWin.locator('.agent-window-lifecycle-stop').isEnabled(), 'stop must be enabled after reopening');
  assert(await reopenedWin.locator('.agent-window-lifecycle-start').isDisabled(), 'start must be disabled after reopening');
  // Stop keeps the window open and flips the lifecycle buttons; start brings
  // the agent back without closing the window.
  await reopenedWin.locator('.agent-window-lifecycle-stop').click();
  await page.waitForFunction(() => {
    const w = document.querySelector('.agent-window[data-agent-id="a-xlsx-worker"]');
    const stop = w && w.querySelector('.agent-window-lifecycle-stop');
    const start = w && w.querySelector('.agent-window-lifecycle-start');
    return w && stop && start && stop.disabled && !start.disabled;
  }, null, { timeout: 5000 });
  assert(stopBodies.some((body) => body.id === 'a-xlsx-worker'), 'stop did not call /api/agents/stop');
  assert(await reopenedWin.isVisible(), 'stopped agent window must stay open');
  await reopenedWin.locator('.agent-window-lifecycle-start').click();
  await page.waitForFunction(() => {
    const w = document.querySelector('.agent-window[data-agent-id="a-xlsx-worker"]');
    const stop = w && w.querySelector('.agent-window-lifecycle-stop');
    const start = w && w.querySelector('.agent-window-lifecycle-start');
    return w && stop && start && !stop.disabled && start.disabled;
  }, null, { timeout: 5000 });
  assert(spawnBodies.some((body) => body.manifest === 'a-xlsx-worker'), 'start did not call /api/agents/spawn');

  // Views keep their state and the A2UI window survives switching.
  await page.click('.view-tab[data-view-target=system]');
  assert(await page.locator('#systemView').isVisible(), 'system view did not open');
  assert(await page.locator('#rail').isHidden(), 'dialogs rail must also be hidden in System');
  await page.click('.view-tab[data-view-target=desktop]');
  assert(await page.locator('#desktopView').isVisible(), 'desktop view did not reopen');
  assert(await page.locator('#rail').isHidden(), 'dialogs rail must stay hidden after returning to Desktop');
  assert(await uiWin.locator('.agent-window-app-slot .agent-window-app-content').count() === 1, 'A2UI window lost its surface after view switch');

  // No horizontal overflow at the narrow layout and no page errors.
  await page.setViewportSize({ width: 1024, height: 700 });
  await page.waitForTimeout(200);
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth > window.innerWidth + 1);
  assert(!overflow, 'desktop overflows at 1024px');
  assert(errors.length === 0, 'page errors: ' + errors.join('; '));

  console.log(JSON.stringify({ desktop: 'default', icons: iconIds.length, windows: ids.length, taskbar: 4, appManagerApps: 4, widgets: 'pinned-only', chatTab: 'removed', conversation: 'in-window', windowSidebar: 'new-chat+sessions+pin', windowControls: 'plus+access+model', close: 'hides-window', drag: 'ok', dock: 'hover+pin', launch: 'double-click', overflow, pageErrors: errors.length }));
  await browser.close();
})().catch((error) => {
  console.error('desktop_check: FAIL:', error.message);
  process.exit(1);
});
