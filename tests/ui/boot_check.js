// Boot splash gate: the branded first screen stays until the local model self
// test and the default model profiles are ready, then reveals the desktop.
const { chromium } = require('playwright');

const url = process.argv[2] || 'http://127.0.0.1:18151/?lang=ru';
const assert = (cond, message) => { if (!cond) throw new Error(message); };

(async () => {
  const browser = await chromium.launch({ headless: true });
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const errors = [];
  page.on('pageerror', (error) => errors.push(String(error)));
  await page.goto(url, { waitUntil: 'domcontentloaded' });
  await page.waitForSelector('#bootSplash', { state: 'visible', timeout: 5000 });
  await page.waitForFunction(() => (document.querySelector('#bootStatus')?.textContent || '').includes('локальн'), null, { timeout: 5000 });

  const boot = await page.evaluate(() => ({
    visible: !document.querySelector('#bootSplash').hidden,
    mode: document.body.dataset.boot,
    status: document.querySelector('#bootStatus').textContent,
    percent: document.querySelector('#bootPercent').textContent,
    bar: document.querySelector('#bootBar').getAttribute('aria-valuenow'),
    meta: document.querySelector('#bootMeta').textContent,
    appVisibility: getComputedStyle(document.querySelector('.app')).visibility,
    wordmark: document.querySelector('.boot-wordmark').innerText.replace(/\s+/g, ''),
    tagline: document.querySelector('.boot-tagline').textContent,
  }));
  assert(boot.visible && boot.mode === 'loading', 'boot splash must be the first screen');
  assert(boot.appVisibility === 'hidden', 'application shell must stay hidden during boot');
  assert(boot.status.includes('локальн'), 'boot status does not report the local model: ' + boot.status);
  assert(parseInt(boot.percent, 10) < 100, 'boot must not finish before the model is ready: ' + boot.percent);
  assert(boot.bar === boot.percent.replace('%', ''), 'progressbar aria-valuenow does not match percent');
  assert(boot.wordmark === 'HarnessOS', 'boot wordmark is wrong: ' + boot.wordmark);
  assert(boot.tagline === 'AGENT-NATIVE OPERATING SYSTEM', 'boot tagline is wrong');
  assert(boot.meta.includes('kernel') && boot.meta.includes('slot A') && boot.meta.includes('audit OK'), 'boot meta line is incomplete: ' + boot.meta);

  await page.waitForFunction(() => document.body.dataset.boot === 'ready', null, { timeout: 15000 });
  assert(await page.locator('#bootSplash').isHidden(), 'boot splash did not hide after readiness');
  assert(await page.locator('#desktopView').isVisible(), 'desktop did not open after readiness');
  assert(await page.locator('.agent-window').count() > 0, 'running agent windows are missing after boot');
  const ready = await page.evaluate(() => ({
    percent: document.querySelector('#bootPercent').textContent,
    bar: document.querySelector('#bootBar').getAttribute('aria-valuenow'),
  }));
  assert(ready.percent === '100%' && ready.bar === '100', 'boot progress did not reach 100%: ' + JSON.stringify(ready));
  assert(errors.length === 0, 'page errors: ' + errors.join('; '));

  // A status request that never answers must not leave the splash stuck on
  // "Подключение…": it times out, reports a retry and recovers once the API is
  // reachable again.
  const stuck = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const stuckErrors = [];
  stuck.on('pageerror', (error) => stuckErrors.push(String(error)));
  let hang = true;
  await stuck.route('**/api/events', (route) => route.abort());
  await stuck.route('**/api/status*', async (route) => { if (hang) return; await route.continue(); });
  await stuck.goto(url, { waitUntil: 'domcontentloaded' });
  await stuck.waitForFunction(() => (document.querySelector('#bootStatus')?.textContent || '').includes('повторяем'), null, { timeout: 9000 });
  const retryState = await stuck.evaluate(() => ({
    mode: document.body.dataset.boot,
    status: document.querySelector('#bootStatus').textContent,
    visible: !document.querySelector('#bootSplash').hidden,
  }));
  assert(retryState.mode === 'loading' && retryState.visible, 'splash must stay visible while status is unreachable');
  assert(retryState.status.includes('повторяем'), 'timeout did not switch to retry status: ' + retryState.status);
  hang = false;
  await stuck.waitForFunction(() => document.body.dataset.boot === 'ready', null, { timeout: 15000 });
  assert(await stuck.locator('#desktopView').isVisible(), 'desktop did not open after status recovered');
  assert(stuckErrors.length === 0, 'stuck-page errors: ' + stuckErrors.join('; '));
  await stuck.close();

  // Some WebViews ignore AbortSignal while a response is pending. The boot
  // deadline must still move the splash to the retry state via Promise.race.
  const stubborn = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const stubbornErrors = [];
  stubborn.on('pageerror', (error) => stubbornErrors.push(String(error)));
  await stubborn.addInitScript(() => {
    const realFetch = window.fetch.bind(window);
    window.__hangHarnessStatus = true;
    window.fetch = (input, init) => {
      if (window.__hangHarnessStatus && String(input).includes('/api/status')) {
        return new Promise(() => {});
      }
      return realFetch(input, init);
    };
  });
  await stubborn.route('**/api/events', (route) => route.abort());
  await stubborn.goto(url, { waitUntil: 'domcontentloaded' });
  await stubborn.waitForFunction(() => (document.querySelector('#bootStatus')?.textContent || '').includes('повторяем'), null, { timeout: 9000 });
  await stubborn.evaluate(() => { window.__hangHarnessStatus = false; });
  await stubborn.waitForFunction(() => document.body.dataset.boot === 'ready', null, { timeout: 15000 });
  assert(await stubborn.locator('#desktopView').isVisible(), 'desktop did not open after a fetch that ignores abort recovered');
  assert(stubbornErrors.length === 0, 'stubborn-page errors: ' + stubbornErrors.join('; '));
  await stubborn.close();

  console.log(JSON.stringify({ boot: 'splash', status: 'local-model', desktop: 'after-ready', timeoutRetry: 'ok', ignoredAbort: 'ok', progress: ready.percent, pageErrors: errors.length }));
  await browser.close();
})().catch((error) => {
  console.error('boot_check: FAIL:', error.message);
  process.exit(1);
});
