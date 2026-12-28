// The pack examples/language-model.json, read by the client shipped beside it (examples/language-model-client.mjs):
// the same streamed answer twice, then each failure as the error an application expects of its transport.
import { readFileSync } from 'node:fs';
import { test, expect } from './fixtures.mjs';
import { docsScreenshot } from './docs-screenshot.js';
import { ask } from '../../examples/language-model-client.mjs';

const API = 'http://localhost:7342/api';
const MODEL = 'http://localhost:7342/dha3h/model/v1';
const pack = JSON.parse(readFileSync(new URL('../../examples/language-model.json', import.meta.url), 'utf8'));
const question = 'What is "a mock"?\nIn one line.';

test.beforeEach(async ({ request }) => {
  await request.delete(`${API}/config/reset`);
  expect((await request.put(`${API}/config`, { data: pack })).status()).toBe(200);
});

test('gives the same answer to the same question and seed, streamed or whole', async ({ request }) => {
  const pieces = [];
  const answer = await ask(MODEL, question, { onPiece: (piece) => pieces.push(piece) });
  expect(pieces.length).toBeGreaterThan(5);
  expect(pieces.join('')).toBe(answer);
  expect(await ask(MODEL, question)).toBe(answer);

  const seeds = await Promise.all([1, 2, 3, 4, 5, 6].map((seed) => ask(MODEL, question, { seed })));
  expect(new Set(seeds).size).toBeGreaterThan(1);

  const body = { model: 'mock-large', messages: [{ role: 'user', content: question }], seed: 1 };
  const stream = () => request.post(`${MODEL}/chat/completions`, { data: { ...body, stream: true } });
  expect(await (await stream()).text()).toBe(await (await stream()).text());
  const whole = await (await request.post(`${MODEL}/chat/completions`, { data: body })).json();
  expect(whole).toMatchObject({
    object: 'chat.completion',
    model: 'mock-large',
    choices: [{ message: { role: 'assistant', content: answer }, finish_reason: 'stop' }],
  });
  expect(whole.usage.total_tokens).toBe(whole.usage.prompt_tokens + whole.usage.completion_tokens);
});

test('shows a client each failure it has to live with', async ({ request }) => {
  const failure = (scenario) =>
    ask(MODEL, question, { scenario, patience: 1000 }).then(
      () => 'answered',
      (error) => ({ name: error.constructor.name, ...error }),
    );
  expect(await failure('rate-limited')).toEqual({ name: 'Refused', status: 429, retryAfter: 1 });
  expect(await failure('overloaded')).toEqual({ name: 'Refused', status: 503, retryAfter: null });
  expect(await failure('wrong-key')).toEqual({ name: 'Refused', status: 401, retryAfter: null });
  expect(await failure('slow-first-token')).toEqual({ name: 'TooSlow' });
  const cut = await failure('stream-cut');
  expect(cut.name).toBe('Interrupted');
  const answer = await ask(MODEL, question);
  expect(cut.text.length).toBeGreaterThan(0);
  expect(answer.startsWith(cut.text) && cut.text.length < answer.length).toBe(true);

  // Without a stream: the same refusals, in the same words.
  const whole = (data, scenario) =>
    request.post(`${MODEL}/chat/completions`, { data, headers: { 'X-Mimicway-Scenario': scenario } });
  const asked = { model: 'mock-large', messages: [{ role: 'user', content: question }] };
  for (const [scenario, status] of [
    ['rate-limited', 429],
    ['overloaded', 503],
    ['wrong-key', 401],
  ]) {
    const refused = await whole(asked, scenario);
    expect(refused.status()).toBe(status);
    expect((await refused.json()).error.message).not.toBe('');
  }
  expect((await whole({ model: 'mock-large' }, 'none')).status()).toBe(400);
  const models = await (await request.get(`${MODEL}/models`)).json();
  expect(models.data.map((model) => model.id)).toEqual(['mock-large', 'mock-small']);
});

test('fails for every client at once when its situation is on', async ({ page }) => {
  await page.goto('/');
  const button = page.getByTestId('situation-button-language-model-stream-cut');
  await button.click();
  await expect(button).toHaveAttribute('aria-pressed', 'true');
  await expect(page.locator('.notification')).toHaveCount(0, { timeout: 10_000 });
  await docsScreenshot(page, 'language-model-situations.png', '[data-testid="situation-bar-language-model"]');
  await expect(ask(MODEL, question)).rejects.toThrow('the stream was cut before its end');
});
