// A situation of a group: gathered from the scenarios of two services, switched from the home screen, left from
// another one, while a run of tests keeps its own. Every case is judged by src/server/situations/tests.rs.
import { test, expect } from './fixtures.mjs';
import { docsScreenshot } from './docs-screenshot.js';

const BASE = 'http://localhost:7342';

const answer = (status, body) => ({ status, headers: [], body: [{ type: 'Template', template: body }] });
const service = (name, rule, usual, scenarios) => ({
  name,
  listen_path: '',
  real_target_url: '',
  is_mocked: true,
  rewrite_directory_urls: false,
  group_name: 'Shops',
  wsdl_mode: 'auto',
  rules: [
    {
      name: rule,
      method: 'GET',
      sub_path: `/${rule}`,
      action: 'mock',
      script: null,
      conditions: { all_of: [], any_of: [] },
      response: usual,
      scenarios: Object.entries(scenarios).map(([name, response]) => ({ name, response })),
    },
  ],
});

test('one click changes two services, and leaves alone a run of tests that names its own', async ({
  page,
  request,
}) => {
  test.setTimeout(60_000);
  await request.delete(`${BASE}/api/config/reset`);
  const post = async (path, data) => expect((await request.post(`${BASE}${path}`, { data })).status()).toBe(201);
  await post('/api/groups', { name: 'Shops', code: 'shops', admins: [], members: [] });
  const paid = { refused: answer(402, 'refused'), unavailable: answer(503, 'down') };
  await post('/api/services', service('bank', 'payment', answer(200, 'paid'), paid));
  await post('/api/services', service('orders', 'order', answer(200, 'open'), { waiting: answer(202, 'waiting') }));

  await page.goto('/');
  await page.getByTestId('app-nav-groups-button').click();
  await page.getByTestId('group-manager-manage-button-Shops').click();
  await page.getByTestId('group-manager-situations').locator('summary').click();
  await page.getByTestId('situation-add-button').click();
  await expect(page.getByTestId('situation-name-0')).toBeFocused();
  await page.keyboard.type('bank-down');
  await page.getByTestId('situation-0-bank-payment').selectOption('unavailable');
  await page.getByTestId('situation-0-orders-order').selectOption('waiting');
  await page.getByTestId('situation-add-button').click();
  await page.getByTestId('situation-name-1').fill('card-refused');
  await page.getByTestId('situation-1-bank-payment').selectOption('refused');
  await page.setViewportSize({ width: 1280, height: 1000 });
  await docsScreenshot(page, 'situations-form.png', '[data-testid="group-manager-situations"]');
  await page.getByTestId('situation-save-button').click();

  const run = async (headers) =>
    Promise.all(
      ['bank/payment', 'orders/order'].map(async (path) =>
        (await request.get(`${BASE}/shops/${path}`, { headers })).status(),
      ),
    );
  await page.getByTestId('group-manager-back-button').click();
  expect(await run()).toEqual([200, 200]);
  await page.getByTestId('situation-button-Shops-bank-down').click();
  await expect(page.getByTestId('situation-button-Shops-bank-down')).toHaveAttribute('aria-pressed', 'true');
  // The notification that says the save.
  await expect(page.locator('.notification')).toHaveCount(0, { timeout: 10_000 });
  await docsScreenshot(page, 'situations-bar.png', '[data-testid="situation-bar-Shops"]');
  const [usual, own, none] = await Promise.all([
    run(),
    run({ 'X-Mimicway-Situation': 'card-refused' }),
    run({ 'X-Mimicway-Situation': 'none' }),
  ]);
  expect(usual).toEqual([503, 202]);
  expect(own).toEqual([402, 200]);
  expect(none).toEqual([200, 200]);

  await page.getByTestId('app-nav-logs-button').click();
  await page.setViewportSize({ width: 320, height: 740 });
  await expect(page.getByTestId('situation-bar-Shops')).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(320);
  await page.getByTestId('situation-button-Shops-').click();
  await expect(page.getByTestId('situation-bar-Shops')).toHaveCount(0);
  expect(await run()).toEqual([200, 200]);
});
