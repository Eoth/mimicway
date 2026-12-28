// The time of the responses, set for a service in its form, then said by a request. Every text that says a time, and
// every place that reads it, is judged by src/engine/clock/tests.rs.
import { test, expect } from './fixtures.mjs';

const BASE = 'http://localhost:7342';

test('a service answers at the time its form says, and a request at its own', async ({ page, request }) => {
  await request.delete(`${BASE}/api/config/reset`);
  const created = await request.post(`${BASE}/api/services`, {
    data: {
      name: 'calendar',
      listen_path: '',
      real_target_url: '',
      is_mocked: true,
      rewrite_directory_urls: false,
      group_name: null,
      wsdl_mode: 'auto',
      rules: [
        {
          name: 'now',
          method: 'GET',
          sub_path: null,
          action: 'mock',
          script: 'date_future(1)',
          conditions: { all_of: [], any_of: [] },
          response: { status: 200, headers: [], body: [{ type: 'Template', template: '{{now_iso}} {{script}}' }] },
        },
      ],
    },
  });
  expect(created.status()).toBe(201);
  await page.goto('/');
  await page.getByTestId('service-group-header-ungrouped').click();
  await page.getByTestId('service-card-configure-button-calendar').click();
  await page.getByTestId('service-detail-edit-button').click();
  const time = page.getByLabel('Time of the responses (optional)');
  await time.fill('tomorrow');
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.getByText('The time of the service cannot be read.').first()).toBeVisible();
  await time.fill('2024-02-29T23:59:59Z');
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.getByText('2024-02-29T23:59:59Z')).toBeVisible();

  const url = `${BASE}/calendar`;
  const text = async (headers) => (await request.get(url, { headers })).text();
  expect(await text()).toBe('2024-02-29T23:59:59Z 2024-03-01');
  expect(await text({ 'X-Mimicway-Time': '2026-12-31' })).toBe('2026-12-31T00:00:00Z 2027-01-01');
  expect((await request.get(url, { headers: { 'X-Mimicway-Time': 'soon' } })).status()).toBe(400);
  expect((await (await request.get(`${BASE}/api/services/calendar`)).json()).clock).toBe('2024-02-29T23:59:59Z');
});
