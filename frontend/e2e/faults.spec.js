// The network failures of the chaos mode, chosen in the form of a rule, then met by a page and by another client. What
// each one writes before it closes the connection is judged by src/server/faults/tests.rs.
import { test, expect } from './fixtures.mjs';

const BASE = 'http://localhost:7342';

test('a rule closes the connection where its form says, and the log says so', async ({ page, request }) => {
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
      rules: [
        {
          name: 'payment',
          method: 'GET',
          sub_path: null,
          action: 'mock',
          script: null,
          conditions: { all_of: [], any_of: [] },
          response: { status: 200, headers: [], body: [{ type: 'Template', template: '0123456789' }] },
        },
      ],
    },
  });
  expect(created.status()).toBe(201);
  const open = async () => {
    await page.goto('/');
    await page.getByTestId('service-group-header-ungrouped').click();
    await page.getByTestId('service-card-configure-button-bank').click();
    await page.getByTestId('rule-list-edit-button-payment').click();
  };
  const save = async () => {
    await page.getByTestId('rule-form-submit-button').click();
    await expect(page.getByTestId('rule-form-submit-button')).toBeHidden();
  };
  const url = `${BASE}/bank`;
  // As a page of the application would: what `fetch` gives, then the text of the body.
  const fetched = () =>
    page.evaluate(async (address) => {
      const response = await fetch(address).catch(() => null);
      if (!response) return 'no response';
      return response.text().catch(() => `${response.status}, then an error`);
    }, url);

  await open();
  await page.getByTestId('toggle-switch-chaos').click();
  await page.getByTestId('rule-form-chaos-fault-select').selectOption('NoResponse');
  await expect(page.getByTestId('rule-form-chaos-error-rate-input')).toHaveValue('1');
  await expect(page.getByTestId('rule-form-chaos-error-status-input')).toHaveCount(0);
  await save();
  expect(await fetched()).toBe('no response');
  await expect(request.get(url)).rejects.toThrow();

  await open();
  await page.getByTestId('rule-form-chaos-fault-select').selectOption('MidBody');
  await save();
  expect(await fetched()).toBe('200, then an error');
  await page.getByTestId('app-nav-logs-button').click();
  await page
    .getByRole('button', { name: /Show the details of the request/ })
    .first()
    .click();
  await expect(page.getByTestId('request-log-fault')).toHaveText('connection closed halfway through the body');

  await open();
  await page.getByTestId('rule-form-chaos-fault-select').selectOption('');
  await page.getByTestId('rule-form-chaos-error-rate-input').fill('0');
  await page.getByTestId('rule-form-chaos-speed-input').fill('20');
  await page.getByTestId('rule-form-chaos-limit-calls-input').fill('1');
  await save();
  const started = Date.now();
  expect(await fetched()).toBe('0123456789');
  expect(Date.now() - started).toBeGreaterThanOrEqual(490);
  const refused = await request.get(url);
  expect([refused.status(), Number(refused.headers()['retry-after']) > 0]).toEqual([429, true]);
  const saved = await (await request.get(`${BASE}/api/services/bank`)).json();
  expect(saved.rules[0].response.chaos).toMatchObject({ bytes_per_second: 20, limit: { calls: 1, seconds: 60 } });
});
