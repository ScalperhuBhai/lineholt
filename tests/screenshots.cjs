// Capture the reviewer tour from the running local Docker application.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');

const base = new URL(process.env.LINEHOLT_URL || 'http://localhost:8080/terminal/');
const destination = process.env.LINEHOLT_SCREENSHOTS || path.join('artifacts', 'screenshots');

async function openScreen(page, hash, screen) {
  const target = new URL(base.href);
  target.hash = hash;
  await page.goto(target.href, { waitUntil: 'domcontentloaded' });
  await page.locator(`[data-screen="${screen}"]`).waitFor();
  await page.evaluate(() => document.fonts.ready);
}

async function save(page, name) {
  await page.evaluate(() => window.scrollTo({ top: 0, behavior: 'instant' }));
  await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth),
    `Horizontal overflow on ${name}`);
  await page.screenshot({ path: path.join(destination, `${name}.png`),
    fullPage: true, animations: 'disabled', caret: 'hide' });
}

async function confirm(page, route) {
  const wait = page.waitForResponse(response =>
    new URL(response.url()).pathname === route && response.request().method() === 'POST');
  await page.locator('dialog [data-act="confirm"]').click();
  const response = await wait;
  assert.equal(response.status(), 200, `Confirmation failed for ${route}`);
  await page.locator('dialog[open]').waitFor({ state: 'hidden' });
  return response.json();
}

async function buy(page, quantity, actionRoute) {
  const form = page.locator('#order-form');
  await form.locator('#price').fill('42');
  await form.locator('#quantity').fill(String(quantity));
  await form.locator('[type="submit"]').click();
  return confirm(page, actionRoute);
}

async function capture(browser, device, viewport) {
  const context = await browser.newContext({ viewport, deviceScaleFactor: 1, hasTouch: device === 'phone',
    isMobile: device === 'phone', timezoneId: 'UTC', locale: 'en-US', reducedMotion: 'reduce',
    serviceWorkers: 'block' });
  const external = new Set();
  const errors = [];
  try {
    // The Docker application and its map, fonts, and evidence must all work without outside services.
    await context.route('**/*', route => {
      const url = new URL(route.request().url());
      if (url.origin === base.origin || ['data:', 'blob:'].includes(url.protocol)) return route.continue();
      external.add(url.origin);
      return route.abort();
    });
    const page = await context.newPage();
    page.setDefaultTimeout(15000);
    page.on('pageerror', error => errors.push(error.message));
    page.on('response', response => {
      if (response.status() >= 400) errors.push(`HTTP ${response.status()} ${new URL(response.url()).pathname}`);
    });
    await openScreen(page, 'market', 'market');
    await page.locator('.book-row').first().waitFor();
    const trade = await buy(page, 100, '/api/featured/action');
    assert.equal(trade.account.positions.yes, 80);
    assert.equal(trade.orders[0].remaining, 20);
    await page.getByRole('button', { name: 'Depth', exact: true }).click();
    await save(page, `trading-${device}`);

    await openScreen(page, 'placement', 'placement');
    const form = page.locator('#bid-form');
    await form.locator('[name="amount"]').fill('300000');
    await form.locator('[name="rate"]').fill('3.50');
    await form.locator('[type="submit"]').click();
    const placement = await confirm(page, '/api/action');
    assert.equal(placement.placement.premium, 32500);
    await page.getByText('Fully indicated', { exact: true }).first().waitFor();
    await save(page, `placement-${device}`);

    await openScreen(page, 'mesa', 'mesa');
    await buy(page, 10, '/api/action');
    await openScreen(page, 'evidence', 'evidence');
    await page.locator('[data-act="scenario"][data-result="void"]').click();
    const settled = await confirm(page, '/api/action');
    assert.equal(settled.market.result, 'void');
    assert.equal(settled.account.available, 1000080);
    const map = page.locator('lineholt-fire-map');
    await map.waitFor();
    const raster = map.locator('.viewport image.raster');
    await raster.waitFor({ state: 'attached' });
    await raster.evaluate(async node => {
      const image = new Image();
      image.src = node.getAttribute('href');
      await image.decode();
    });
    await page.locator('[data-act="verify-archive"]').click();
    await page.locator('#archive-status.verified').waitFor();
    await save(page, `evidence-${device}`);
    assert.deepEqual([...external], [], 'The demo requested an external runtime dependency.');
    assert.deepEqual(errors, [], 'Browser errors or missing local assets.');
    console.log(`${device}: trading, fully indicated placement and verified evidence captured from ${base.origin}.`);
  } finally {
    await context.close();
  }
}

async function main() {
  fs.mkdirSync(destination, { recursive: true });
  const browser = await chromium.launch({ headless: true,
    executablePath: process.env.LINEHOLT_CHROME || undefined });
  try {
    await capture(browser, 'desktop', { width: 1440, height: 1000 });
    await capture(browser, 'phone', { width: 390, height: 844 });
  } finally {
    await browser.close();
  }
}

main().catch(error => { console.error(error); process.exitCode = 1; });
