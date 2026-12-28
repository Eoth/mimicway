// A rule that answers "accepted", then calls back the address the request gave: written in its form, received by a
// server of the test, then read in the request log. Every case of the server is judged by
// src/server/callbacks/tests.rs.
import http from 'node:http';
import { test, expect } from './fixtures.mjs';
import { docsScreenshot } from './docs-screenshot.js';

const BASE = 'http://localhost:7342';

test('a rule calls back the address of the request, with its values', async ({ page, request }) => {
  // Many screens, each judged for its accessibility in two themes and two languages.
  test.setTimeout(45_000);
  const received = [];
  const application = http.createServer(async (req, res) => {
    const body = await Array.fromAsync(req);
    received.push({ line: `${req.method} ${req.url}`, headers: req.headers, body: Buffer.concat(body).toString() });
    res.writeHead(204).end();
  });
  await new Promise((resolve) => application.listen(0, '127.0.0.1', resolve));
  const address = `http://127.0.0.1:${application.address().port}`;
  await request.delete(`${BASE}/api/config/reset`);
  const created = await request.post(`${BASE}/api/services`, {
    data: {
      name: 'pay',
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
  await page.getByTestId('service-card-configure-button-pay').click();
  await page.getByTestId('rule-list-add-button').click();
  await page.getByTestId('rule-form-name-input').fill('payment');
  await page.getByTestId('rule-form-method-select').selectOption('POST');
  await page.getByTestId('rule-form-mode-button-text').click();
  await page.getByTestId('rule-form-callbacks').locator('summary').click();
  await page.getByTestId('rule-form-callback-add-button').click();
  await expect(page.getByTestId('rule-form-callback-url-0')).toBeFocused();
  await page.keyboard.type('localhost/paid');
  await page.getByTestId('rule-form-callback-delay-0').fill('300');
  await page.getByTestId('rule-form-callback-headers-0').fill('X-Event: payment.paid');
  await page.getByTestId('rule-form-callback-body-0').fill('{"id": "{{body.id}}", "status": "paid"}');
  // Folded, the section opens again on the address it refuses.
  await page.getByTestId('rule-form-callbacks').locator('summary').click();
  await page.getByTestId('rule-form-submit-button').click();
  await expect(page.getByTestId('rule-form-callback-url-0')).toBeVisible();
  await page.getByTestId('rule-form-callback-url-0').fill('{{body.callback_url}}');
  await page.setViewportSize({ width: 1280, height: 1100 });
  await docsScreenshot(page, 'callbacks-form.png', '[data-testid="rule-form-callbacks"]');
  // The second one is written: it also tells the judge of the system calls where this suite connects.
  await page.getByTestId('rule-form-callback-add-button').click();
  await page.getByTestId('rule-form-callback-url-1').fill(`${address}/audit`);
  await page.getByTestId('rule-form-submit-button').click();
  await expect(page.getByText('Mimicway then calls POST {{body.callback_url}} and POST')).toBeVisible();

  const data = { id: 'p-42', callback_url: `${address}/hooks/paid` };
  const answer = await request.post(`${BASE}/pay`, { data });
  expect(answer.status()).toBe(200);
  await expect.poll(() => received.map(({ line }) => line)).toEqual(['POST /hooks/paid', 'POST /audit']);
  expect(received[0].body).toBe('{"id": "p-42", "status": "paid"}');
  expect(received[0].headers).toMatchObject({ 'x-event': 'payment.paid', 'content-type': 'application/json' });

  await page.goto('/');
  await page.getByTestId('app-nav-logs-button').click();
  await page.getByTestId('request-log-filter-mode').selectOption('callback');
  await expect(page.getByTestId('request-log-row-1')).toContainText(`${address}/hooks/paid`);
  await page.getByTestId('request-log-detail-button-1').click();
  await expect(page.getByTestId('request-log-callback-body')).toHaveText('{"id": "p-42", "status": "paid"}');
  application.close();
});
