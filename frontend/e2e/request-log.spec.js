import { test, expect } from './fixtures.mjs';
import { docsScreenshot } from './docs-screenshot.js';

const ROOT = 'http://localhost:7342';
const API = `${ROOT}/api`;

// A mocked service whose only rule answers paid orders: one call matches it, the other one matches no rule.
const ordersService = {
  name: 'orders-api',
  listen_path: '/orders/{id}',
  real_target_url: '',
  is_mocked: true,
  rewrite_directory_urls: false,
  group_name: null,
  wsdl_mode: 'auto',
  rules: [
    {
      name: 'paid-order',
      method: 'GET',
      sub_path: null,
      action: 'mock',
      script: null,
      conditions: {
        all_of: [{ source: { type: 'QueryParam', key: 'status' }, operator: { type: 'Eq', value: 'paid' } }],
        any_of: [],
      },
      response: {
        status: 200,
        headers: [{ name: 'Content-Type', value: 'application/json' }],
        body: [{ type: 'Template', template: '{"id":"{{path.id}}","status":"paid"}' }],
        chaos: null,
      },
    },
  ],
};

test.describe('Request log', () => {
  test.beforeEach(async ({ request }) => {
    await request.delete(`${API}/config/reset`);
    expect((await request.post(`${API}/services`, { data: ordersService })).ok()).toBe(true);
    expect((await request.get(`${ROOT}/orders-api/orders/42?status=paid`)).status()).toBe(200);
    expect((await request.get(`${ROOT}/orders-api/orders/43`)).status()).toBe(404);
    // A second service in the log: the service filter is offered from two services on, and the log may hold no other
    // on a server just started.
    const other = { ...ordersService, name: 'stock-api', listen_path: '/stock', rules: [] };
    expect((await request.post(`${API}/services`, { data: other })).ok()).toBe(true);
    await request.get(`${ROOT}/stock-api/stock`);
  });

  test('lists the calls a service received and shows what matched them', async ({ page }) => {
    await page.goto('/');
    await page.locator('[data-testid="app-nav-logs-button"]').click();
    // The log is kept in memory across configuration resets: keep this service's calls only.
    await page.locator('[data-testid="request-log-filter-service"]').selectOption('orders-api');

    // Newest first: the unmatched call, then the one the rule answered.
    const unmatched = page.locator('[data-testid="request-log-row-0"]');
    const matched = page.locator('[data-testid="request-log-row-1"]');
    await expect(unmatched).toContainText('/orders-api/orders/43');
    await expect(matched).toContainText('/orders-api/orders/42');
    await expect(matched).toContainText('paid-order');
    await docsScreenshot(
      page,
      'request-log-list.png',
      '[data-testid="request-log-row-0"], [data-testid="request-log-row-1"]',
    );

    await page.locator('[data-testid="request-log-detail-button-1"]').click();
    const detail = page.locator('[data-testid="request-log-detail-modal"]');
    await expect(detail).toBeVisible();
    await expect(detail).toContainText('paid-order');
    await expect(detail).toContainText('/orders-api/orders/42');
    await expect(detail).toContainText('200');
    await docsScreenshot(page, 'request-log-detail.png', '[data-testid="request-log-detail-modal"] .modal-content');
  });

  test('keeps its filters while the page stays open, and forgets them on a reload', async ({ page }) => {
    const service = page.getByTestId('request-log-filter-service');
    const search = page.getByTestId('request-log-filter-search');
    const rows = page.locator('[data-testid^="request-log-row-"]');
    await page.goto('/');
    await page.getByTestId('app-nav-logs-button').click();
    await service.selectOption('orders-api');
    await search.fill('/orders/43');
    await expect(rows.first()).toContainText('/orders-api/orders/43');
    for (const row of await rows.all()) await expect(row).toContainText('/orders/43');

    // Away to the services, then back: the filters are still set, and still filter.
    await page.getByTestId('app-title-button').click();
    await expect(page.getByTestId('app-nav-logs-button')).toBeVisible();
    await page.getByTestId('app-nav-logs-button').click();
    await expect(service.locator('option:checked')).toHaveText('orders-api');
    await expect(search).toHaveValue('/orders/43');
    await expect(page.getByTestId('request-log-clear-filters-button')).toContainText('2');
    await expect(rows.first()).toBeVisible();
    for (const row of await rows.all()) await expect(row).toContainText('/orders/43');

    // Never in the browser's storage: a path can hold an identifier.
    const stored = await page.evaluate(() => JSON.stringify([{ ...localStorage }, { ...sessionStorage }]));
    expect(stored).not.toContain('/orders/43');
    expect(stored).not.toContain('orders-api');

    await page.reload();
    await page.getByTestId('app-nav-logs-button').click();
    await expect(search).toHaveValue('');
    await expect(page.getByTestId('request-log-clear-filters-button')).toHaveCount(0);
    await expect(rows.filter({ hasText: '/orders-api/orders/42' }).first()).toBeVisible();
  });

  test('turns a 404 into a rule in two clicks, and counts what each rule takes', async ({ page, request }) => {
    const missed = `${ROOT}/files/reports/2026%20march?part=1`;
    const files = { ...ordersService, name: 'files', listen_path: '', rules: ordersService.rules };
    expect((await request.post(`${API}/services`, { data: files })).ok()).toBe(true);
    expect((await request.get(missed)).status()).toBe(404);

    await page.goto('/');
    await page.getByTestId('app-nav-logs-button').click();
    const row = page.locator('[data-testid^="request-log-row-"]').filter({ hasText: '/files/reports' }).first();
    await row.getByRole('button', { name: 'Create a rule' }).click();
    await page.getByTestId('rule-form-submit-button').click();

    // The service lists it after the rule that did not take the request, and has counted that request.
    await expect(page.getByTestId('rule-list-unmatched-button')).toBeVisible();
    await expect(page.locator('[data-testid^="rule-list-item-"]').last()).toContainText('GET /reports/2026');
    expect((await request.get(missed)).status()).toBe(200);
    expect((await request.get(`${ROOT}/files/other`)).status()).toBe(404);
    const { rules, unmatched } = await (await request.get(`${API}/services/files/hits`)).json();
    expect(Object.values(rules).sort()).toEqual([0, 1]);
    expect(unmatched).toBe(2);

    // From the service to its requests without a rule, and to an empty log.
    await page.getByTestId('rule-list-unmatched-button').click();
    await expect(page.getByTestId('request-log-filter-mode')).toHaveValue('no-rule');
    await expect(page.locator('[data-testid^="request-log-row-"]')).toHaveCount(2);
    await page.getByTestId('request-log-clear-button').click();
    await page.getByRole('button', { name: 'Yes, clear' }).click();
    await expect(page.getByText('No request matches the filters.')).toBeVisible();
    expect(await (await request.get(`${API}/services/files/hits`)).json()).toMatchObject({ unmatched: 0 });
  });

  // The server is the judge of the drafts: each rule takes the request it was made from, and no other.
  test('makes a rule for that path alone, for a service newer than the page', async ({ page, request }) => {
    const paths = ['/', '/%3Aid', '/%7Bid%7D/%2A', '/end%20', '/100%25/%C3%A9'];
    await page.goto('/');
    await page.getByTestId('app-nav-logs-button').click();
    const fresh = { ...ordersService, name: 'fresh', listen_path: '', rules: [] };
    expect((await request.post(`${API}/services`, { data: fresh })).ok()).toBe(true);
    for (const [made, path] of paths.entries()) {
      for (const later of paths.slice(made)) {
        expect((await request.get(`${ROOT}/fresh${later}`)).status(), `${later} before ${path}`).toBe(404);
      }
      expect((await request.get(`${ROOT}/fresh${path}`)).status()).toBe(404);
      await page.getByTestId('request-log-refresh-button').click();
      // Newest first.
      const row = page.getByTestId('request-log-row-0');
      await expect(row.locator('.entry-path')).toHaveText(`/fresh${path}`);
      await row.getByRole('button', { name: 'Create a rule' }).click();
      await page.getByTestId('rule-form-submit-button').click();
      await expect(page.locator('[data-testid^="rule-list-item-"]')).toHaveCount(made + 1);
      expect((await request.get(`${ROOT}/fresh${path}`)).status(), path).toBe(200);
      await page.getByTestId('app-nav-logs-button').click();
    }
    expect((await request.get(`${ROOT}/fresh/other`)).status()).toBe(404);
  });
});
