// A WSDL read by the API, then created and called as mocks: the envelopes a client receives are valid for the schemas of
// the document, judged by a validator that knows nothing of Mimicway (soap-judge.mjs).
import { readFileSync } from 'node:fs';
import { test, expect } from './fixtures.mjs';
import { ENVELOPES, envelopeErrors } from './soap-judge.mjs';
import { makeWsdl } from './wsdl-maker.mjs';

const PUBLIC = new URL('../../src/server/wsdl/public/customer-service.wsdl', import.meta.url);
const publicWsdl = readFileSync(PUBLIC, 'utf8');
const publicSchemas = [
  { uri: 'http://customerservice.example.com/', text: /<xs:schema[\s\S]*<\/xs:schema>/.exec(publicWsdl)[0] },
];
const created = [];

test.afterEach(async ({ request }) => {
  for (const name of created.splice(0)) await request.delete(`/api/services/${name}`);
});

/** Calls an operation as a SOAP client does, `element` opening the body. */
function call(request, service, version, element, action, headers) {
  const type = version === 12 ? 'application/soap+xml; charset=utf-8' : 'text/xml; charset=utf-8';
  return request.post(`/${service}`, {
    headers: { 'Content-Type': type, ...(version === 11 && { SOAPAction: `"${action}"` }), ...headers },
    data: `<e:Envelope xmlns:e="${ENVELOPES[version]}"><e:Header/><e:Body>${element}</e:Body></e:Envelope>`,
  });
}

/** The files of a service as a client loads them, from its `?wsdl` alone, each by the address another one gives. */
async function load(request, service) {
  const files = [];
  const addresses = ['?wsdl'];
  for (const address of addresses) {
    const answer = await request.get(address.startsWith('?') ? `/${service}${address}` : address);
    expect(answer.status(), address).toBe(200);
    expect(answer.headers()['content-type']).toBe('text/xml; charset=utf-8');
    const text = await answer.text();
    files.push({ name: address.split('/').pop().replace(/&amp;/g, '&'), text });
    for (const [, next] of text.matchAll(/schemaLocation="([^"]*)"/g))
      if (!addresses.includes(next)) addresses.push(next);
  }
  return files;
}

const getCustomers =
  '<c:getCustomersByName xmlns:c="http://customerservice.example.com/"><name>Ada</name></c:getCustomersByName>';

test('the judge refuses an envelope that breaks its schema, or that says too little or too much', async () => {
  const envelope = (inside) => `<e:Envelope xmlns:e="${ENVELOPES[11]}">${inside}</e:Envelope>`;
  const answer = (inside) =>
    envelope(
      `<e:Body><c:getCustomersByNameResponse xmlns:c="http://customerservice.example.com/">${inside}</c:getCustomersByNameResponse></e:Body>`,
    );
  const right = '<return><customerId>1</customerId><revenue>1</revenue></return>';
  expect(await envelopeErrors(11, [answer(right), answer('')], publicSchemas)).toEqual([]);
  const fault = (code, detail) =>
    envelope(
      `<e:Body><e:Fault><faultcode>${code}</faultcode><faultstring>no</faultstring><detail>${detail}</detail></e:Fault></e:Body>`,
    );
  const gone = (inside) =>
    `<c:NoSuchCustomer xmlns:c="http://customerservice.example.com/">${inside}</c:NoSuchCustomer>`;
  const name = '<customerName>Ada</customerName>';
  expect(await envelopeErrors(11, [fault('e:Server', gone(name))], publicSchemas)).toEqual([]);
  for (const wrong of [
    fault('no name', gone(name)),
    fault('e:Server', gone(name + name)),
    fault('e:Server', '<unknown/>'),
    fault('e:Server', gone(name)).replaceAll(ENVELOPES[11], ENVELOPES[12]),
    answer('<return><customerId>one</customerId><revenue>1</revenue></return>'),
    answer('<return><revenue>1</revenue></return>'),
    answer(right.replace('<return>', '<c:return>').replace('</return>', '</c:return>')),
    envelope(''),
    envelope('<e:Body><unknown/></e:Body>'),
    answer(right).replaceAll(ENVELOPES[11], ENVELOPES[12]),
  ]) {
    expect(await envelopeErrors(11, [answer(right), wrong], publicSchemas), wrong).not.toEqual([]);
  }
});

test('documents drawn at random become mocks whose every envelope is valid for its schema', async ({ request }) => {
  test.slow();
  let judged = 0;
  for (let seed = 1; seed <= 25; seed++) {
    const { files, operations, schemas } = makeWsdl(seed);
    const read = await request.post('/api/import/wsdl', { data: { files } });
    expect(read.status(), `document ${seed}: ${await read.text()}`).toBe(200);
    const { service } = await read.json();
    const failing = operations.filter(({ oneWay }) => !oneWay);
    expect(service.rules).toHaveLength(2 * operations.length + 2 * failing.length + files.length);
    const name = `wsdl-made-${seed}`;
    expect((await request.post('/api/services', { data: { ...service, name } })).status()).toBe(201);
    created.push(name);
    // What the mock serves describes the same service, at its own address.
    const served = await load(request, name);
    expect(served).toHaveLength(files.length);
    const again = await (await request.post('/api/import/wsdl', { data: { files: served } })).json();
    expect(again.service.real_target_url).toMatch(new RegExp(`^http://[^/]+/${name}$`));
    const operationsOf = ({ rules }) => rules.filter((rule) => rule.method === 'POST');
    expect(operationsOf(again.service)).toEqual(operationsOf(service));

    for (const version of [11, 12]) {
      const envelopes = [];
      for (const { name: operation, rpc, oneWay } of operations) {
        const uri = rpc ? 'urn:example:calls' : 'http://example.com/main?a=1&amp;b=2';
        const element = `<x:${operation} xmlns:x="${uri}"/>`;
        const answer = await call(request, name, version, element, `urn:example/${operation}`);
        expect(answer.status(), `document ${seed}, ${operation}`).toBe(oneWay ? 202 : 200);
        if (oneWay) {
          expect(await answer.text()).toBe('');
          continue;
        }
        const type = version === 12 ? 'application/soap+xml; charset=utf-8' : 'text/xml; charset=utf-8';
        expect(answer.headers()['content-type']).toBe(type);
        const envelope = await answer.text();
        // The answer of this operation, not of another one.
        expect(envelope).toContain(`:${operation}${rpc ? 'Response' : 'Answer'}`);
        envelopes.push(envelope);

        const prefer = { Prefer: `fault=${operation}Fault` };
        const fault = await call(request, name, version, element, `urn:example/${operation}`, prefer);
        expect(fault.status()).toBe(500);
        expect(fault.headers()['content-type']).toBe(type);
        const said = await fault.text();
        expect(said).toContain(`:${operation}Fault`);
        envelopes.push(said);
      }
      if (envelopes.length === 0) continue;
      expect(await envelopeErrors(version, envelopes, schemas), `document ${seed}`).toEqual([]);
      judged += envelopes.length;
    }
  }
  expect(judged).toBeGreaterThan(160);
});

test('the refusal and the remarks are in the language of the request', async ({ request }) => {
  const headers = { 'Accept-Language': 'fr' };
  const read = (text) => request.post('/api/import/wsdl', { headers, data: { files: [{ name: 'a.wsdl', text }] } });
  expect((await (await read('<a/>')).json()).error).toBe("Ce n'est pas un document WSDL 1.1.");
  const binding = publicWsdl.replaceAll('http://schemas.xmlsoap.org/wsdl/soap/', 'urn:none');
  expect((await (await read(binding)).json()).error).toContain("Ce binding n'utilise pas SOAP");
});

test.describe('The import screen', () => {
  test('a public WSDL becomes a mock whose envelope is valid for its schema', async ({ page, request }) => {
    await page.goto('/');
    await page.getByTestId('app-import-api-button').click();
    await page.getByTestId('api-importer-file').setInputFiles(PUBLIC.pathname);
    const draft = page.getByTestId('api-importer-draft');
    await expect(draft.getByRole('heading', { name: '4 rules read in the document' })).toBeFocused();
    await page.getByTestId('service-form-name-input').fill('customers-screen');
    created.push('customers-screen');
    await page.getByTestId('service-form-submit-button').click();
    await expect(page.locator('main[data-view="detail"]')).toBeVisible();

    const answer = await call(request, 'customers-screen', 11, getCustomers, '');
    expect(answer.status()).toBe(200);
    const envelope = await answer.text();
    expect(envelope).toContain('<customerId>1</customerId>');
    expect(await envelopeErrors(11, [envelope], publicSchemas)).toEqual([]);
    const update = '<c:updateCustomer xmlns:c="http://customerservice.example.com/"/>';
    expect((await call(request, 'customers-screen', 11, update, '')).status()).toBe(202);
    const prefer = { Prefer: 'fault=NoSuchCustomerException' };
    const fault = await call(request, 'customers-screen', 11, getCustomers, '', prefer);
    expect(fault.status()).toBe(500);
    expect(await envelopeErrors(11, [await fault.text()], publicSchemas)).toEqual([]);
    const [{ text }] = await load(request, 'customers-screen');
    expect(text).toContain('/customers-screen"');
    // No rule answers an operation the document does not have.
    expect((await call(request, 'customers-screen', 11, '<unknown/>', '')).status()).toBe(404);
  });

  test('a file the WSDL imports is named when it is missing, and read when it is chosen too', async ({ page }) => {
    // The first document whose common types are in a file of their own.
    const { files } = [1, 2, 3, 4, 5, 6, 7, 8, 9].map(makeWsdl).find((made) => made.files.length === 2);
    const chosen = files.map(({ name, text }) => ({ name, mimeType: 'text/xml', buffer: Buffer.from(text) }));
    await page.goto('/');
    await page.getByTestId('app-import-api-button').click();
    await page.getByTestId('api-importer-file').setInputFiles(chosen.slice(0, 1));
    const remarks = page.getByTestId('api-importer-skipped');
    await remarks.locator('summary').click();
    await expect(remarks).toContainText('types/common.xsd This file is not in the import');
    await page.getByTestId('api-importer-file').setInputFiles(chosen);
    await expect(page.getByTestId('api-importer-files')).toHaveText('Read together: made.wsdl, common.xsd');
    await expect(page.getByTestId('api-importer-draft')).toBeVisible();
    await expect(remarks).toBeHidden();
  });
});
