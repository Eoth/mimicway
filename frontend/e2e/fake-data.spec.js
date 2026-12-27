import { test, expect } from './fixtures.mjs';

test('two services keep their own fake data in rules and in the tester', async ({ page, request }) => {
  // Alone in its worker, it is the first to audit the screens it goes through, which takes longer than the scenario.
  test.slow();
  await request.delete('/api/config/reset');
  const countries = [
    ['en-US', /^21255501\d\d$/, /^FR76/],
    ['de-DE', /^03023125\d{3}$/, /^DE/],
  ];
  for (const [name, phone, iban] of countries) {
    await page.goto('/');
    await page.getByTestId('app-add-service-button').click();
    await page.getByTestId('service-form-name-input').fill(name);
    await page.getByRole('switch', { name: 'Purely mocked service' }).click();
    await page.getByLabel('Fake data locale').selectOption(name);
    const saved = page.waitForResponse(
      (res) => res.request().method() === 'POST' && res.url().endsWith('/api/services'),
    );
    await page.getByTestId('service-form-submit-button').click();
    expect((await saved).ok()).toBe(true);
    const path = '/api/services/' + name;
    const service = await (await request.get(path)).json();
    expect(service.fake_data_locale).toBe(name);
    const rule = {
      name: 'contact',
      method: 'GET',
      action: 'mock',
      script: 'fake("Iban")',
      conditions: { all_of: [], any_of: [] },
      response: {
        status: 200,
        headers: [{ name: 'X-Phone', value: '{{fake.PhoneNumber}}' }],
        body: [
          { type: 'FakeData', kind: { type: 'PhoneNumber' } },
          { type: 'Template', template: '|{{script}}|{{fake.Iban}}' },
        ],
      },
    };
    expect((await request.put(path, { data: { ...service, rules: [rule] } })).ok()).toBe(true);
    const replay = await (
      await request.post('/api/rule-test', {
        data: {
          ...rule,
          fake_data_locale: name,
          response_headers: rule.response.headers,
          request: { method: 'GET', remaining_path: '' },
        },
      })
    ).json();
    expect(replay.response_headers[0].value).toMatch(phone);
    expect(replay.script_results[0].value).toMatch(iban);
  }
  for (const [name, phone, iban] of countries) {
    const res = await request.get('/' + name);
    expect(res.headers()['x-phone']).toMatch(phone);
    const [number, script, template] = (await res.text()).split('|');
    expect(number).toMatch(phone);
    expect(script).toMatch(iban);
    expect(template).toMatch(iban);
  }
});
