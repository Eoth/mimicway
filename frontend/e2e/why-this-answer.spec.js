// "Why this answer", on a line of the request log: from a real call with a wrong parameter to the nearest rule and the
// condition that failed, in English and in French; then the report copied there, pasted in the rule tester of an
// instance that never saw the service, which gives the same verdict. The words of each verdict are checked by
// src/tests/AnswerExplanation.test.js, the choice of the nearest rule by src/engine/explanation/tests.rs.
import { test, expect } from './fixtures.mjs';
import { docsScreenshot } from './docs-screenshot.js';

const ROOT = 'http://localhost:7342';
const API = `${ROOT}/api`;
const SECRET = 'Bearer s3cret-of-the-caller';

const eq = (type, key, value) => ({ source: { type, key }, operator: { type: 'Eq', value } });
const rule = (name, method, all_of, body) => ({
  name,
  method,
  sub_path: '/users/{id}',
  action: 'mock',
  script: null,
  conditions: { all_of, any_of: [] },
  response: {
    status: 200,
    headers: [{ name: 'Set-Cookie', value: 'session=s3cret-of-the-rule' }],
    body: [{ type: 'Literal', value: body }],
    chaos: null,
  },
});
const service = {
  name: 'shop',
  listen_path: '',
  real_target_url: '',
  is_mocked: true,
  rewrite_directory_urls: false,
  group_name: null,
  wsdl_mode: 'auto',
  rules: [
    rule('delete-user', 'DELETE', [], 'gone'),
    rule(
      'vip-user',
      'GET',
      [eq('QueryParam', 'plan', 'vip'), eq('Header', 'Authorization', SECRET)],
      '{"discount":20}',
    ),
  ],
};
const other = { ...service, name: 'elsewhere', rules: [rule('any', 'GET', [], '{}')] };

test.describe('Why this answer', () => {
  test.beforeEach(async ({ page, request }) => {
    await request.delete(`${API}/config/reset`);
    await request.delete(`${API}/logs`);
    expect((await request.post(`${API}/services`, { data: service })).ok()).toBe(true);
    const headers = { Authorization: SECRET };
    expect((await request.get(`${ROOT}/shop/users/7?plan=vip`, { headers })).status()).toBe(200);
    expect((await request.get(`${ROOT}/shop/users/7?plan=free`, { headers })).status()).toBe(404);
    await page.goto('/');
  });

  test('names the nearest rule and the condition that failed, in both languages', async ({ page }) => {
    await page.getByTestId('app-nav-logs-button').click();
    await page.getByTestId('request-log-detail-button-0').click();
    await page.getByTestId('request-log-why-button').click();
    const why = page.getByTestId('answer-explanation');
    await expect(why).toContainText('The nearest is "vip-user"');
    await expect(why).toContainText('When GET /shop/users/{id} is called with query parameter "plan" equal to "vip"');
    await expect(why.locator('.check-failed')).toHaveText(/Query parameter "plan" = "vip"\s*value found: free/);
    await expect(why.locator('.check-unknown')).toContainText('the log does not keep the value of this header');
    // The panel shows by itself in the window that holds it.
    await expect(page.getByTestId('report-copy-button')).toBeInViewport({ ratio: 1 });
    await docsScreenshot(page, 'request-log-why.png', '[data-testid="report-copy-button"]');

    await page.getByTestId('app-language-select').selectOption('fr', { force: true });
    await expect(why).toContainText('La plus proche est «\u00a0vip-user\u00a0»');
    await expect(why.locator('.check-failed')).toHaveText(
      /Paramètre de requête «\splan\s» = «\svip\s»\s*valeur trouvée\s: free/,
    );
    await page.getByTestId('app-language-select').selectOption('en', { force: true });

    await page.getByTestId('request-log-detail-modal-close-button').click();
    await page.getByTestId('request-log-detail-button-1').click();
    await page.getByTestId('request-log-why-button').click();
    await expect(why).toContainText('The rule "vip-user" answered');
    await expect(why.locator('.check-failed')).toHaveCount(0);
  });

  test('reads each rule of a service as a sentence', async ({ page }) => {
    await page.getByTestId('service-group-header-ungrouped').click();
    await page.getByTestId('service-card-configure-button-shop').click();
    await expect(page.getByTestId('rule-list-sentence-delete-user')).toHaveText(
      'When DELETE /shop/users/{id} is called, answer 200 with gone.',
    );
    await expect(page.getByTestId('rule-list-sentence-vip-user')).toContainText('answer 200 with {"discount":20}');
  });

  test('copies a report without a secret, that another instance replays with the same verdict', async ({
    page,
    context,
    request,
  }) => {
    await context.grantPermissions(['clipboard-read', 'clipboard-write'], { origin: ROOT });
    await page.getByTestId('app-nav-logs-button').click();
    await page.getByTestId('request-log-detail-button-0').click();
    await page.getByTestId('request-log-why-button').click();
    await page.getByTestId('report-copy-button').click();
    await expect(page.getByTestId('answer-explanation')).toContainText('Report copied');
    const verdict = page.getByTestId('rule-verdict');
    const before = (await verdict.innerText()).split('\n').filter((line) => !/Path/.test(line));
    const report = await page.evaluate(() => navigator.clipboard.readText());
    expect(report).toContain('/shop/users/7');
    expect(report).toMatch(/^Version: \d+\.\d+/m);
    expect(report).not.toContain('s3cret');

    // Neither the service nor the call is there any more: the report alone holds the case.
    await request.delete(`${API}/config/reset`);
    expect((await request.post(`${API}/services`, { data: other })).ok()).toBe(true);
    await page.goto('/');
    await page.getByTestId('service-group-header-ungrouped').click();
    await page.getByTestId('service-card-configure-button-elsewhere').click();
    await page.getByTestId('rule-list-edit-button-any').click();
    await page.getByTestId('rule-tester-report-toggle').click();
    await page.getByTestId('report-replay-input').fill(`The mock is wrong:\n${report}\nThanks`);
    await expect(page.getByTestId('report-replay-verdict')).toHaveText('✗ This rule would not match this request');
    const after = (await verdict.innerText()).split('\n').filter((line) => !/Path/.test(line));
    expect(after).toEqual(before);
    await page.getByTestId('report-replay-input').fill('no report');
    await expect(page.getByTestId('report-replay-error')).toBeVisible();
  });
});
