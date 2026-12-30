// Stage 4 UI gate: login, onboarding, chat parity, packages/schedules/services,
// diagnostics, settings, full access acknowledgement, server cancel, i18n.
const { chromium } = require('playwright');

const base = (process.argv[2] || 'http://127.0.0.1:18095/').replace(/\/$/, '');
const fail = (message) => { throw new Error(message); };
const assert = (condition, message) => { if (!condition) fail(message); };

(async () => {
  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const errors = [];
  const accessPosts = [];
  page.on('pageerror', (e) => errors.push(String(e)));
  page.on('request', (request) => {
    if (request.method() === 'POST' && request.url().endsWith('/api/access')) {
      try { accessPosts.push(JSON.parse(request.postData() || '{}')); } catch (_) {}
    }
  });

  // Login screen is served without a cookie; invalid token gives a human hint.
  await page.goto(base + '/?lang=ru', { waitUntil: 'domcontentloaded' });
  await page.waitForSelector('#loginView:not([hidden])', { timeout: 8000 });
  {
    const tokenBox = await page.locator('#loginToken').boundingBox();
    const submitBox = await page.locator('#loginSubmit').boundingBox();
    assert(tokenBox && submitBox && Math.abs((tokenBox.y + tokenBox.height / 2) - (submitBox.y + submitBox.height / 2)) < 4,
      'login button must sit on the token input row: ' + JSON.stringify({ tokenBox, submitBox }));
    const cardBox = await page.locator('.login-card').boundingBox();
    const langBox = await page.locator('#loginLangToggle').boundingBox();
    assert(cardBox && langBox && cardBox.x + cardBox.width - (langBox.x + langBox.width) < 40 && langBox.y - cardBox.y < 40,
      'login language toggle must sit in the top-right corner: ' + JSON.stringify({ cardBox, langBox }));
  }
  await page.screenshot({ path: require('path').join(__dirname, 'screenshots/stage4-login-1440x900.png'), fullPage: false });
  {const title=await page.locator('#loginTitle').innerText(); assert(title === 'Вход в HarnessOS', 'login title missing: '+JSON.stringify(title)+' url='+page.url()+' lang='+await page.evaluate(()=>document.documentElement.lang)+' boot='+await page.evaluate(()=>document.body.dataset.boot));}
  await page.fill('#loginToken', 'wrong-token');
  await page.click('#loginSubmit');
  await page.waitForSelector('#loginError:not([hidden])', { timeout: 4000 });
  const loginError = await page.locator('#loginError').innerText();
  assert(loginError.toLowerCase().includes('токен'), 'invalid token error is not human-readable: ' + loginError);
  await page.fill('#loginToken', 'demo-token');
  await page.click('#loginSubmit');
  await page.waitForSelector('.agent-window[data-agent-id="a-assistant"]', { timeout: 8000 });

  const win = page.locator('.agent-window[data-agent-id="a-assistant"]');
  const input = win.locator('.agent-window-input');
  await page.waitForTimeout(300);
  assert(await page.locator('#onboardingPanel').isHidden(), 'onboarding panel must not overlay an open agent window');

  // Chat parity: slash command goal bar, stats, options controls, attachments.
  const team = win.locator('.composer-effort').locator('xpath=..').locator('#composerTeam');
  // Team button is a sibling of the effort select in the window composer.
  const teamButton = win.locator('.agent-window-composer .mode-chip').filter({ hasText: 'Team' });
  assert(await teamButton.count() === 1, 'team toggle missing in window composer');

  await input.fill('/goal Проверить систему');
  await input.press('Enter');
  await win.locator('.goal-bar:not([hidden])').waitFor({ timeout: 8000 });
  assert((await win.locator('.goal-objective').innerText()).includes('Проверить систему'), 'goal objective missing');
  const goalProgress = win.locator('.goal-progress');
  await win.locator('.goal-bar button').filter({ hasText: /пауза|pause/ }).click();
  await page.waitForFunction(() => {
    const w = document.querySelector('.agent-window[data-agent-id="a-assistant"]');
    const p = w && w.querySelector('.goal-progress');
    return p && /paused/.test(p.textContent || '');
  }, null, { timeout: 5000 });

  // @file attachment chip is visible before sending.
  await input.fill('@/work/note.txt привет');
  await win.locator('.composer-files:not([hidden])').waitFor({ timeout: 3000 });
  assert((await win.locator('.composer-files').innerText()).includes('/work/note.txt'), 'file attachment chip missing');
  await input.fill('');

  // Regular message produces stats from the server-side session contract.
  await input.fill('Привет');
  await input.press('Enter');
  await page.waitForFunction(() => {
    const w = document.querySelector('.agent-window[data-agent-id="a-assistant"]');
    const bubbles = w ? [...w.querySelectorAll('.agent-window-thread .msg.assistant .bubble')] : [];
    return bubbles.length && bubbles[bubbles.length - 1].textContent.includes('Привет');
  }, null, { timeout: 5000 });
  await win.locator('.agent-window-chat .composer-stats:not([hidden])').waitFor({ timeout: 5000 });
  const stats = await win.locator('.agent-window-chat .composer-stats').last().innerText();
  assert(stats.includes('шагов') || stats.includes('steps'), 'stats line missing steps: ' + stats);
  assert(stats.includes('контекст') || stats.includes('context'), 'stats line missing context: ' + stats);

  // Select a reasoning-capable profile: effort menu appears from models capability.
  await win.locator('.agent-window-model').selectOption('deepseek');
  await win.locator('.composer-effort:not([hidden])').waitFor({ timeout: 5000 });
  await page.waitForFunction(() => {
    const w = document.querySelector('.agent-window[data-agent-id="a-assistant"]');
    const sel = w && w.querySelector('.composer-effort');
    return sel && [...sel.options].some(o => /low/i.test(o.textContent || ''));
  }, null, { timeout: 5000 });
  const levels = await win.locator('.composer-effort option').allInnerTexts();
  assert(levels.some((x) => /low/i.test(x)) && levels.some((x) => /high/i.test(x)), 'effort levels missing: ' + levels.join(','));
  await win.locator('.composer-effort').selectOption('high');
  // Team toggle sends options and becomes pressed.
  await teamButton.click();
  await page.waitForFunction(() => {
    const w = document.querySelector('.agent-window[data-agent-id="a-assistant"]');
    const b = w && [...w.querySelectorAll('.agent-window-composer .mode-chip')].find((x) => /Team/.test(x.textContent || ''));
    return b && b.getAttribute('aria-pressed') === 'true';
  }, null, { timeout: 5000 });

  // Slash help is local and explains commands.
  await input.fill('/help');
  await input.press('Enter');
  await page.waitForFunction(() => {
    const w = document.querySelector('.agent-window[data-agent-id="a-assistant"]');
    return w && /Команды:|Commands:/.test(w.querySelector('.agent-window-approval').textContent || '');
  }, null, { timeout: 3000 });

  // Full access needs explicit modal acknowledgement before the mode chip changes.
  const beforeAccess = accessPosts.length;
  await win.locator('.agent-window-mode').click();
  await page.locator('.agent-window-popup button').filter({ hasText: /Полный доступ|Full access/ }).click();
  await page.waitForSelector('#fullAccessOverlay:not([hidden])', { timeout: 3000 });
  assert(await page.locator('#fullAccessConfirm').isDisabled(), 'full access confirm must start disabled');
  // Escape/cancel must not change the mode or call /api/access.
  await page.keyboard.press('Escape');
  await page.waitForSelector('#fullAccessOverlay', { state: 'hidden', timeout: 3000 });
  assert(!(await win.locator('.agent-window-mode-label').innerText()).includes('Полный доступ'), 'cancelled modal changed access mode');
  assert(accessPosts.length === beforeAccess, 'cancelled modal called /api/access');
  await win.locator('.agent-window-mode').click();
  await page.locator('.agent-window-popup button').filter({ hasText: /Полный доступ|Full access/ }).click();
  await page.waitForSelector('#fullAccessOverlay:not([hidden])', { timeout: 3000 });
  await page.check('#fullAccessAck');
  assert(!(await page.locator('#fullAccessConfirm').isDisabled()), 'full access confirm stayed disabled');
  await page.click('#fullAccessConfirm');
  await page.waitForSelector('#fullAccessOverlay', { state: 'hidden', timeout: 3000 });
  await page.waitForFunction(() => {
    const w = document.querySelector('.agent-window[data-agent-id="a-assistant"]');
    const l = w && w.querySelector('.agent-window-mode-label');
    return l && /Полный доступ|Full access/.test(l.textContent || '');
  }, null, { timeout: 3000 });
  assert(accessPosts.some((body) => body.access === 'full' && body.acknowledge === true), 'confirmed full access did not send acknowledge:true');
  await page.screenshot({ path: require('path').join(__dirname, 'screenshots/stage4-chat-1440x900.png'), fullPage: false });

  // Agent journal button sits before the pin button and opens the journal dialog.
  const barOrder = await win.locator('.agent-window-bar > button').evaluateAll((buttons) => buttons.map((b) => b.className));
  assert(barOrder.findIndex((c) => c.includes('agent-window-journal')) < barOrder.findIndex((c) => c.includes('agent-window-pin')),
    'journal button must precede pin: ' + JSON.stringify(barOrder));
  await win.locator('.agent-window-journal').click();
  await page.waitForSelector('#agentJournalOverlay:not([hidden])', { timeout: 3000 });
  assert((await page.locator('#agentJournalTitle').innerText()).includes('Журнал агента'), 'journal title missing');
  assert((await page.locator('#agentJournalMeta').innerText()).includes('a-assistant'), 'journal agent meta missing');
  await page.click('#agentJournalClose');
  await page.waitForSelector('#agentJournalOverlay', { state: 'hidden', timeout: 3000 });

  // Server-side cancel: stop button sends /api/agui/cancel and the stream ends stopped.
  assert(await win.locator('.agent-window-stop').isVisible(), 'Stop button is not visible in chat');
  assert(await win.locator('.agent-window-stop').isDisabled(), 'Stop button must be disabled while idle');
  await input.fill('cancel-me');
  await input.press('Enter');
  await win.locator('.agent-window-stop:not([disabled])').waitFor({ timeout: 5000 });
  await win.locator('.agent-window-stop').click();
  await page.waitForFunction(() => {
    const w = document.querySelector('.agent-window[data-agent-id="a-assistant"]');
    const s = w && w.querySelector('.turn-status');
    return s && !s.hidden && /Остановлено|Stopped/.test(s.textContent || '');
  }, null, { timeout: 5000 });

  // System views: packages + trust, schedules create/toggle, services, diagnostics.
  await page.click('[data-view-target="system"]');
  await page.click('#sysTabSkills');
  await page.waitForSelector('#skillsList', { timeout: 3000 });
  await page.fill('#skillName', 'ui-test-skill');
  await page.fill('#skillDescription', 'UI test skill');
  await page.fill('#skillContent', 'Use this skill only in the UI test.');
  await page.click('#skillSave');
  await page.waitForFunction(() => {
    const l = document.querySelector('#skillsList');
    return l && /ui-test-skill/.test(l.textContent || '');
  }, null, { timeout: 5000 });
  await page.click('#sysTabPackages');
  await page.waitForSelector('#sysPackagesPane:not([hidden]) .package-card', { timeout: 5000 });
  await page.screenshot({ path: require('path').join(__dirname, 'screenshots/stage4-packages-1440x900.png'), fullPage: false });
  assert(await page.locator('#packages .package-card').count() >= 2, 'package cards missing');
  await page.waitForFunction(() => {
    const t = document.querySelector('#packagesTrust');
    return t && t.textContent && !/loading|данные получены|no data/i.test(t.textContent);
  }, null, { timeout: 5000 });
  assert(/trust|agent|tool|runtime|ключ/i.test(await page.locator('#packagesTrust').innerText()), 'trust summary missing');
  await page.locator('#packages .package-card').first().locator('button', { hasText: /проверить|verify/i }).click();
  await page.waitForFunction(() => {
    const t = document.querySelector('#packagesStatus');
    return t && /Проверка:|Verify:/i.test(t.textContent || '');
  }, null, { timeout: 5000 });

  await page.click('#sysTabSchedules');
  await page.waitForSelector('#sysSchedulesPane:not([hidden]) .schedule-row', { timeout: 5000 });
  const before = await page.locator('#schedules .schedule-row').count();
  await page.fill('#scheduleName', 'hourly-check');
  await page.fill('#schedulePrompt', 'Проверь здоровье');
  await page.click('#scheduleForm button[type=submit]');
  await page.waitForFunction((n) => document.querySelectorAll('#schedules .schedule-row').length > n, before, { timeout: 5000 });
  await page.locator('#schedules .schedule-row').last().locator('button', { hasText: /выключить|disable/i }).click();

  await page.click('#sysTabServices');
  await page.waitForSelector('#appServices .schedule-row', { timeout: 5000 });
  assert((await page.locator('#appServices').innerText()).includes('notes-web'), 'application service missing');
  await page.locator('#appServices button', { hasText: /логи|logs/i }).click();
  await page.waitForSelector('#serviceLogTail:not([hidden])', { timeout: 3000 });

  await page.click('#sysTabDiagnostics');
  await page.waitForSelector('#sysDiagnosticsPane:not([hidden]) .diag-card', { timeout: 5000 });
  await page.waitForFunction(() => {
    const b = document.querySelector('#diagAudit .pill');
    return b && /OK/.test(b.textContent || '');
  }, null, { timeout: 5000 });

  // Settings contain SSH, egress, trust and system info sections; the topbar
  // uses the same gear icon as the agent window and the dialog is "Настройки".
  assert(await page.locator('#settingsOpen svg.bi-gear').count() === 1, 'settings gear icon missing');
  await page.click('#settingsOpen');
  await page.waitForSelector('#settingsMenu:not([hidden])', { timeout: 3000 });
  const menuText = await page.locator('#settingsMenu').innerText();
  assert(menuText.includes('Настройки') && menuText.includes('Выход'), 'settings menu items missing: ' + menuText);
  await page.click('#settingsMenu [data-settings-menu-action="settings"]');
  await page.waitForSelector('#settingsOverlay:not([hidden])', { timeout: 3000 });
  assert((await page.locator('#settingsTitle').innerText()) === 'Настройки', 'settings title missing');
  assert(await page.locator('#systemModels, #agentModels').count() === 0, 'model sections must be removed from settings');
  assert(await page.locator('#settingsLogout').count() === 0, 'sign-out must be in the gear menu, not settings');
  assert(await page.locator('#settingsClose svg.bi-x-lg').count() === 1, 'modal close button must use the X icon');
  const settingsText = await page.locator('#settingsOverlay').textContent();
  assert(settingsText.includes('SSH') && (settingsText.includes('Доверие') || settingsText.includes('Trust')), 'settings sections missing: '+settingsText.slice(0,600));
  // Every settings section lives in its own tab; only the active pane is visible.
  assert(await page.locator('[data-settings-tab]').count() === 5, 'settings must have five section tabs');
  assert(await page.locator('#settingsPaneGeneral').isVisible(), 'language tab must be active first');
  await page.click('#settingsTabSsh');
  assert(await page.locator('#settingsPaneSsh').isVisible() && await page.locator('#settingsPaneGeneral').isHidden(), 'SSH tab did not switch');
  await page.click('#settingsTabEgress');
  assert(await page.locator('#settingsPaneEgress').isVisible(), 'egress tab did not switch');
  await page.click('#settingsTabTrust');
  assert(await page.locator('#settingsPaneTrust').isVisible(), 'trust tab did not switch');
  await page.click('#settingsTabSystem');
  assert(await page.locator('#settingsPaneSystem').isVisible(), 'system tab did not switch');
  await page.waitForFunction(() => ['settingsSsh', 'settingsEgress', 'settingsTrust', 'settingsSystem'].every((id) => {
    const node = document.querySelector('#' + id);
    return node && node.textContent && !/loading|загрузка/i.test(node.textContent);
  }), null, { timeout: 5000 });
  await page.click('#settingsTabGeneral');
  await page.waitForSelector('#settingsPaneGeneral:not([hidden])', { timeout: 3000 });
  // System font size scales text immediately and persists the preference.
  assert((await page.locator('#settingsFontScale').inputValue()) === '110', 'default font scale is not 110%');
  const titleSize = await page.locator('#settingsTitle').evaluate((node) => parseFloat(getComputedStyle(node).fontSize));
  await page.selectOption('#settingsFontScale', '125');
  const scaledTitleSize = await page.locator('#settingsTitle').evaluate((node) => parseFloat(getComputedStyle(node).fontSize));
  assert(Math.abs(scaledTitleSize / titleSize - 125 / 110) < 0.02, 'font scale did not resize text: ' + titleSize + ' -> ' + scaledTitleSize);
  assert((await page.evaluate(() => localStorage.getItem('harnessui.fontScale'))) === '125', 'font scale was not persisted');
  await page.selectOption('#settingsFontScale', '110');
  // Sign-out lives in the gear menu and asks for confirmation; cancel keeps the session.
  await page.click('#settingsClose');
  await page.click('#settingsOpen');
  await page.waitForSelector('#settingsMenu:not([hidden])', { timeout: 3000 });
  await page.click('#settingsMenu [data-settings-menu-action="logout"]');
  await page.waitForSelector('#logoutOverlay:not([hidden])', { timeout: 3000 });
  assert((await page.locator('#logoutTitle').innerText()).includes('HarnessOS'), 'logout dialog title missing');
  await page.click('#logoutCancel');
  await page.waitForSelector('#logoutOverlay', { state: 'hidden', timeout: 3000 });
  assert(await page.locator('#settingsOverlay').isHidden(), 'settings must stay closed after menu logout');

  // Agent settings network override: specific host:port or wildcard *.
  await page.click('[data-view-target="desktop"]');
  const assistantWindow = page.locator('.agent-window[data-agent-id="a-assistant"]');
  await assistantWindow.locator('.agent-window-gear').click();
  await page.waitForSelector('#agentEditOverlay:not([hidden])', { timeout: 3000 });
  await page.waitForSelector('#agentEditNetwork', { timeout: 3000 });
  await page.waitForFunction(() => {
    const s = document.querySelector('#agentEditNetworkStatus');
    return s && s.textContent && !/loading|загрузка/i.test(s.textContent);
  }, null, { timeout: 5000 });
  await page.fill('#agentEditNetwork', 'static.rust-lang.org:443');
  await page.click('#agentEditNetworkSave');
  await page.waitForFunction(() => {
    const s = document.querySelector('#agentEditNetworkStatus');
    return s && /Сеть сохранена|Network saved/.test(s.textContent || '');
  }, null, { timeout: 5000 });
  await page.check('#agentEditNetworkAll');
  assert(!(await page.locator('#agentEditNetwork').isDisabled()), 'network input must stay editable after wildcard toggle');
  await page.click('#agentEditNetworkSave');
  await page.waitForFunction(() => {
    const s = document.querySelector('#agentEditNetworkStatus');
    return s && /:\s*\*|: \*/.test(s.textContent || '');
  }, null, { timeout: 5000 });
  // Per-agent skill allowlist: only selected skills survive skill.list/skill.
  await page.waitForSelector('#agentSkillsList input[data-skill-name]', { timeout: 5000 });
  assert(await page.locator('#agentSkillsAll').isChecked(), 'default skill allowlist should be *');
  await page.uncheck('#agentSkillsAll');
  await page.locator('#agentSkillsList input[data-skill-name]').evaluateAll((boxes) => boxes.forEach((box) => { box.checked = box.value === 'harnessos-basics'; }));
  await page.click('#agentSkillsSave');
  await page.waitForFunction(() => {
    const s = document.querySelector('#agentSkillsStatus');
    return s && /Навыки сохранены|Skills saved/.test(s.textContent || '');
  }, null, { timeout: 5000 });
  assert((await page.locator('#agentSkillsStatus').innerText()).includes('harnessos-basics'), 'saved skill missing');
  // Developer policy is explicit operator state, not implied by Full Access.
  await page.waitForSelector('#agentPolicyDeveloper', { timeout: 5000 });
  await page.check('#agentPolicyDeveloper');
  await page.check('#agentPolicyBuild');
  await page.check('#agentPolicyInstallTool');
  await page.check('#agentPolicySignTool');
  await page.fill('#agentPolicyMcp', 'mcp-demo');
  await page.click('#agentPolicySave');
  await page.waitForFunction(() => {
    const s = document.querySelector('#agentPolicyStatus');
    return s && /Политика сохранена|Policy saved/.test(s.textContent || '');
  }, null, { timeout: 5000 });
  // A manifest without an explicit window block must not be saved as
  // chat=false/sidebar=false: that made the Assistant window empty.
  assert(await page.locator('#agentEditChat').isChecked(), 'assistant chat window must default to on');
  assert(await page.locator('#agentEditSidebar').isChecked(), 'assistant sidebar must default to on');
  const saveReq = page.waitForRequest(req => req.url().includes('/api/agents/update') && req.method() === 'POST');
  await page.click('#agentEditSave');
  const saved = JSON.parse((await saveReq).postData() || '{}');
  assert(saved.settings && saved.settings.window && saved.settings.window.chat === true && saved.settings.window.sidebar === true,
    'saving agent settings lost the default window flags: ' + JSON.stringify(saved.settings && saved.settings.window));
  await page.waitForSelector('#agentEditOverlay', { state: 'hidden', timeout: 3000 });

  // RU -> EN switches server-driven labels and the new views.
  await page.click('#langToggle');
  await page.waitForSelector('.agent-window[data-agent-id="a-assistant"]', { timeout: 8000 });
  await page.click('[data-view-target="system"]');
  assert((await page.locator('#sysTabPackages').innerText()).toUpperCase() === 'PACKAGES', 'packages tab not translated');
  assert((await page.locator('#sysTabSchedules').innerText()).toUpperCase() === 'SCHEDULES', 'schedules tab not translated');
  assert((await page.locator('#sysTabDiagnostics').innerText()).toUpperCase() === 'DIAGNOSTICS', 'diagnostics tab not translated');
  await page.click('[data-view-target="desktop"]');
  assert(await page.locator('#onboardingPanel').isHidden(), 'onboarding panel must stay dismissed after first visit');

  // Secrets/tokens must not be exposed in localStorage.
  const stored = await page.evaluate(() => JSON.stringify(localStorage));
  assert(!stored.includes('demo-token'), 'token leaked into localStorage');

  // Confirming sign-out clears the session and returns to the login view.
  await page.click('#settingsOpen');
  await page.waitForSelector('#settingsMenu:not([hidden])', { timeout: 3000 });
  await page.click('#settingsMenu [data-settings-menu-action="logout"]');
  await page.waitForSelector('#logoutOverlay:not([hidden])', { timeout: 3000 });
  await page.click('#logoutConfirm');
  await page.waitForSelector('#loginView:not([hidden])', { timeout: 8000 });
  // The login language toggle reflects the active language and switches back.
  assert(await page.evaluate(() => document.documentElement.lang) === 'en', 'login view must keep the chosen language');
  assert((await page.locator('#loginLangToggle').innerText()) === 'RU', 'login language toggle must show the other language');
  await page.click('#loginLangToggle');
  await page.waitForFunction(() => document.documentElement.lang === 'ru', null, { timeout: 8000 });
  await page.waitForSelector('#loginView:not([hidden])', { timeout: 8000 });
  assert((await page.locator('#loginLangToggle').innerText()) === 'EN', 'login language toggle did not update after switching');

  assert(errors.length === 0, 'page errors: ' + errors.join('; '));
  console.log('stage4: PASS (login, onboarding, chat parity, cancel, full access, packages, trust, schedules, services, diagnostics, settings, i18n)');
  await browser.close();
})().catch((error) => { console.error('stage4: FAIL ' + error.message); process.exit(1); });
