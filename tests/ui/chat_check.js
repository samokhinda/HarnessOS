const { chromium } = require('playwright');
const path = require('path');

(async () => {
  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const errors = [];
  page.on('pageerror', (e) => errors.push(String(e)));
  await page.goto('http://127.0.0.1:18094/', { waitUntil: 'networkidle' });
  await page.waitForSelector('.agent-window[data-agent-id="a-assistant"]', { timeout: 5000 });
  const win = page.locator('.agent-window[data-agent-id="a-assistant"]');
  const input = win.locator('.agent-window-input');
  const history = win.locator('.agent-window-thread');

  // The window opens on the same greeting as the (removed) Chat tab.
  assertGreeting(await win.locator('.agent-window-chat-empty').innerText());
  await input.fill('Привет');
  await input.press('Enter');
  await page.waitForFunction(() => {
    const w = document.querySelector('.agent-window[data-agent-id="a-assistant"]');
    const b = w && w.querySelector('.agent-window-thread .msg.assistant .bubble');
    return b && b.textContent.includes('Привет');
  }, null, { timeout: 5000 });
  const user = await history.locator('.msg.user .bubble').first().innerText();
  const assistant = await history.locator('.msg.assistant .bubble').first().innerText();
  await page.screenshot({ path: path.join(__dirname, 'screenshots/chat-1440x900.png'), fullPage: false });

  // A second streaming turn replaces the greeting and appends a new answer.
  await input.fill('reason please');
  await input.press('Enter');
  await page.waitForFunction(() => {
    const w = document.querySelector('.agent-window[data-agent-id="a-assistant"]');
    const bubbles = w ? [...w.querySelectorAll('.agent-window-thread .msg.assistant .bubble')] : [];
    const last = bubbles[bubbles.length - 1];
    return last && last.textContent.includes('Готово: план ниже');
  }, null, { timeout: 5000 });
  const second = await history.locator('.msg.assistant .bubble').last().innerText();
  await page.waitForSelector('.agent-window[data-agent-id="a-assistant"] .agent-window-thread .agent-process', { timeout: 3000 });
  const process = history.locator('.agent-process').last();
  const processHead = await process.locator('.agent-process-head').innerText();
  if (!processHead.includes('Работа агента') && !processHead.includes('Agent activity')) {
    throw new Error('window process header missing: ' + processHead.slice(0, 120));
  }
  if (await process.getAttribute('data-expanded') !== '0') {
    throw new Error('agent process must default to collapsed');
  }
  await process.locator('.agent-process-head').click();
  const reasoningBody = await process.locator('.agent-process-reasoning').last().innerText();
  if (!reasoningBody.includes('Сначала разберу задачу')) {
    throw new Error('window reasoning body missing: ' + reasoningBody.slice(0, 120));
  }
  await process.locator('.agent-process-head').click();
  // Assistant answers render Markdown and tool calls stay inside the same
  // collapsed process row instead of adding lines to the transcript.
  await input.fill('markdown demo');
  await input.press('Enter');
  await page.waitForFunction(() => {
    const w = document.querySelector('.agent-window[data-agent-id="a-assistant"]');
    const bubbles = w ? [...w.querySelectorAll('.agent-window-thread .msg.assistant .bubble')] : [];
    const last = bubbles[bubbles.length - 1];
    return last && last.textContent.includes('MD-OK');
  }, null, { timeout: 5000 });
  const mdProcess = history.locator('.agent-process').last();
  if (await mdProcess.getAttribute('data-expanded') !== '0') {
    throw new Error('markdown turn process must start collapsed');
  }
  if (await history.locator(':scope > .tool').count() !== 0) {
    throw new Error('tool calls must not be appended directly to the transcript');
  }
  if (await mdProcess.locator('.tool').count() < 1) {
    throw new Error('markdown turn tool call must live inside the process row');
  }
  await mdProcess.locator('.agent-process-head').click();
  if (!await mdProcess.locator('.tool').first().isVisible()) {
    throw new Error('expanded process must show its tool call');
  }
  const emptyAssistants = await history.locator('.msg.assistant').evaluateAll(rows => rows.filter(row => {
    const bubble = row.querySelector('.bubble');
    return !bubble || !(bubble.textContent || '').trim();
  }).length);
  if (emptyAssistants !== 0) throw new Error('empty assistant rows/H avatars found: ' + emptyAssistants);
  const mdBubble = history.locator('.msg.assistant .bubble').last();
  for (const selector of ['strong', 'code', 'ul li', 'table td', 'a[href="https://example.com/"]']) {
    if (await mdBubble.locator(selector).count() < 1) {
      throw new Error('markdown element missing: ' + selector);
    }
  }

  await page.click('[data-view-target="system"]');
  const systemVisible = await page.locator('#systemView').isVisible();
  await page.click('[data-view-target="desktop"]');
  const desktopVisible = await page.locator('#desktopView').isVisible();
  const windowVisible = await win.isVisible();
  const result = { user, assistant, second, systemVisible, desktopVisible, windowVisible, pageErrors: errors };
  console.log(JSON.stringify(result));
  await browser.close();
  const ok = user === 'Привет' && assistant.includes('Привет') && second.includes('Готово: план ниже')
    && systemVisible && desktopVisible && windowVisible && errors.length === 0;
  if (!ok) process.exit(1);

  function assertGreeting(text) {
    if (!text.includes('Агент готов к работе') && !text.includes('Agent is ready')) {
      throw new Error('assistant window is missing the greeting: ' + text.slice(0, 120));
    }
  }
})();
