import { test, expect } from './fixtures.mjs';
import { readFileSync } from 'node:fs';
import http from 'node:http';

// One action of an application calls three services in a row: the log draws them in order, says who answered each, and
// saves the drawing and its text.
const ROOT = 'http://localhost:7342';
const TRACE = '4bf92f3577b34da6a3ce929d0e0e4736';

test('the calls of one trace are drawn in order, with who answered them', async ({ page, request }) => {
  const backend = http.createServer((req, res) => {
    res.writeHead(202);
    res.end('stock');
  });
  await new Promise((resolve) => backend.listen(0, '127.0.0.1', resolve));
  const service = (name, more) => ({
    name,
    listen_path: '',
    real_target_url: '',
    is_mocked: true,
    wsdl_mode: 'auto',
    rules: [
      {
        name: 'any',
        method: 'GET',
        action: 'mock',
        conditions: {},
        response: { body: [{ type: 'Literal', value: name }] },
      },
    ],
    ...more,
  });
  const relayed = { is_mocked: false, real_target_url: `http://127.0.0.1:${backend.address().port}`, rules: [] };
  const services = [service('basket'), service('stock', relayed), service('payment', { rules: [] })];
  // A character no XML file may hold, sent as it is, in one of the longest paths the server takes.
  const hostile = () =>
    new Promise((resolve, reject) => {
      const path = Buffer.from(`/basket/\uffff${'a'.repeat(50_000)}`).toString('latin1');
      const headers = { traceparent: `00-${TRACE}-00f067aa0ba902b7-01` };
      http.get(ROOT, { path, headers }, (res) => resolve(res.resume().statusCode)).on('error', reject);
    });
  try {
    for (const one of services) {
      expect((await request.post(`${ROOT}/api/services`, { data: one })).status()).toBe(201);
    }
    const call = (path, trace) =>
      request.get(`${ROOT}${path}`, { headers: trace ? { traceparent: `00-${trace}-00f067aa0ba902b7-01` } : {} });
    expect((await call('/basket/items', TRACE)).status()).toBe(200);
    // Another action, in the middle of the first one.
    await call('/basket/other');
    expect((await call('/stock/items/3', TRACE)).status()).toBe(202);
    expect((await call('/payment/pay', TRACE)).status()).toBe(404);

    await page.goto('/');
    await page.getByRole('button', { name: 'Logs' }).click();
    await page.getByTestId('request-log-sequence-button').click();
    await page.getByTestId('call-sequence-action').selectOption(TRACE);

    const calls = page.getByTestId('call-sequence-call');
    await expect(calls).toHaveCount(3);
    const asked = ['1. GET /basket/items', '2. GET /stock/items/3', '3. GET /payment/pay'];
    for (const [at, text] of asked.entries()) await expect(calls.nth(at)).toContainText(text);
    // Dashed for an imitation, solid for what is real.
    const dashes = await calls
      .locator('line')
      .evaluateAll((lines) => lines.map((line) => getComputedStyle(line).strokeDasharray));
    expect(dashes[0]).not.toBe('none');
    expect(dashes.slice(1)).toEqual(['none', 'none']);

    const rows = page.getByTestId('call-sequence-table').locator('tbody tr');
    await expect(rows).toHaveCount(3);
    for (const [at, words] of [
      ['basket', 'GET /basket/items', 'mock', '200'],
      ['stock', 'GET /stock/items/3', 'relayed to the real service', '202'],
      ['payment', 'GET /payment/pay', 'no answer of a rule', '404'],
    ].entries()) {
      for (const word of words) await expect(rows.nth(at)).toContainText(word);
      await expect(rows.nth(at)).toContainText(/\d+ ms/);
    }

    const saved = async (button) => {
      const [download] = await Promise.all([page.waitForEvent('download'), page.getByTestId(button).click()]);
      return readFileSync(await download.path(), 'utf8');
    };
    const text = await saved('call-sequence-save-text');
    expect(text).toMatch(
      /1\..*basket.*mock\n2\..*stock.*relayed to the real service\n3\..*payment.*no answer of a rule\n$/s,
    );

    // Read without the page: its own colours, and the same words.
    const svg = await saved('call-sequence-save-svg');
    const read = await page.evaluate((svg) => {
      const drawing = new DOMParser().parseFromString(svg, 'image/svg+xml');
      const line = drawing.querySelector('g line');
      return {
        root: drawing.documentElement.nodeName,
        words: drawing.documentElement.textContent,
        dashes: line.getAttribute('stroke-dasharray'),
        colour: line.getAttribute('stroke'),
        left: svg.includes('var(') || svg.includes('class='),
      };
    }, svg);
    expect(read.root).toBe('svg');
    for (const words of asked) expect(read.words).toContain(words);
    expect(read.dashes).toBe(dashes[0]);
    expect(read.colour).toMatch(/^rgb/);
    expect(read.left).toBe(false);

    // Reading the log again keeps the action chosen, and draws what came since.
    expect(await hostile()).toBe(200);
    await call('/basket/later');
    await page.getByTestId('request-log-refresh-button').click();
    await expect(calls).toHaveCount(4);
    await expect(page.getByTestId('call-sequence-action')).toHaveValue(TRACE);
    await expect(calls.nth(3)).toContainText('4. GET /basket/\\u{ffff}');
    const last = await saved('call-sequence-save-svg');
    const root = (svg) => new DOMParser().parseFromString(svg, 'image/svg+xml').documentElement.nodeName;
    expect(await page.evaluate(root, last)).toBe('svg');
  } finally {
    for (const { name } of services) await request.delete(`${ROOT}/api/services/${name}`);
    backend.closeAllConnections();
    await new Promise((done) => backend.close(done));
  }
});
