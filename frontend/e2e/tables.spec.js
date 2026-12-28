// A data table: a thousand customers pasted in the form of a service, one rule that answers with the row of the request
// and another one for the customers the table does not hold. What each request finds is judged by
// src/models/tables/tests.rs, the text of a table by src/tests/tables.test.js.
import { test, expect } from './fixtures.mjs';
import { docsScreenshot } from './docs-screenshot.js';

const BASE = 'http://localhost:7342';

test('a thousand customers answer with one rule', async ({ page, request }) => {
  test.setTimeout(45_000);
  await request.delete(`${BASE}/api/config/reset`);
  await page.goto('/');
  await page.getByTestId('app-add-service-button').click();
  await page.getByTestId('service-form-name-input').fill('shop');
  await page.getByTestId('toggle-switch-purely-mocked').click();
  await page.getByTestId('service-form-tables').locator('summary').click();
  await page.getByTestId('service-form-table-add-button').click();
  await expect(page.getByTestId('service-form-table-name-0')).toBeFocused();
  await page.getByTestId('service-form-table-name-0').fill('customers');
  const named = ['1;Ada;active;120', '2;Grace;active;75', '3;Linus;closed;0'];
  const others = Array.from({ length: 997 }, (_, i) => `${i + 4};Customer ${i + 4};active;${i}`);
  await page.getByTestId('service-form-table-text-0').fill(['id;name;status;balance', ...named, ...others].join('\n'));
  // The French texts take a few pixels more.
  await page.getByTestId('service-form-tables').evaluate((block) => block.scrollIntoView({ block: 'center' }));
  await docsScreenshot(page, 'tables-form.png', '[data-testid="service-form-tables"]');
  await page.getByTestId('service-form-submit-button').click();
  await expect(page.getByTestId('service-form-submit-button')).toHaveCount(0);

  await page.goto('/');
  await page.getByTestId('service-group-header-ungrouped').click();
  await page.getByTestId('service-card-configure-button-shop').click();
  await page.getByTestId('rule-list-add-button').click();
  await page.getByTestId('rule-form-name-input').fill('customer');
  await page.getByTestId('rule-form-subpath-input').fill('/customers/{id}');
  await page.getByTestId('rule-form-add-condition-allof-button').click();
  await page.getByTestId('condition-form-source-select').selectOption('PathParam');
  await page.getByTestId('condition-form-key-select').selectOption('id');
  await page.getByTestId('condition-form-operator-select').selectOption('InTable');
  const column = page.getByTestId('condition-form-column-select');
  await column.selectOption('["customers","id"]');
  await docsScreenshot(page, 'tables-condition.png', '[data-testid="rule-form-conditions-allof"]');
  await page.getByTestId('condition-form-submit-button').click();
  await page.getByTestId('rule-form-mode-button-json').click();
  await page.getByTestId('json-paste-builder-textarea').fill('{"name":"x","balance":"0"}');
  await page.getByTestId('json-paste-builder-analyze-button').click();
  await page.getByTestId('json-paste-builder-value-input-0').fill('{{row.name}}');
  await page.getByTestId('json-paste-builder-value-input-1').fill('{{row.balance}}');
  await page.getByTestId('rule-form-submit-button').click();
  await expect(page.getByTestId('rule-list-sentence-customer')).toContainText('customers, column "id"');

  await page.getByTestId('rule-list-add-button').click();
  await page.getByTestId('rule-form-name-input').fill('unknown');
  await page.getByTestId('rule-form-subpath-input').fill('/customers/{id}');
  await page.locator('#resp-status').fill('404');
  await page.getByTestId('rule-form-submit-button').click();
  // The rule of the customers it does not hold comes after: no conflict.
  await expect(page.getByTestId('rule-list-item-unknown')).toBeVisible();

  const customer = async (id) => {
    const answer = await request.get(`${BASE}/shop/customers/${id}`);
    return [answer.status(), answer.ok() ? await answer.json() : null];
  };
  expect(await customer(2)).toEqual([200, { name: 'Grace', balance: '75' }]);
  expect(await customer(1000)).toEqual([200, { name: 'Customer 1000', balance: '996' }]);
  expect(await customer(1001)).toEqual([404, null]);

  // Why the last call got no customer: the condition on the table failed.
  await page.getByTestId('app-nav-logs-button').click();
  await page.getByTestId('request-log-detail-button-0').click();
  await page.getByTestId('request-log-why-button').click();
  await expect(page.getByTestId('answer-explanation')).toContainText('The rule "unknown" answered');
});
