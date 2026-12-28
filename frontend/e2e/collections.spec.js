// A service that keeps what is created in it: the collection is written in the form, then the application creates,
// reads, changes and deletes with no rule written; the log says what each call did, and the page puts the items of the
// start back. What each call answers is judged by src/server/collections/tests.rs.
import { test, expect } from './fixtures.mjs';
import { docsScreenshot } from './docs-screenshot.js';

const BASE = 'http://localhost:7342';

test('an item is created then read, with no rule written', async ({ page, request }) => {
  test.setTimeout(45_000);
  await request.delete(`${BASE}/api/config/reset`);
  await page.goto('/');
  await page.getByTestId('app-add-service-button').click();
  await page.getByTestId('service-form-name-input').fill('shop');
  await page.getByTestId('toggle-switch-purely-mocked').click();
  await page.getByTestId('service-form-collections').locator('summary').click();
  await page.getByTestId('service-form-collection-add-button').click();
  await expect(page.getByTestId('service-form-collection-path-0')).toBeFocused();
  await page.getByTestId('service-form-collection-path-0').fill('/orders/{id}');

  // What is no list is said, and nothing typed is lost.
  await page.getByTestId('service-form-collection-items-0').fill('{"id": 1}');
  await page.getByTestId('service-form-submit-button').click();
  await expect(page.getByTestId('service-form-error')).toContainText('/orders/{id}');
  const items = [
    { id: 1, customer: 'Ada', status: 'paid' },
    { id: 2, customer: 'Grace', status: 'sent' },
  ];
  await page
    .getByTestId('service-form-collection-items-0')
    .fill(`[\n${items.map((item) => `  ${JSON.stringify(item)}`).join(',\n')}\n]`);
  await docsScreenshot(page, 'collections-form.png', '[data-testid="service-form-collections"]');
  await page.getByTestId('service-form-submit-button').click();
  await expect(page.getByTestId('service-form-submit-button')).toHaveCount(0);

  const orders = `${BASE}/shop/orders`;
  expect(await (await request.get(orders)).json()).toEqual(items);
  const created = await request.post(orders, { data: { customer: 'Linus', status: 'new' } });
  expect(created.status()).toBe(201);
  expect(created.headers().location).toBe('/shop/orders/3');
  const order = `${BASE}${created.headers().location}`;
  expect(await (await request.get(order)).json()).toEqual({ id: 3, customer: 'Linus', status: 'new' });
  await request.patch(order, { data: { status: 'paid' } });
  expect((await (await request.get(order)).json()).status).toBe('paid');
  expect((await request.delete(`${orders}/1`)).status()).toBe(204);
  expect((await request.get(`${orders}/1`)).status()).toBe(404);
  await request.post(orders, { data: { customer: 'Margaret' } });

  // Reached from the list, or already open after the creation.
  await page.goto('/');
  await page.getByTestId('service-group-header-ungrouped').click();
  await page.getByTestId('service-card-configure-button-shop').click();
  const count = page.getByTestId('service-collection-/orders/{id}');
  await expect(count).toContainText('3 items');
  await expect(page.getByTestId('rule-list-empty-message')).toContainText('only the collections');
  await docsScreenshot(page, 'collections-page.png', '.detail-card');
  await page.getByTestId('service-collections-reset-button').click();
  await expect(count).toContainText('2 items');
  expect(await (await request.get(orders)).json()).toEqual(items);

  // The page sends the service back whole when a rule is saved: its items keep identifiers JavaScript cannot hold.
  const long = '[{"id":9007199254740993},{"id":9007199254740992}]';
  await page.getByTestId('service-detail-edit-button').click();
  await page.getByTestId('service-form-collection-items-0').fill(long);
  await page.getByTestId('service-form-submit-button').click();
  await expect(count).toContainText('2 items');
  expect(await (await request.get(orders)).text()).toBe(long);
  await page.getByTestId('service-detail-edit-button').click();
  await page.getByTestId('service-form-submit-button').click();
  await expect(count).toBeVisible();
  expect(await (await request.get(orders)).text()).toBe(long);

  await page.getByTestId('app-nav-logs-button').click();
  for (const said of ['3 created', '3 changed', '1 deleted', 'no item 1']) {
    await expect(page.getByText(`/orders/{id}: ${said}`).first()).toBeVisible();
  }
});
