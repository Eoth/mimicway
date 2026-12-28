import { test, expect } from './fixtures.mjs';
import http from 'node:http';
import { docsScreenshot } from './docs-screenshot.js';

// Record and replay, end to end: an application calls a real backend through Mimicway, the recording is saved from the
// screen, the backend is stopped, and the same requests must get the same answers, status and body.
const API = 'http://localhost:7342/api';
const MOCKED = 'http://localhost:7342';

// An order service as an application server writes it: answers of unknown size (no content-length, sent in two parts).
function startBackend() {
  const orders = { 1: 'shipped', 2: 'waiting' };
  let calls = 0;
  const server = http.createServer((req, res) => {
    calls += 1;
    const chunks = [];
    req.on('data', (chunk) => chunks.push(chunk));
    req.on('end', () => {
      const url = new URL(req.url, 'http://backend');
      const send = (status, type, body) => {
        res.writeHead(status, { 'content-type': type });
        res.write(body.slice(0, 3));
        setTimeout(() => res.end(body.slice(3)), 5);
      };
      if (url.pathname === '/orders') {
        const state = orders[url.searchParams.get('id')];
        if (!state) return send(404, 'application/json', '{"error":"unknown order"}');
        return send(200, 'application/json', JSON.stringify({ id: url.searchParams.get('id'), state }));
      }
      if (url.pathname === '/price') {
        const { item } = JSON.parse(Buffer.concat(chunks).toString());
        return send(200, 'application/json', JSON.stringify({ item, price: item.length * 10 }));
      }
      if (url.pathname === '/customer') {
        return send(200, 'application/json', '{"pseudo":"Zedzed","lastName":"Dupontel","city":"Sète"}');
      }
      if (url.pathname === '/logo') {
        res.writeHead(200, { 'content-type': 'image/png' });
        return res.end(Buffer.from([0x89, 0x50, 0x4e, 0x47, 0xff, 0x00]));
      }
      send(200, 'text/plain', '{{uuid}} is not a template here');
    });
  });
  return new Promise((resolve) => {
    server.listen(0, '127.0.0.1', () =>
      resolve({
        port: server.address().port,
        calls: () => calls,
        stop: () => {
          server.closeAllConnections();
          return new Promise((done) => server.close(done));
        },
      }),
    );
  });
}

const REQUESTS = [
  ['GET', '/shop/orders?id=1'],
  ['GET', '/shop/orders?id=2'],
  ['GET', '/shop/orders?id=3'],
  ['POST', '/shop/price', { item: 'lamp' }],
  ['POST', '/shop/price', { item: 'table' }],
  ['GET', '/shop/note'],
];

async function play(request) {
  const answers = [];
  for (const [method, path, data] of REQUESTS) {
    const answer = await request.fetch(`${MOCKED}${path}`, { method, ...(data && { data }) });
    answers.push([answer.status(), answer.headers()['content-type'], await answer.text()]);
  }
  return answers;
}

async function openService(page) {
  await page.goto('/');
  await page.getByText('No group').click();
  await page.getByTestId('service-card-configure-button-shop').click();
}

test.describe('Record and replay', () => {
  let backend;

  test.beforeEach(async ({ request }) => {
    await request.delete(`${API}/config/reset`);
    backend = await startBackend();
    const created = await request.post(`${API}/services`, {
      data: {
        name: 'shop',
        listen_path: '',
        real_target_url: `http://127.0.0.1:${backend.port}`,
        is_mocked: false,
        rewrite_directory_urls: false,
        group_name: null,
        wsdl_mode: 'auto',
        rules: [],
      },
    });
    expect(created.ok()).toBe(true);
  });

  test.afterEach(() => backend.stop());

  test('a session recorded from the screen is replayed once the backend is stopped', async ({ page, request }) => {
    await openService(page);
    await page.getByTestId('recording-start-button-shop').click();
    await expect(page.getByTestId('recording-empty-shop')).toBeVisible();

    const recorded = await play(request);
    expect(recorded[0]).toEqual([200, 'application/json', '{"id":"1","state":"shipped"}']);
    expect(recorded[2][0]).toBe(404);
    expect((await request.get(`${MOCKED}/shop/logo`)).status()).toBe(200);

    await page.getByTestId('recording-refresh-button-shop').click();
    await expect(page.getByTestId('recording-rules-shop').locator('li')).toHaveCount(REQUESTS.length);
    await expect(page.getByTestId('recording-left-out-shop')).toHaveText('1 call: the answer is not text');
    await page.getByTestId('recording-mock-button-shop').click();
    // In mock mode, a service has nothing to record.
    await expect(page.getByTestId('recording-panel-shop')).toHaveCount(0);

    const reached = backend.calls();
    await backend.stop();
    expect(await play(request)).toEqual(recorded);
    expect(backend.calls()).toBe(reached);
    const saved = await (await request.get(`${API}/services/shop`)).json();
    expect(saved.is_mocked).toBe(true);
    expect(saved.rules).toHaveLength(REQUESTS.length);
  });

  test('the user adds a field to those replaced and keeps another one', async ({ page, request }) => {
    await openService(page);
    await page.getByTestId('recording-start-button-shop').click();
    await expect(page.getByTestId('recording-empty-shop')).toBeVisible();
    for (const path of ['orders?id=1', 'orders?id=3', 'customer']) await request.get(`${MOCKED}/shop/${path}`);
    await page.getByTestId('recording-refresh-button-shop').click();
    const replaced = page.getByTestId('recording-replaced-shop');
    await expect(replaced.locator('li')).toHaveCount(2);
    await expect(replaced).not.toContainText('Dupontel');

    await page.getByTestId('recording-add-field-shop').fill('pseudo');
    await page.getByTestId('recording-add-kind-shop').selectOption('first_name');
    await page.getByTestId('recording-add-button-shop').click();
    await expect(page.getByTestId('recording-field-pseudo')).toHaveText('Forget this choice');
    await page.getByRole('button', { name: 'Keep as it is: city' }).click();
    await expect(replaced.locator('li').filter({ hasText: 'city' })).toContainText('kept as it is');
    await docsScreenshot(page, 'recording-panel.png', '[data-testid="recording-panel-shop"]', {
      // The French texts are longer: the panel is framed again.
      afterSwitch: () =>
        page.getByTestId('recording-panel-shop').evaluate((el) => el.scrollIntoView({ block: 'center' })),
    });
    await page.getByTestId('recording-mock-button-shop').click();
    await expect(page.getByTestId('recording-panel-shop')).toHaveCount(0);

    const saved = JSON.stringify(await (await request.get(`${API}/services/shop`)).json());
    expect(saved).toContain('Sète');
    expect(saved).toContain('fake(FirstName)');
    for (const gone of ['Zedzed', 'Dupontel']) expect(saved).not.toContain(gone);
    const customer = await (await request.get(`${MOCKED}/shop/customer`)).json();
    expect(Object.keys(customer)).toEqual(['pseudo', 'lastName', 'city']);
    expect(customer.city).toBe('Sète');
  });

  test('a recording discarded from the screen leaves the service as it was', async ({ page, request }) => {
    await openService(page);
    await page.getByTestId('recording-start-button-shop').click();
    await expect(page.getByTestId('recording-discard-button-shop')).toBeVisible();
    await play(request);

    await page.getByTestId('recording-discard-button-shop').click();
    await expect(page.getByTestId('recording-start-button-shop')).toBeVisible();

    const service = await (await request.get(`${API}/services/shop`)).json();
    expect(service.rules).toEqual([]);
    expect(service.is_mocked).toBe(false);
    expect((await (await request.get(`${API}/services/shop/recording`)).json()).recording).toBe(false);
  });
});
