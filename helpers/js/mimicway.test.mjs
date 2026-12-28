// The JavaScript helper against a real instance: the one at MIMICWAY_URL, whose services it replaces. Its Java twin is
// judged by the same mocks (helpers/java/src/test).
import assert from 'node:assert/strict';
import { beforeEach, test } from 'node:test';
import { Mimicway, calls } from './mimicway.mjs';

const mimicway = new Mimicway(`${process.env.MIMICWAY_URL ?? 'http://localhost:7342'}/`);
const SHOP = new URL('../java/src/test/resources/shop.json', import.meta.url);
// What a text must survive: JSON, control characters, other scripts.
const HARD = 'a"b\\c\n\t\u0001 \\" $1 é 漢 😀 </x>';

const call = (method, path, body, headers) => fetch(mimicway.url + path, { method, body, headers });

beforeEach(() => mimicway.load(SHOP));

test('the services, their files and their long numbers are loaded', async () => {
  const invoice = await call('GET', '/shop/invoice');
  assert.deepEqual(Buffer.from(await invoice.arrayBuffer()), Buffer.from([0x25, 0x50, 0x44, 0x46, 0, 0xff]));
  assert.match(await (await call('GET', '/shop/items/1')).text(), /9007199254740993/);
});

test('the calls of a test are its own, and loading starts again', async () => {
  await call('DELETE', '/shop/items/1');
  await mimicway.verify(calls('DELETE', '/shop/items/{id}').times(1));
  await mimicway.reset();
  await mimicway.verify(calls('DELETE', '/shop/items/{id}').never());
  await call('DELETE', '/shop/items/1');
  await mimicway.load(SHOP);
  await mimicway.verify(calls('DELETE', '/shop/*').never());
  assert.equal((await call('GET', '/shop/items/1')).status, 200);
});

test('each part of a call is read as it was sent', async () => {
  const form = new URLSearchParams({ f: HARD });
  await call('POST', '/shop/json', JSON.stringify({ a: { b: HARD }, n: 42, yes: true }));
  await call('POST', `/shop/form?${new URLSearchParams({ q: HARD })}`, form, { 'X-Run': 'seven "7"' });
  await call('POST', '/shop/xml', "<s:order xmlns:s='urn:x'><s:id>42</s:id></s:order>");
  await mimicway.verify(calls('POST', '/shop/json').withJson('/a/b', HARD).withJson('/n', 42).withJson('/yes', true));
  const sent = calls('POST', '/shop/form').withQuery('q', HARD).withFormField('f', HARD);
  await mimicway.verify(sent.withHeader('X-Run', 'seven "7"').times(1));
  await mimicway.verify(calls('POST', '/shop/xml').withXml('order/id', 42).atLeast(1).atMost(1));
  await mimicway.verify(calls('POST', '/shop/json').withJson('/n', 42).withJson('/yes', false).never());
  await mimicway.verify({ service: 'shop', count: 3 });
});

test('a failure says what was called instead', async () => {
  await call('GET', '/shop/items/7');
  await assert.rejects(mimicway.verify(calls('POST', '/shop/items/{id}').times(2)), {
    name: 'AssertionError',
    message: 'Calls expected: exactly 2; found: 0. Nearest calls: GET /shop/items/7 (404).',
  });
});

test('a check that means nothing is neither a success nor a failure of the application', async () => {
  await assert.rejects(mimicway.verify(calls('GET', '/shpo/items/{id}').never()), (error) => {
    assert.equal(error.name, 'Error');
    assert.match(error.message, /\/api\/verify answered 400.*\/shpo\/items/);
    return true;
  });
});
