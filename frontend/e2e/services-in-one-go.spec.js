import { test, expect } from './fixtures.mjs';
import { docsScreenshot } from './docs-screenshot.js';
import http from 'node:http';

const ROOT = 'http://localhost:7342';
const API = `${ROOT}/api`;

// A directory names three SOAP services on one host; the application asks it for an address, then calls that address.
// The services a directory names are created in one go from the observation panel, one per address, each through the
// checks of the service form, and observed at once. Both backends are real servers on this machine: the call through
// the mocked directory then through one of the new services must reach the SOAP backend.
const ADDRESSES = { restOrders: 'OrderManagement', restStock: 'Inventory', restBilling: 'Invoicing' };

function listen(handler) {
  return new Promise((resolve) => {
    const server = http.createServer(handler);
    server.listen(0, '127.0.0.1', () => resolve(server));
  });
}

// Content-Length on every answer: Mimicway does not capture a body of unknown size.
function send(res, type, body) {
  res.writeHead(200, { 'content-type': type, 'content-length': Buffer.byteLength(body) });
  res.end(body);
}

test.describe('The services a directory names, created in one go', () => {
  test.beforeEach(async ({ request }) => {
    await request.delete(`${API}/config/reset`);
  });

  test('one confirmation creates an observed proxy service per address, and the directory then sends the application through them', async ({
    page,
    request,
  }) => {
    test.setTimeout(60_000);
    const soap = await listen((req, res) => {
      let body = '';
      req.on('data', (c) => (body += c));
      req.on('end', () =>
        send(
          res,
          'text/xml',
          `<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/"><soap:Body><served>${req.url}</served><got>${body.length}</got></soap:Body></soap:Envelope>`,
        ),
      );
    });
    const soapOrigin = `http://localhost:${soap.address().port}`;
    const directory = await listen((req, res) =>
      send(res, 'text/xml', `<lookup><url>${soapOrigin}/soap/${ADDRESSES[req.url.split('/').pop()]}</url></lookup>`),
    );

    try {
      const created = await request.post(`${API}/services`, {
        data: {
          name: 'directory',
          listen_path: '/*',
          real_target_url: `http://127.0.0.1:${directory.address().port}`,
          is_mocked: false,
          rewrite_directory_urls: false,
          group_name: null,
          wsdl_mode: 'auto',
          rules: [],
        },
      });
      expect(created.ok()).toBe(true);
      expect((await request.post(`${API}/services/directory/observe`)).ok()).toBe(true);
      // Each name twice: a condition is inferred from values seen more than once.
      for (const name of [...Object.keys(ADDRESSES), ...Object.keys(ADDRESSES)]) {
        const r = await request.get(`${ROOT}/directory/service/9f86d081884c7d65/${name}`);
        expect(r.status()).toBe(200);
      }

      await page.goto('/');
      await page.waitForLoadState('networkidle');
      await page.getByText('No group').click();
      await page.getByTestId('service-card-configure-button-directory').click();
      await page.getByTestId('observation-refresh-suggestions-button-directory').click();
      await expect(page.getByTestId('observation-linked-backend-directory-0')).toContainText(soapOrigin);

      await page.getByTestId('observation-create-all-toggle-directory').click();
      const line = (key, what) => page.getByTestId(`observation-create-all-${what}-directory-0-a-${key}`);
      for (const [key, name] of Object.values(ADDRESSES).entries()) {
        await expect(line(key, 'name')).toHaveValue(name);
        await expect(line(key, 'target')).toHaveValue(`${soapOrigin}/soap/${name}`);
      }
      await expect(page.getByTestId('observation-create-all-observe-directory')).toBeChecked();
      await docsScreenshot(
        page,
        'observation-create-services-in-one-go.png',
        '[data-testid="observation-create-all-panel-directory"]',
      );

      // A line the server refuses (a name already taken) says why, and the two others are created.
      await line(1, 'name').fill('directory');
      await page.getByTestId('observation-create-all-submit-directory').click();
      await expect(page.getByTestId('observation-create-all-summary-directory')).toHaveText(
        '2 services created. 1 line refused.',
      );
      await expect(line(1, 'result')).toHaveText('A service named "directory" already exists in this group.');
      await expect(line(0, 'result')).toHaveText('Created and observed.');
      await expect(line(2, 'result')).toHaveText('Created and observed.');

      // Corrected, the refused line is created on its own.
      await line(1, 'name').fill('Inventory');
      await expect(page.getByTestId('observation-create-all-submit-directory')).toHaveText('Create 1 service');
      await page.getByTestId('observation-create-all-submit-directory').click();
      await expect(page.getByTestId('observation-create-all-summary-directory')).toHaveText('1 service created.');

      // Proved outside the page: three proxy services in front of the three addresses, each observed.
      for (const name of Object.values(ADDRESSES)) {
        const service = await (await request.get(`${API}/services/${name}`)).json();
        expect(service).toMatchObject({ real_target_url: `${soapOrigin}/soap/${name}`, is_mocked: false });
      }
      const observed = (await (await request.get(`${API}/observation/status`)).json()).map((e) => e.service_name);
      expect(observed.sort()).toEqual(['Inventory', 'Invoicing', 'OrderManagement', 'directory']);

      // The suggestions, read again after the creation, send the application to the new services.
      await expect(page.getByTestId('observation-linked-backend-directory-0')).toContainText(
        'Served by the services Inventory, Invoicing, OrderManagement.',
      );
      for (const [j, name] of Object.values(ADDRESSES).entries()) {
        await expect(page.getByTestId(`observation-suggestion-redirect-directory-0-${j}`)).toHaveText(
          `Sends the application to the service ${name} in Mimicway, instead of the backend behind it.`,
        );
      }
      await expect(page.getByTestId('observation-suggestion-directory-0-0')).toContainText(
        '<url>{{header.x-forwarded-proto | default("http")}}://{{header.host}}/OrderManagement</url>',
      );
      await page.getByTestId('observation-use-suggestion-directory-0-0').click();
      await page.getByTestId('rule-form-name-input').fill('orders-address');
      await page.getByTestId('rule-form-submit-button').click();
      await expect(page.getByTestId('rule-list-item-orders-address')).toBeVisible();

      // Once the directory is mocked, the application asks it, then calls the address it got: Mimicway's service in
      // front of that address relays to the SOAP backend, and observes the call.
      const saved = await (await request.get(`${API}/services/directory`)).json();
      const mocked = await request.put(`${API}/services/directory`, {
        data: { ...saved, is_mocked: true, real_target_url: '' },
      });
      expect(mocked.ok()).toBe(true);
      const answer = await (await request.get(`${ROOT}/directory/service/0123456789abcdef/restOrders`)).text();
      expect(answer).toBe(`<lookup><url>${ROOT}/OrderManagement</url></lookup>`);
      const address = answer.match(/<url>(.*)<\/url>/)[1];
      const envelope =
        '<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/"><soap:Body><GetOrder/></soap:Body></soap:Envelope>';
      const reached = await request.post(address, { data: envelope, headers: { 'content-type': 'text/xml' } });
      expect(await reached.text()).toContain(`<served>/soap/OrderManagement</served><got>${envelope.length}</got>`);
      const calls = await (await request.get(`${API}/services/OrderManagement/observed-calls`)).json();
      expect(JSON.stringify(calls)).toContain('/OrderManagement');
    } finally {
      soap.close();
      directory.close();
    }
  });
});
