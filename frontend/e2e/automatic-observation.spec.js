import { test, expect } from './fixtures.mjs';
import http from 'node:http';

const ROOT = 'http://localhost:7342';
const API = `${ROOT}/api`;

// The whole chain in automatic mode (decision 4). A directory answers with the address of the SOAP service a name
// stands for; the application asks it, then calls that address. Both are real servers on this machine, which count
// the requests they get. Automatic mode is chosen in the observation panel; one run of the application then leaves,
// without a click, a proxy service per address, observed, and rules for the directory and every operation, which the
// panel says, with the sentence for a directory that answers any name. One click mocks the chain; with both servers
// closed, the application gets the very answers they gave, and they counted no further request.
const NAMES = ['Orders', 'Stock', 'Orders', 'Stock', 'Orders', 'Stock'];

function listen(handler) {
  return new Promise((resolve) => {
    const server = http.createServer(handler);
    server.listen(0, '127.0.0.1', () => resolve(server));
  });
}

// Content-Length on every answer: Mimicway does not capture a body of unknown size.
function send(res, body) {
  res.writeHead(200, { 'content-type': 'text/xml', 'content-length': Buffer.byteLength(body) });
  res.end(body);
}

function element(xml, tag) {
  const match = xml.match(new RegExp(`<${tag}>([^<]*)</${tag}>`));
  return match ? match[1] : '';
}

const envelope = (operation, inner) => `<Envelope><Body><${operation}>${inner}</${operation}></Body></Envelope>`;

const CALLS = {
  Orders: [envelope('GetOrder', '<id>1</id>'), envelope('GetOrder', '<id>2</id>'), envelope('ListOrders', '')],
  Stock: [envelope('GetStock', '<item>A</item>'), envelope('GetStock', '<item>B</item>')],
};

// One run of the application: each answer it got, in order, and the addresses the directory gave it.
async function run(request) {
  const answers = [];
  const addresses = [];
  for (const name of NAMES) {
    const lookup = await request.get(`${ROOT}/directory/lookup?name=${name}`);
    const body = await lookup.text();
    answers.push([lookup.status(), body]);
    const address = element(body, 'url');
    addresses.push(address);
    for (const call of CALLS[name]) {
      const resp = await request.post(address, { data: call, headers: { 'content-type': 'text/xml' } });
      answers.push([resp.status(), await resp.text()]);
    }
  }
  return { answers, addresses };
}

test.describe('Automatic observation down a chain', () => {
  test.beforeEach(async ({ request }) => {
    await request.delete(`${API}/config/reset`);
  });

  test('one run leaves an observed service per address and rules for every step, and one click mocks the chain', async ({
    page,
    request,
  }) => {
    test.setTimeout(90_000);
    const asked = { directory: 0, soap: 0 };
    const soap = await listen((req, res) => {
      asked.soap += 1;
      let body = '';
      req.on('data', (c) => (body += c));
      req.on('end', () => {
        let answer;
        if (body.includes('<GetOrder>')) {
          answer = `<GetOrderResponse><status>${element(body, 'id') === '1' ? 'shipped' : 'pending'}</status></GetOrderResponse>`;
        } else if (body.includes('<ListOrders')) {
          answer = '<ListOrdersResponse><id>1</id><id>2</id></ListOrdersResponse>';
        } else {
          answer = `<GetStockResponse><count>${element(body, 'item') === 'A' ? 5 : 0}</count></GetStockResponse>`;
        }
        send(res, `<Envelope><Body>${answer}</Body></Envelope>`);
      });
    });
    const soapOrigin = `http://127.0.0.1:${soap.address().port}`;
    const directory = await listen((req, res) => {
      asked.directory += 1;
      const name = new URL(req.url, 'http://x').searchParams.get('name');
      send(res, `<lookup><url>${soapOrigin}/ws/${name}</url></lookup>`);
    });

    try {
      const created = await request.post(`${API}/services`, {
        data: {
          name: 'directory',
          listen_path: '',
          real_target_url: `http://127.0.0.1:${directory.address().port}`,
          is_mocked: false,
          rewrite_directory_urls: false,
          group_name: null,
          wsdl_mode: 'auto',
          rules: [],
        },
      });
      expect(created.ok()).toBe(true);

      await page.goto('/');
      await page.waitForLoadState('networkidle');
      await page.getByText('No group').click();
      await page.getByTestId('service-card-configure-button-directory').click();
      await page.getByTestId('observation-automatic-choice-directory').check();
      await page.getByTestId('observation-toggle-button-directory').click();
      await expect(page.getByTestId('observation-mode-directory')).toContainText('Mode: automatic');

      const first = await run(request);
      for (const address of first.addresses) expect(address.startsWith(`${ROOT}/`)).toBe(true);
      expect(asked).toEqual({ directory: 6, soap: 15 });

      // The panel says what automatic mode created and saved, once the rules of the last calls are saved.
      const status = page.getByTestId('observation-automatic-status-directory');
      await expect(async () => {
        await page.getByTestId('observation-refresh-suggestions-button-directory').click();
        await expect(status).toContainText('2 of 30 services created by this observation.', { timeout: 1000 });
        await expect(status).toContainText('2 of 100 rules written in this service.', { timeout: 1000 });
      }).toPass({ timeout: 20_000 });
      await expect(page.getByTestId('observation-per-value-directory')).toHaveText(
        'GET /lookup answers any name: only the names seen are mocked.',
      );

      // Proved outside the page: a proxy service per address, observed in automatic mode, with the rules of each
      // operation.
      for (const [name, rules] of [
        ['Orders', 3],
        ['Stock', 2],
      ]) {
        const service = await (await request.get(`${API}/services/${name}`)).json();
        expect(service).toMatchObject({ real_target_url: `${soapOrigin}/ws/${name}`, is_mocked: false });
        expect(service.automatic.observation).toEqual({ name: 'directory', group_name: null });
        expect(service.rules).toHaveLength(rules);
      }
      const observed = await (await request.get(`${API}/observation/status`)).json();
      expect(observed.map((e) => [e.service_name, e.mode]).sort()).toEqual([
        ['Orders', 'automatic'],
        ['Stock', 'automatic'],
        ['directory', 'automatic'],
      ]);

      await page.getByTestId('observation-mock-chain-button-directory').click();
      await expect(page.getByTestId('notification')).toContainText('The 3 services of the chain are mocked.');
      for (const name of ['directory', 'Orders', 'Stock']) {
        expect((await (await request.get(`${API}/services/${name}`)).json()).is_mocked).toBe(true);
      }

      // The network cut, the chain answers alone: the backends get nothing more, and the application gets what they
      // answered.
      for (const server of [soap, directory]) {
        server.closeAllConnections();
        server.close();
      }
      const again = await run(request);
      expect(asked).toEqual({ directory: 6, soap: 15 });
      expect(again.answers).toEqual(first.answers);
    } finally {
      for (const server of [soap, directory]) if (server.listening) server.close();
    }
  });
});
