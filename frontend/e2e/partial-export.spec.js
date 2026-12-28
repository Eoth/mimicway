// A group leaves one instance as a file and enters another with its rules intact; then the same file against changed
// services: the import says what differs, keeps what is here, and replaces only what the user picks. The second
// instance is one of its own. Every verdict of the comparison is judged against the API by
// src/server/api/comparison/tests.rs.
import { readFileSync } from 'node:fs';
import { test, expect } from './fixtures.mjs';
import { docsScreenshot } from './docs-screenshot.js';

const API = 'http://localhost:7342/api';

const rule = (name, status) => ({
  name,
  method: 'GET',
  sub_path: `/${name}`,
  action: 'mock',
  script: null,
  conditions: { all_of: [{ source: { type: 'QueryParam', key: 'q' }, operator: { type: 'Exists' } }], any_of: [] },
  response: {
    status,
    headers: [{ name: 'X-Kept', value: '1' }],
    body: [{ type: 'Literal', value: name }],
    chaos: null,
  },
});
const service = (name, group_name, rules) => ({
  name,
  listen_path: '/v1',
  real_target_url: '',
  is_mocked: true,
  rewrite_directory_urls: false,
  group_name,
  wsdl_mode: 'auto',
  rules,
});

test('a group exported from one instance is imported into another with its rules intact', async ({
  page,
  request,
  startInstance,
}) => {
  await request.delete(`${API}/config/reset`);
  await request.post(`${API}/groups`, { data: { name: 'payments', code: 'pays1', admins: [], members: [] } });
  for (const made of [
    service('cards', 'payments', [rule('pay', 201), rule('refund', 200)]),
    service('invoices', 'payments', [rule('list', 200)]),
    service('other', null, [rule('any', 200)]),
  ]) {
    expect((await request.post(`${API}/services`, { data: made })).status()).toBe(201);
  }
  await page.goto('/');
  await page.getByTestId('app-nav-groups-button').click();
  const downloading = page.waitForEvent('download');
  await page.getByTestId('group-manager-export-button-payments').click();
  const file = await (await downloading).path();
  const exported = JSON.parse(readFileSync(file, 'utf8'));
  expect(exported.services.map((s) => s.name)).toEqual(['cards', 'invoices']);

  const { baseUrl } = await startInstance();
  await page.goto(baseUrl);
  const importFile = { name: 'payments.json', mimeType: 'application/json', buffer: readFileSync(file) };
  await page.getByTestId('app-import-file-input').setInputFiles(importFile);
  await page.getByTestId('app-import-merge-button').click();
  await expect(page.getByTestId('notification')).toContainText('2 service(s) and 1 group(s) added');
  const theirs = async () => (await (await request.get(`${baseUrl}/api/services`)).json()).map((s) => ({ ...s }));
  const ours = (await (await request.get(`${API}/services`)).json()).filter((s) => s.group_name === 'payments');
  expect(await theirs()).toEqual(ours);
  expect((await request.get(`${baseUrl}/pays1/cards/v1/pay?q=1`)).status()).toBe(201);

  // A colleague changed one of them since.
  const changed = service('cards', 'payments', [rule('pay', 402), rule('cancel', 200)]);
  await request.put(`${baseUrl}/api/groups/payments/services/cards`, { data: changed });
  await page.reload();
  await page.getByTestId('app-import-file-input').setInputFiles(importFile);
  const cards = page.getByTestId('config-import-service-0');
  await expect(cards).toContainText('Different here');
  await expect(cards).toContainText('rules only in the file: refund');
  await expect(cards).toContainText('rules only here: cancel');
  await expect(cards).toContainText('rules that differ: pay');
  await expect(page.getByTestId('config-import-service-1')).toContainText('Already here');
  await expect(page.getByTestId('app-import-merge-button')).toBeDisabled();
  await docsScreenshot(page, 'administration-import-differences.png', '[data-testid="config-import-items"]');
  await page.getByTestId('config-import-replace-0').check();
  await page.getByTestId('app-import-merge-button').click();
  await expect(page.getByTestId('notification')).toContainText('1 service(s) replaced');
  expect(await theirs()).toEqual(ours);
});

test('a service is exported alone', async ({ page, request }) => {
  await request.delete(`${API}/config/reset`);
  const made = service('alone', null, [rule('pay', 201)]);
  await request.post(`${API}/services`, { data: made });
  await page.goto('/');
  await page.getByTestId('service-group-header-ungrouped').click();
  await page.getByTestId('service-card-configure-button-alone').click();
  const downloading = page.waitForEvent('download');
  await page.getByTestId('service-detail-export-button').click();
  const download = await downloading;
  expect(download.suggestedFilename()).toMatch(/^mimicway-alone-\d{4}-\d\d-\d\d\.json$/);
  const { services, groups } = JSON.parse(readFileSync(await download.path(), 'utf8'));
  expect([services.map((s) => s.name), groups]).toEqual([['alone'], []]);
});
