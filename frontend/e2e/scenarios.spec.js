// The scenarios of a rule: written beside its usual response, then asked for by two clients at the same time, by the
// three means a request has. Every case of the choice is judged by src/server/scenarios/tests.rs.
import { test, expect } from './fixtures.mjs';
import { docsScreenshot } from './docs-screenshot.js';

const BASE = 'http://localhost:7342';

test('two clients get different scenarios of one rule at the same time', async ({ page, request }) => {
  await request.delete(`${BASE}/api/config/reset`);
  const created = await request.post(`${BASE}/api/services`, {
    data: {
      name: 'bank',
      listen_path: '',
      real_target_url: '',
      is_mocked: true,
      rewrite_directory_urls: false,
      group_name: null,
      wsdl_mode: 'auto',
      rules: [],
    },
  });
  expect(created.status()).toBe(201);
  await page.goto('/');
  await page.getByTestId('service-group-header-ungrouped').click();
  await page.getByTestId('service-card-configure-button-bank').click();
  await page.getByTestId('rule-list-add-button').click();
  await page.getByTestId('rule-form-name-input').fill('payment');
  await page.getByTestId('rule-form-subpath-input').fill('/payments/{id}');
  await page.getByTestId('rule-form-mode-button-advanced').click();
  await page.getByTestId('rule-form-scenarios').locator('summary').click();
  await page.getByTestId('rule-form-scenario-add-button').click();
  await expect(page.getByTestId('rule-form-scenario-name-0')).toBeFocused();
  await page.keyboard.type('refused');
  await page.getByTestId('rule-form-scenario-status-0').fill('402');
  await page.getByTestId('rule-form-scenario-headers-0').fill('Content-Type: application/json');
  await page.getByTestId('rule-form-scenario-body-0').fill('{"payment": {{path.id}}, "refused": true}');
  await page.getByTestId('rule-form-scenario-add-button').click();
  await page.getByTestId('rule-form-scenario-name-1').fill('time out');
  await page.getByTestId('rule-form-scenario-status-1').fill('504');
  await page.getByTestId('rule-form-scenario-delay-1').fill('300');
  // Folded, the section opens again on the name it refuses.
  await page.getByTestId('rule-form-scenarios').locator('summary').click();
  await page.getByTestId('rule-form-submit-button').click();
  await expect(page.getByTestId('rule-form-scenario-name-1')).toBeVisible();
  await page.getByTestId('rule-form-scenario-name-1').fill('timeout');
  await page.setViewportSize({ width: 1280, height: 1000 });
  await docsScreenshot(page, 'scenarios-form.png', '[data-testid="rule-form-scenarios"]');
  await page.getByTestId('rule-form-submit-button').click();
  await expect(page.getByTestId('rule-list-scenarios-payment')).toHaveText('Scenarios: refused, timeout');

  const url = `${BASE}/bank/payments/7`;
  const [slow, refused, usual] = await Promise.all([
    request.get(url, { headers: { Cookie: 'mimicway-scenario=timeout' } }),
    request.get(url, { headers: { 'X-Mimicway-Scenario': 'refused' } }),
    request.get(url),
  ]);
  expect([slow.status(), refused.status(), usual.status()]).toEqual([504, 402, 200]);
  expect(await refused.json()).toEqual({ payment: 7, refused: true });
  expect((await request.get(`${url}?mimicway-scenario=refused`)).status()).toBe(402);

  const saved = await (await request.get(`${BASE}/api/services/bank`)).json();
  expect(saved.rules[0].scenarios.map(({ name, response }) => [name, response.status])).toEqual([
    ['refused', 402],
    ['timeout', 504],
  ]);
  const [last] = await (await request.get(`${BASE}/api/logs?limit=1`)).json();
  expect(last.scenario).toBe('refused');

  await page.setViewportSize({ width: 360, height: 740 });
  await page.reload();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
});
