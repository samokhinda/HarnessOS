// Visual app builder: opens from app-manager, adds blocks, renders A2UI preview
// and hands a structured blueprint to the app-manager chat.
const { chromium } = require('playwright');
const url = process.argv[2] || 'http://127.0.0.1:18160/?lang=ru';
const assert = (cond, message) => { if (!cond) throw new Error(message); };
(async () => {
  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const errors = [];
  page.on('pageerror', (error) => errors.push(String(error)));
  await page.goto(url, { waitUntil: 'networkidle' });
  await page.waitForSelector('.agent-window[data-agent-id="a-app-manager"]', { timeout: 5000 });
  await page.locator('.taskbar-item[data-agent-id="a-app-manager"] .taskbar-agent').click();
  const win = page.locator('.agent-window[data-agent-id="a-app-manager"]');
  assert((await win.locator('.agent-window-sidebar-new').textContent()).includes('Новый диалог'), 'app-manager sidebar button label');
  const addButton=win.locator('.agent-window-apps .window-app-add');
  assert((await addButton.textContent()).includes('Добавить приложение'), 'app-manager add-application button label');
  await addButton.click();
  await page.waitForSelector('#appBuilderOverlay:not([hidden])', { timeout: 5000 });
  assert((await page.locator('#appBuilderTitle').textContent()).includes('Конструктор приложения'), 'builder title');
  assert(await page.locator('#appBuilderPalette button').count() >= 8, 'palette blocks missing');
  await page.locator('#appBuilderPalette button', { hasText: 'Таблица' }).click();
  await page.locator('#appBuilderPalette button', { hasText: 'Кнопка' }).click();
  assert((await page.locator('#appBuilderBlocks .builder-block').count()) >= 4, 'added blocks missing');
  const previewText = await page.locator('#appBuilderPreview').innerText();
  assert(previewText.includes('Новое приложение'), 'preview did not render heading');
  assert(previewText.includes('Таблица') || previewText.includes('Колонка 1'), 'preview did not render table');
  // Window layout checkboxes must change the preview.
  await page.locator('#appBuilderSidebar').check();
  await page.waitForSelector('#appBuilderPreviewSidebar:not([hidden])', { timeout: 3000 });
  await page.locator('#appBuilderChat').check();
  await page.waitForSelector('#appBuilderPreviewChat:not([hidden])', { timeout: 3000 });
  await page.locator('#appBuilderChat').uncheck();
  await page.waitForSelector('#appBuilderPreviewChat', { state: 'hidden', timeout: 3000 });
  // Sidebar has its own editable block list and preview surface.
  await page.locator('#appBuilderTargetSidebar').click();
  await page.locator('#appBuilderPalette button', { hasText: 'Текст' }).click();
  const sidebarText = await page.locator('#appBuilderPreviewSidebarBody').innerText();
  assert(sidebarText.includes('Текст'), 'sidebar blocks did not render in preview');
  // A missing/not-yet-loaded A2UI global must recover through the lazy loader.
  await page.evaluate(() => { delete window.A2UI; });
  await page.locator('#appBuilderTargetApp').click();
  await page.waitForFunction(() => document.querySelector('#appBuilderPreview')?.innerText.includes('Новое приложение'), null, { timeout: 5000 });
  assert(await page.evaluate(() => !!window.A2UI), 'A2UI lazy loader did not restore A2UI');
  // Re-edit path: selecting an installed app loads its blueprint from settings.
  await page.locator('#appBuilderApp').selectOption('a-ui-demo');
  await page.waitForFunction(() => document.querySelector('#appBuilderName')?.value === 'ui-demo', null, { timeout: 5000 });
  assert((await page.locator('#appBuilderPreview').innerText()).includes('Demo blueprint'), 'existing blueprint did not load');
  assert((await page.locator('#appBuilderCreate').textContent()).includes('Обновить'), 'update button label missing');
  await page.locator('#appBuilderApp').selectOption('');
  assert(await page.locator('#appBuilderGoal').getAttribute('rows') === '4', 'goal field must be four rows high');
  assert(await page.locator('#appBuilderDescription').count() === 1, 'model description field missing');
  await page.locator('#appBuilderName').fill('notes-builder-test');
  await page.locator('#appBuilderGoal').fill('Create a notes application for the builder test');
  await page.locator('#appBuilderDescription').fill('Prefer a compact dashboard with a refresh action');
  await page.locator('#appBuilderAccess').selectOption('full');
  await page.locator('#appBuilderModel').selectOption('deepseek');
  await page.click('#appBuilderTargetWidget');
  await page.locator('#appBuilderPalette').getByRole('button', { name: 'Текст' }).click();
  await page.locator('#appBuilderCreate').click();
  await page.waitForSelector('#appBuilderOverlay', { state: 'hidden', timeout: 5000 });
  await page.waitForFunction(() => {
    const thread = document.querySelector('.agent-window[data-agent-id="a-app-manager"] .agent-window-thread');
    return thread && thread.textContent.includes('Визуальный черновик');
  }, null, { timeout: 5000 });
  const threadText = await win.locator('.agent-window-thread').innerText();
  assert(threadText.includes('"protocol": "a2ui/1.0"'), 'blueprint prompt missing protocol');
  assert(threadText.includes('"blueprint"'), 'blueprint prompt missing blueprint');
  assert(threadText.includes('"app_manager_context": "Prefer a compact dashboard with a refresh action"'), 'app-manager context missing from handoff');
  assert(threadText.includes('Дополнительный контекст для app-manager (не для модели приложения):'), 'explicit app-manager context line missing from prompt');
  assert(!threadText.includes('"description": "Prefer'), 'builder context must not be persisted in blueprint');
  assert(threadText.includes('"access": "full"'), 'application access level missing from handoff');
  assert(threadText.includes('"model": {\n    "profile": "deepseek"'), 'application model missing from handoff');
  assert(threadText.includes('"widget_messages"'), 'right-dock widget surface missing from handoff');
  assert(errors.length === 0, 'page errors: ' + errors.join('; '));
  console.log(JSON.stringify({ builder: true, palette: true, preview: true, handoff: true, pageErrors: 0 }));
  await browser.close();
})().catch((error) => {
  console.error('app_builder_check: FAIL:', error.message);
  process.exit(1);
});
