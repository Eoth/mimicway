// The files of the interface that the binary embeds go compressed to a client that accepts gzip, and plain to another:
// read on the wire, since a browser and `fetch` decompress without a word.
import { get } from 'node:http';
import { gunzipSync } from 'node:zlib';
import { test, expect } from './fixtures.mjs';

function read(url, headers = {}) {
  return new Promise((resolve, reject) => {
    get(url, { headers }, (response) => {
      const chunks = [];
      response.on('data', (chunk) => chunks.push(chunk));
      response.on('end', () => resolve({ headers: response.headers, body: Buffer.concat(chunks) }));
    }).on('error', reject);
  });
}

test('the main script is sent compressed to a client that accepts gzip, plain to another', async ({ page }) => {
  await page.goto('/');
  const script = await page
    .locator('script[type="module"][src]')
    .first()
    .evaluate((element) => element.src);
  const plain = await read(script);
  const compressed = await read(script, { 'Accept-Encoding': 'gzip, br' });

  expect(plain.headers['content-encoding']).toBeUndefined();
  expect(compressed.headers['content-encoding']).toBe('gzip');
  for (const { headers } of [plain, compressed]) {
    expect(headers.vary.toLowerCase()).toContain('accept-encoding');
    expect(headers['content-type']).toBe('text/javascript; charset=utf-8');
  }
  expect(Number(compressed.headers['content-length'])).toBe(compressed.body.length);
  expect(gunzipSync(compressed.body).equals(plain.body)).toBe(true);
  expect(compressed.body.length).toBeLessThan(plain.body.length / 2);
});
