// The JavaScript helper against a real instance: the one at MIMICWAY_URL, whose services it replaces. Its Java twin is
// judged by the same mocks (helpers/java/src/test).
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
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
  await call('POST', `/shop/form?${new URLSearchParams({ q: HARD })}`, form, {
    'X-Run': 'seven "7"',
  });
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

test('a number of calls over the one expected is a failure', async () => {
  await call('GET', '/shop/items/1');
  await call('GET', '/shop/items/1');
  const items = calls('GET', '/shop/items/{id}');
  for (const [expected, said] of [
    [items.never(), 'exactly 0'],
    [items.times(1), 'exactly 1'],
    [items.atMost(1), 'at most 1'],
  ]) {
    await assert.rejects(mimicway.verify(expected), {
      name: 'AssertionError',
      message: `Calls expected: ${said}; found: 2.`,
    });
  }
  await mimicway.verify(items.atLeast(2).atMost(2));
});

test('what a test never set is refused, not looked for', async () => {
  const pay = calls('POST', '/shop/json');
  for (const wrong of [
    () => calls('POST', undefined),
    () => calls(undefined, '/shop/json'),
    () => pay.times(undefined),
    () => pay.atMost(undefined),
    () => pay.atLeast(NaN),
    () => pay.times(-1),
    () => pay.withJson('/id', undefined),
    () => pay.withJson(undefined, 1),
    () => pay.withHeader('X-Id', null),
    () => pay.withQuery('q', NaN),
    () => pay.withJson('/o', { a: 1 }),
    () => pay.withFormField('l', [1, 2]),
  ]) {
    assert.throws(wrong, TypeError, String(wrong));
  }
  for (const wrong of [undefined, null, [], { count: undefined }, { conditions: { all_of: undefined } }]) {
    await assert.rejects(mimicway.verify(wrong), TypeError);
  }
});

test('a check after somebody else started again is refused', async () => {
  await call('DELETE', '/shop/items/1');
  await new Mimicway(mimicway.url).reset();
  await assert.rejects(mimicway.verify(calls('DELETE', '/shop/items/1').never()), /answered 409.*started again/);
});

test('files larger than a request of the management API are loaded', async () => {
  const bytes = Buffer.alloc(3_000_000, 'mimicway');
  const digest = createHash('sha256').update(bytes).digest('hex');
  const shop = JSON.parse(await readFile(SHOP, 'utf8'));
  shop.services[0].rules.push({
    name: 'large',
    method: 'GET',
    sub_path: '/large',
    action: 'mock',
    conditions: {},
    response: {
      status: 200,
      body: [],
      file: { sha256: digest, name: 'large' },
    },
  });
  shop.files = { ...shop.files, [digest]: bytes.toString('base64') };
  const dir = await mkdtemp(join(tmpdir(), 'mimicway-'));
  const file = join(dir, 'large.json');
  try {
    await writeFile(file, JSON.stringify(shop));
    await mimicway.load(file);
  } finally {
    await rm(dir, { recursive: true });
  }
  assert.ok(Buffer.from(await (await call('GET', '/shop/large')).arrayBuffer()).equals(bytes));
});

test('the token goes with every call, and in no message', async () => {
  const seen = [];
  const server = createServer((request, response) => {
    seen.push([request.url, request.headers.authorization]);
    response.end('{"reset": 7, "verified": true}');
  });
  await new Promise((listening) => server.listen(0, '127.0.0.1', listening));
  try {
    const known = new Mimicway(`http://127.0.0.1:${server.address().port}`, {
      token: 'mw_secret\n',
    });
    await known.reset();
    await known.verify(calls('GET', '/'));
    assert.deepEqual(seen, [
      ['/api/runtime/reset', 'Bearer mw_secret'],
      ['/api/verify', 'Bearer mw_secret'],
    ]);
  } finally {
    server.close();
  }
  for (const token of ['mw_se\ncret', '', null, 'mw_sécret']) {
    assert.throws(
      () => new Mimicway('http://localhost', { token }),
      (error) => error instanceof TypeError && !error.message.includes('cret'),
    );
  }
});

test('a check that means nothing is neither a success nor a failure of the application', async () => {
  await assert.rejects(mimicway.verify(calls('GET', '/shpo/items/{id}').never()), (error) => {
    assert.equal(error.name, 'Error');
    assert.match(error.message, /\/api\/verify answered 400.*\/shpo\/items/);
    return true;
  });
});
