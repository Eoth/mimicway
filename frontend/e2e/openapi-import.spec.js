// A description read by the API, then created and called as mocks: what the draft of POST /api/import/openapi promises
// is what the services answer. The references of the document that lead outside point at a server of this file, which
// must hear nothing; the system-call trace of the suite sees any other connection.
import { createServer } from 'node:http';
import { readFileSync } from 'node:fs';
import { test, expect } from './fixtures.mjs';
import { docsScreenshot } from './docs-screenshot.js';

const petstore = (file) => readFileSync(new URL(`../../src/server/openapi/public/${file}`, import.meta.url), 'utf8');
const created = [];

async function read(request, document) {
  const response = await request.post('/api/import/openapi', { data: { document } });
  expect(response.status(), await response.text()).toBe(200);
  return response.json();
}

test.afterEach(async ({ request }) => {
  for (const name of created.splice(0)) await request.delete(`/api/services/${name}`);
});

for (const [file, version] of [
  ['petstore-3.yaml', 'OpenAPI 3'],
  ['petstore-2.json', 'Swagger 2'],
]) {
  test(`the Petstore document in ${version} becomes mocks that answer`, async ({ request }) => {
    const { service } = await read(request, petstore(file));
    expect(service.rules.length).toBeGreaterThan(20);
    // Reading creates nothing.
    expect((await request.get(`/api/services/${service.name}`)).status()).toBe(404);
    const name = `petstore-${version.replace(/\W/g, '-').toLowerCase()}`;
    const creation = await request.post('/api/services', { data: { ...service, name } });
    expect(creation.status(), await creation.text()).toBe(201);
    created.push(name);

    const pet = await request.get(`/${name}/pet/12`);
    expect(pet.status()).toBe(200);
    expect(pet.headers()['content-type']).toBe('application/json');
    expect(await pet.json()).toMatchObject({ name: expect.any(String), photoUrls: expect.any(Array) });
    // A path written out answers before the one whose parameter would take it.
    expect(Array.isArray(await (await request.get(`/${name}/pet/findByStatus`)).json())).toBe(true);
    const missing = await request.get(`/${name}/pet/12`, { headers: { Prefer: 'code=404' } });
    expect(missing.status()).toBe(404);
  });
}

test('a reference that leads outside the document is said, and nothing is sent to it', async ({ request }) => {
  const heard = [];
  const outside = createServer((req, res) => {
    heard.push(req.url);
    res.end('{"type": "string"}');
  });
  await new Promise((resolve) => outside.listen(0, '127.0.0.1', resolve));
  const address = `http://127.0.0.1:${outside.address().port}/pet.json`;
  try {
    const { service, skipped } = await read(
      request,
      JSON.stringify({
        openapi: '3.0.3',
        info: { title: 'Outside' },
        servers: [{ url: `http://127.0.0.1:${outside.address().port}` }],
        paths: {
          '/pets': {
            get: { responses: { 200: { content: { 'application/json': { schema: { $ref: address } } } } } },
          },
        },
      }),
    );
    expect(service.rules).toHaveLength(1);
    expect(skipped).toEqual([{ place: 'GET /pets 200', reason: expect.stringContaining(address) }, expect.anything()]);
    expect(heard).toEqual([]);
  } finally {
    outside.close();
  }
});

test('a document that is not a description is refused with why', async ({ request }) => {
  const response = await request.post('/api/import/openapi', { data: { document: 'openapi: [' } });
  expect(response.status()).toBe(400);
  expect((await response.json()).error).toContain('neither valid JSON nor valid YAML');
});

const ORDERS = `openapi: 3.0.3
info:
  title: Orders
paths:
  /orders:
    get:
      responses:
        "200":
          content:
            application/json:
              schema:
                type: array
                items: { $ref: "#/components/schemas/Order" }
  /orders/{id}:
    get:
      responses:
        "200":
          content:
            application/json:
              schema: { $ref: "#/components/schemas/Order" }
        "404":
          content:
            application/json:
              example: { error: Order not found }
    delete:
      responses:
        "204": {}
  /orders/{id}/invoice:
    get:
      responses:
        "200":
          content:
            application/pdf: {}
components:
  schemas:
    Order:
      type: object
      properties:
        id: { type: string, format: uuid }
        createdAt: { type: string, format: date-time }
        city: { type: string }
        quantity: { type: integer, minimum: 1 }
`;

test('the refusal and the remarks are in the language of the request', async ({ request }) => {
  const headers = { 'Accept-Language': 'fr' };
  const refused = await request.post('/api/import/openapi', { headers, data: { document: 'openapi: [' } });
  expect((await refused.json()).error).toContain("Ce document n'est ni du JSON ni du YAML");
  const { skipped } = await (await request.post('/api/import/openapi', { headers, data: { document: ORDERS } })).json();
  expect(skipped[0].reason).toContain('Le document ne donne aucun exemple de ce corps');
});

test.describe('The import screen', () => {
  test('the Petstore file becomes a service that answers, less the rule left out', async ({ page, request }) => {
    await page.goto('/');
    await page.getByTestId('app-import-api-button').click();
    await page
      .getByTestId('api-importer-file')
      .setInputFiles(new URL('../../src/server/openapi/public/petstore-3.yaml', import.meta.url).pathname);
    const draft = page.getByTestId('api-importer-draft');
    await expect(draft).toBeVisible();
    await draft.getByLabel('GET /pet/findByTags 200', { exact: true }).uncheck();
    await page.getByTestId('service-form-name-input').fill('petstore-screen');
    created.push('petstore-screen');
    await page.getByTestId('service-form-submit-button').click();
    await expect(page.locator('main[data-view="detail"]')).toBeVisible();

    const saved = await (await request.get('/api/services/petstore-screen')).json();
    const names = saved.rules.map((rule) => rule.name);
    expect(names).toContain('GET /pet/findByStatus 200');
    expect(names).not.toContain('GET /pet/findByTags 200');
    expect(await (await request.get('/petstore-screen/pet/12')).json()).toMatchObject({ name: expect.any(String) });
  });

  test('a pasted description is read, sorted and created from the keyboard', async ({ page, request }) => {
    await page.goto('/');
    await page.getByTestId('app-import-api-button').focus();
    await page.keyboard.press('Enter');
    await page.getByTestId('api-importer-text').fill(ORDERS);
    await page.keyboard.press('Tab');
    await expect(page.getByTestId('api-importer-read-button')).toBeFocused();
    await page.keyboard.press('Enter');
    // The focus goes to the title of the draft, above its rules.
    await expect(page.getByRole('heading', { name: '5 rules read in the document' })).toBeFocused();
    await page.getByTestId('api-importer-skipped').getByText('1 remark').click();
    await docsScreenshot(
      page,
      'api-import-draft.png',
      '[data-testid="api-importer-count"], [data-testid="api-importer-skipped"]',
    );
    await page.getByTestId('api-importer-all-button').focus();
    await page.keyboard.press('Tab');
    await page.keyboard.press('Tab');
    await expect(page.getByTestId('api-importer-rule-0')).toBeFocused();
    await page.keyboard.press('Space');
    await expect(page.getByTestId('api-importer-count')).toHaveText('4 of 5 chosen');
    await page.keyboard.press('Space');
    created.push('orders');
    await page.getByTestId('service-form-name-input').focus();
    await page.keyboard.press('Enter');
    await expect(page.locator('main[data-view="detail"]')).toBeVisible();
    const order = await request.get('/orders/orders/7', { headers: { Prefer: 'code=404' } });
    expect(order.status()).toBe(404);
    expect(await order.json()).toEqual({ error: 'Order not found' });
    expect((await request.delete('/orders/orders/7')).status()).toBe(204);
  });

  test('a document that cannot be read says why and leaves the text to correct', async ({ page }) => {
    await page.goto('/');
    await page.getByTestId('app-import-api-button').click();
    await page.getByTestId('api-importer-text').fill('openapi: [');
    await page.getByTestId('api-importer-read-button').click();
    await expect(page.getByTestId('api-importer-error')).toContainText('neither valid JSON nor valid YAML');
    await expect(page.getByTestId('api-importer-text')).toHaveValue('openapi: [');
  });
});
