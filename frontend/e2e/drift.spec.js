import { test, expect } from './fixtures.mjs';
import http from 'node:http';

// A mock compared with its real service from the screen: a field renamed in the real service is a drift of its rule.
const API = 'http://localhost:7342/api';

test('a field changed in the real service shows on its rule', async ({ page, request }) => {
  let order = { id: '7', total: 12 };
  const backend = http.createServer((req, res) => {
    res.writeHead(200, { 'content-type': 'application/json' });
    res.end(JSON.stringify(order));
  });
  await new Promise((resolve) => backend.listen(0, '127.0.0.1', resolve));
  try {
    const service = {
      name: 'drifting',
      listen_path: '',
      real_target_url: `http://127.0.0.1:${backend.address().port}`,
      is_mocked: true,
      wsdl_mode: 'auto',
      rules: [
        {
          name: 'one order',
          method: 'GET',
          sub_path: '/orders/{id}',
          action: 'mock',
          conditions: {},
          response: {
            headers: [{ name: 'Content-Type', value: 'application/json' }],
            body: [{ type: 'Template', template: '{"id": "{{path.id}}", "total": 3}' }],
          },
        },
      ],
    };
    expect((await request.post(`${API}/services`, { data: service })).status()).toBe(201);
    expect((await request.get('http://localhost:7342/drifting/orders/42')).status()).toBe(200);

    await page.goto('/');
    await page.getByTestId('service-group-header-ungrouped').click();
    await page.getByTestId('service-card-configure-button-drifting').click();
    const compare = page.getByTestId('drift-compare-drifting');
    await compare.click();
    await expect(page.getByTestId('drift-status-drifting')).toContainText('No difference found.');

    order = { id: '7', amount: 12 };
    await compare.click();
    const results = page.getByTestId('drift-results-drifting');
    await expect(results).toContainText('Only in the real service: amount');
    await expect(results).toContainText('Only in the mock: total');
    await expect(results).toContainText('one order');
  } finally {
    await request.delete(`${API}/services/drifting`);
    backend.closeAllConnections();
    await new Promise((done) => backend.close(done));
  }
});
