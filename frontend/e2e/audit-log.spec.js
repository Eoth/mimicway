import { readFileSync } from 'node:fs';
import { docsScreenshot } from './docs-screenshot.js';
import { PASSWORD, startRealm } from './fake-realm.mjs';
import { test, expect } from './fixtures.mjs';
import { startInstance } from './own-instance.mjs';

// Who changed what, from the change to the screen: made by a super-admin, by a member of a group and by a script with
// its token, read by the super-admin alone. On an instance of its own, with a realm that signs users in.
test.describe('Audit log', () => {
  let realm;
  let instance;

  test.beforeAll(async () => {
    realm = await startRealm('alice');
    instance = await startInstance(realm.settings);
  });

  test.afterAll(async () => {
    await instance?.stop();
    realm?.stop();
  });

  async function signIn(page, username) {
    await page.goto(instance.baseUrl + '/');
    await page.getByTestId('login-form-username-input').fill(username);
    await page.getByTestId('login-form-password-input').fill(PASSWORD);
    await page.getByTestId('login-form-submit-button').click();
    await expect(page.getByTestId('app-user-badge')).toContainText(username);
  }

  const rule = (status) => ({
    name: 'one price',
    method: 'GET',
    action: 'mock',
    sub_path: '/prices/{id}',
    conditions: { all_of: [], any_of: [] },
    response: {
      status,
      headers: [{ name: 'Content-Type', value: 'application/json' }],
      body: [{ type: 'Literal', value: '{"price": 12}' }],
    },
  });
  const service = (status) => ({
    name: 'prices',
    listen_path: '',
    real_target_url: '',
    is_mocked: true,
    rewrite_directory_urls: false,
    group_name: 'shop',
    wsdl_mode: 'auto',
    rules: [rule(status)],
  });

  test('each change has its author, and the lines that differ', async ({ page, request }) => {
    const api = `${instance.baseUrl}/api`;
    const done = async (call, status) => {
      const answer = await call;
      expect(answer.status(), await answer.text()).toBe(status);
      return answer.json();
    };
    const signedIn = async (username) => {
      const answer = await request.post(`${api}/auth/login`, { data: { username, password: PASSWORD } });
      return { authorization: `Bearer ${(await done(answer, 200)).access_token}` };
    };
    const [alice, bob] = [await signedIn('alice'), await signedIn('bob')];
    const group = { name: 'shop', code: '', admins: ['bob'], members: [] };
    const { code } = await done(request.post(`${api}/groups`, { headers: alice, data: group }), 201);
    await done(request.post(`${api}/services`, { headers: bob, data: service(200) }), 201);
    await done(request.get(`${api}/audit`, { headers: bob }), 403);

    const token = { name: 'ci-deploy', scope: 'write', groups: ['shop'], expires_in_days: 30 };
    const { secret } = await done(request.post(`${api}/tokens`, { headers: alice, data: token }), 201);
    const script = { authorization: `Bearer ${secret}` };
    await done(request.put(`${api}/groups/shop/services/prices`, { headers: script, data: service(503) }), 200);
    // The change is the one that the mock now answers with.
    expect((await request.get(`${instance.baseUrl}/${code}/prices/prices/7`)).status()).toBe(503);

    await signIn(page, 'alice');
    await page.getByTestId('app-configuration').click();
    await page.getByTestId('app-nav-audit-button').click();
    const entries = page.locator('[data-testid^="audit-log-entry-"]');
    await expect(entries).toHaveCount(4);
    await expect(entries.nth(0)).toContainText('API token ci-deploy');
    await expect(entries.nth(0)).toContainText('Service shop / prices changed');
    await expect(entries.nth(1)).toContainText('API token ci-deploy created');
    await expect(entries.nth(2)).toContainText('bob');
    await expect(entries.nth(2)).toContainText('Service shop / prices created');
    await expect(entries.nth(3)).toContainText('alice');
    await expect(entries.nth(3)).toContainText('Group shop created');

    await entries.nth(0).getByTestId('audit-log-change').click();
    const lines = entries.nth(0).getByRole('region');
    await expect(lines).toContainText('+    status: 503');
    await docsScreenshot(page, 'audit-log.png', '[data-testid="audit-log-entry-4"]');

    const downloading = page.waitForEvent('download');
    await page.getByTestId('audit-log-export-button').click();
    const written = readFileSync(await (await downloading).path(), 'utf8');
    expect(written).not.toContain(secret);
    const whole = written.trimEnd().split('\n').map(JSON.parse);
    expect(whole.map((entry) => entry.who)).toEqual([
      { kind: 'user', name: 'alice' },
      { kind: 'user', name: 'bob' },
      { kind: 'user', name: 'alice' },
      { kind: 'token', name: 'ci-deploy' },
    ]);
  });

  test('someone who is not a super-admin has no way in', async ({ page }) => {
    await signIn(page, 'bob');
    await page.getByTestId('app-configuration').click();
    await expect(page.getByTestId('app-import-button')).toBeVisible();
    await expect(page.getByTestId('app-nav-audit-button')).toBeHidden();
  });
});
