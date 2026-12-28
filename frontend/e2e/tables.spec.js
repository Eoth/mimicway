// A data table: a file of a thousand customers opened in the form of a service, one of them corrected in the grid, one
// rule that answers with the row of the request and another one for the customers the table does not hold. What each
// request finds is judged by src/models/tables/tests.rs, the files and the grid by src/tests/tables.test.js.
import { readFile } from 'node:fs/promises';
import { test, expect } from './fixtures.mjs';
import { docsScreenshot } from './docs-screenshot.js';

const BASE = 'http://localhost:7342';

test('a thousand customers answer with one rule', async ({ page, request }) => {
  test.setTimeout(120_000);
  await request.delete(`${BASE}/api/config/reset`);
  await page.goto('/');
  await page.getByTestId('app-add-service-button').click();
  await page.getByTestId('service-form-name-input').fill('shop');
  await page.getByTestId('toggle-switch-purely-mocked').click();
  await page.getByTestId('service-form-tables').locator('summary').click();
  await page.getByTestId('service-form-table-add-button').click();
  await expect(page.getByTestId('service-form-table-name-0')).toBeFocused();
  await page.getByTestId('service-form-table-name-0').fill('customers');
  const named = ['1;Ada;active;120', '2;Grace;active;57', '3;Linus;closed;0'];
  const others = Array.from({ length: 997 }, (_, i) => `${i + 4};Customer ${i + 4};active;${i}`);
  await page.getByTestId('service-form-table-file-0').setInputFiles({
    name: 'customers.csv',
    mimeType: 'text/csv',
    buffer: Buffer.from(['id;name;status;balance', ...named, ...others].join('\r\n')),
  });
  await expect(page.getByTestId('table-grid-status-0')).toHaveText('Rows 1 to 50 of 1000');

  // One customer found, and corrected by the keyboard alone.
  await page.getByTestId('table-grid-search-0').fill('grace');
  await page.keyboard.press('Enter');
  for (let i = 0; i < 3; i += 1) await page.keyboard.press('Tab');
  await expect(page.getByRole('textbox', { name: 'balance, row 2', exact: true })).toBeFocused();
  await page.keyboard.type('75');
  await page.getByTestId('table-grid-search-0').fill('');

  const status = page.getByRole('textbox', { name: 'status, row 3', exact: true });
  // A cell that a spreadsheet would run is a text in the file, and itself in the grid.
  await status.fill('=1+1');
  const saved = page.waitForEvent('download');
  await page.getByTestId('service-form-table-save-0').click();
  const file = await saved;
  expect(file.suggestedFilename()).toBe('customers.csv');
  const lines = (await readFile(await file.path(), 'utf8')).split('\n');
  expect(lines.slice(2, 4)).toEqual(['2,Grace,active,75', "3,Linus,'=1+1,0"]);
  await page.getByTestId('service-form-table-file-0').setInputFiles(await file.path());
  await expect(status).toHaveValue('=1+1');
  await status.fill('closed');

  await docsScreenshot(page, 'tables-form.png', '[data-testid="table-grid-0"]');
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

test('two services of a group answer from one table, and one of them starts its items from it', async ({
  page,
  request,
}) => {
  test.setTimeout(120_000);
  await request.delete(`${BASE}/api/config/reset`);
  await request.post(`${BASE}/api/groups`, { data: { name: 'Shops', code: 'shops' } });
  const operator = { type: 'InTable', value: { table: 'customers', column: 'id' } };
  for (const name of ['orders', 'invoices']) {
    const rule = {
      name: 'known',
      method: 'GET',
      sub_path: '/of/{id}',
      action: 'mock',
      script: null,
      conditions: { all_of: [{ source: { type: 'PathParam', key: 'id' }, operator }], any_of: [] },
      response: { status: 200, headers: [], body: [{ type: 'Template', template: `${name} of {{row.name}}` }] },
    };
    const service = { name, group_name: 'Shops', listen_path: '', real_target_url: '', is_mocked: true, rules: [rule] };
    const made = await request.post(`${BASE}/api/services`, { data: { wsdl_mode: 'auto', ...service } });
    expect(made.status(), await made.text()).toBe(201);
  }

  await page.goto('/');
  await page.getByTestId('app-nav-groups-button').click();
  await page.getByTestId('group-manager-manage-button-Shops').click();
  await page.getByTestId('service-form-tables').locator('summary').click();
  // Read by two rules, and not there yet.
  await expect(page.getByTestId('service-form-tables-missing')).toContainText('customers');
  await page.getByTestId('service-form-table-add-button').click();
  await page.getByTestId('service-form-table-name-0').fill('customers');
  await page.getByTestId('service-form-table-text-0').fill('id;name\n1;Ada\n2;Grace');
  await page.getByTestId('service-form-table-show-0').click();
  await expect(page.getByRole('textbox', { name: 'id, row 1', exact: true })).toBeFocused();
  await expect(page.getByTestId('service-form-tables-missing')).toBeEmpty();
  await page.getByTestId('group-manager-tables-save').click();
  await expect(page.getByTestId('notification')).toContainText('Shops');
  for (const name of ['orders', 'invoices']) {
    expect(await (await request.get(`${BASE}/shops/${name}/of/2`)).text()).toBe(`${name} of Grace`);
  }

  await page.goto('/');
  await page.getByTestId('service-group-header-Shops').click();
  await page.getByTestId('service-card-configure-button-orders').click();
  await page.getByTestId('service-detail-edit-button').click();
  await page.getByTestId('service-form-collections').locator('summary').click();
  await page.getByTestId('service-form-collection-add-button').click();
  await page.getByTestId('service-form-collection-path-0').fill('/customers/{id}');
  await page.getByTestId('service-form-collection-table-0').selectOption('customers');
  await page.getByTestId('service-form-submit-button').click();
  await expect(page.getByTestId('service-form-submit-button')).toHaveCount(0);
  expect(await (await request.get(`${BASE}/shops/orders/customers/1`)).json()).toEqual({ id: '1', name: 'Ada' });
});
