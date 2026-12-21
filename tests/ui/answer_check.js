const { chromium } = require('playwright');

(async () => {
  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const errors = [];
  page.on('pageerror', (e) => errors.push(String(e)));
  await page.goto('http://127.0.0.1:18124/?lang=ru', { waitUntil: 'networkidle' });
  await page.waitForSelector('.agent-window[data-agent-id="a-assistant"]', { timeout: 5000 });
  const win = page.locator('.agent-window[data-agent-id="a-assistant"]');
  const input = win.locator('.agent-window-input');
  const thread = win.locator('.agent-window-thread');

  // The agent asks through ask_user: the busy composer stays disabled, but the
  // question card must offer its own answer controls.
  await input.fill('question please');
  await input.press('Enter');
  const card = win.locator('.question-card');
  await card.waitFor({ state: 'visible', timeout: 5000 });
  const questionText = await card.locator('.approval-target').innerText();
  const optionLabels = await card.locator('.approval-actions button').allInnerTexts();

  const optionReply = page.waitForRequest((r) =>
    r.url().includes('/api/answer') && r.method() === 'POST');
  await card.locator('.approval-actions button', { hasText: 'Да' }).click();
  const optionBody = JSON.parse((await optionReply).postData() || '{}');
  await win.locator('.banner.info').waitFor({ state: 'visible', timeout: 5000 });
  const optionBanner = await win.locator('.banner.info').innerText();

  // A second question answered with free text.
  await input.fill('question again');
  await input.press('Enter');
  const card2 = win.locator('.question-card');
  await card2.waitFor({ state: 'visible', timeout: 5000 });
  const typedReply = page.waitForRequest((r) =>
    r.url().includes('/api/answer') && r.method() === 'POST');
  await card2.locator('.question-input').fill('Создавать файловый менеджер');
  await card2.locator('button.primary').click();
  const typedBody = JSON.parse((await typedReply).postData() || '{}');
  await win.locator('.banner.info').waitFor({ state: 'visible', timeout: 5000 });

  const userBubbles = await thread.locator('.msg.user .bubble').allInnerTexts();
  const result = { questionText, optionLabels, optionBody, typedBody, userBubbles, optionBanner, pageErrors: errors };
  console.log(JSON.stringify(result));

  await browser.close();
  const ok = questionText.includes('Создавать файловый менеджер?')
    && optionLabels.length === 2
    && optionBody.session === 's-ui-question'
    && optionBody.agent === 'a-assistant'
    && optionBody.answer === 'Да'
    && typedBody.session === 's-ui-question'
    && typedBody.answer === 'Создавать файловый менеджер'
    && userBubbles.includes('Да')
    && userBubbles.includes('Создавать файловый менеджер')
    && optionBanner.includes('Ответ отправлен агенту')
    && errors.length === 0;
  if (!ok) process.exit(1);
})();
