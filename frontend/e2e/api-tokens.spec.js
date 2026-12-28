import { docsScreenshot } from './docs-screenshot.js';
import { PASSWORD, startRealm } from './fake-realm.mjs';
import { test, expect } from './fixtures.mjs';
import { startInstance } from './own-instance.mjs';

// API tokens, from the screen to the script: created by a super-admin who signs in, used by calls that hold nothing
// else, revoked. On an instance of its own, with authentication and a realm that signs users in.
test.describe('API tokens', () => {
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

  test('a script reads and writes with its token, until it is revoked', async ({ page, request }) => {
    const api = `${instance.baseUrl}/api`;
    await signIn(page, 'alice');
    await page.getByTestId('app-nav-groups-button').click();
    await page.getByTestId('group-manager-new-group-button').click();
    await page.getByTestId('group-manager-name-input').fill('orders');
    await page.getByTestId('group-manager-create-submit-button').click();
    await expect(page.getByTestId('group-manager-card-orders')).toBeVisible();

    await page.getByTestId('app-configuration').click();
    await page.getByTestId('app-nav-tokens-button').click();
    await expect(page.getByTestId('token-manager-empty-message')).toBeVisible();
    const create = async (name, scope) => {
      await page.getByTestId('token-manager-name-input').fill(name);
      await page.getByTestId('token-manager-scope-select').selectOption(scope);
      await page.getByTestId('token-manager-group-orders').check();
      await page.getByTestId('token-manager-create-button').click();
      await expect(page.getByTestId(`token-manager-item-${name}`)).toBeVisible();
      await expect(page.getByTestId('token-manager-created').first()).toContainText(`"${name}"`);
      return page.getByTestId('token-manager-secret').first().innerText();
    };
    // Without a group, the server says what is missing.
    await page.getByTestId('token-manager-name-input').fill('ci-deploy');
    await page.getByTestId('token-manager-create-button').click();
    await expect(page.getByTestId('token-manager-error')).toContainText('at least one group');

    const reader = await create('ci-tests', 'read');
    await expect(page.getByTestId('notification')).toBeHidden();
    await docsScreenshot(page, 'api-tokens.png', '.token-form, .token-created');
    const writer = await create('ci-deploy', 'write');
    expect(reader).not.toBe(writer);
    // The first one can still be copied.
    await expect(page.getByTestId('token-manager-secret').last()).toHaveText(reader);

    const as = (token) => ({ headers: { authorization: `Bearer ${token}` } });
    const service = {
      name: 'stock',
      listen_path: '',
      real_target_url: '',
      is_mocked: true,
      rewrite_directory_urls: false,
      group_name: 'orders',
      wsdl_mode: 'auto',
      rules: [],
    };
    const refused = await request.post(`${api}/services`, { ...as(reader), data: service });
    expect(refused.status()).toBe(403);
    expect(await refused.json()).toEqual({ error: 'This API token only reads.' });
    expect((await request.post(`${api}/services`, { ...as(writer), data: service })).status()).toBe(201);
    const services = await (await request.get(`${api}/services`, as(reader))).json();
    expect(services.map((s) => s.name)).toEqual(['stock']);

    await page.getByTestId('token-manager-revoke-button-ci-deploy').click();
    await page.getByRole('dialog').getByRole('button', { name: 'Revoke' }).click();
    await expect(page.getByTestId('token-manager-item-ci-deploy')).toBeHidden();
    expect((await request.get(`${api}/services`, as(writer))).status()).toBe(401);
    expect((await request.get(`${api}/services`, as(reader))).status()).toBe(200);
  });

  test('someone who is not a super-admin has no way in', async ({ page }) => {
    await signIn(page, 'bob');
    await page.getByTestId('app-configuration').click();
    await expect(page.getByTestId('app-import-button')).toBeVisible();
    await expect(page.getByTestId('app-nav-tokens-button')).toBeHidden();
  });
});
