import { auditScreen, test, expect } from './fixtures.mjs';
import { freePort, startInstance } from './own-instance.mjs';
import { signInThere, startProvider } from './openid-provider.mjs';

// Signing in on the page of an OpenID Connect provider (decision 8), in a browser, with a provider written by others.
// The password form, which the KEYCLOAK_* variables keep, is the one of api-tokens.spec.js.
const PEOPLE = {
  olivia: { preferred_username: 'olivia', groups: ['ops'] },
  dave: { preferred_username: 'dave', groups: ['dev'] },
  // Another account, to which the provider gives the name of the first one.
  newcomer: { preferred_username: 'dave', groups: ['dev'] },
  stranger: { preferred_username: 'stranger', groups: [] },
};

for (const [title, options] of [
  ['the UserInfo endpoint says who it is', {}],
  ['the ID token says who it is, to a client with a secret', { secret: 'a secret: 100% & "more"', inIdToken: true }],
]) {
  test.describe(`Sign-in on the page of a provider: ${title}`, () => {
    let provider;
    let instance;

    test.beforeAll(async () => {
      const port = await freePort();
      provider = await startProvider({ home: `http://127.0.0.1:${port}/`, people: PEOPLE, ...options });
      const groups = { OIDC_SIGN_IN_GROUPS: 'ops, dev', OIDC_ADMIN_GROUPS: 'ops' };
      instance = await startInstance({ ...provider.settings, ...groups }, port);
    });

    test.afterAll(async () => {
      await instance?.stop();
      provider?.stop();
    });

    const open = async (page) => {
      await page.goto(instance.baseUrl + '/');
      await expect(page.getByTestId('login-provider-button')).toBeVisible();
    };
    const signIn = async (page, login) => {
      await open(page);
      await page.getByTestId('login-provider-button').click();
      await signInThere(page, login);
      await page.waitForURL(`${instance.baseUrl}/`);
    };
    // Someone else, in a browser of their own.
    const elsewhere = async (browser, login) => {
      const context = await browser.newContext({ locale: 'en-US' });
      const page = await context.newPage();
      await signIn(page, login);
      return page;
    };

    test('a person signs in there, works here, and signs out', async ({ page }) => {
      await open(page);
      await expect(page.locator('input')).toHaveCount(0);
      await expect(page.locator('.login-card')).toContainText('127.0.0.1');
      expect((await auditScreen(page)).violations).toEqual([]);

      await signIn(page, 'olivia');
      await expect(page.getByTestId('app-user-badge')).toContainText('olivia');
      // A group of the provider makes her a super-admin.
      await expect(page.getByTestId('app-configuration')).toBeVisible();
      const kept = await page.evaluate(() => JSON.stringify([{ ...localStorage }, { ...sessionStorage }]));
      expect(kept).not.toContain('mimicway-s');
      expect(await page.context().cookies(instance.baseUrl)).toEqual(
        expect.not.arrayContaining([expect.objectContaining({ value: expect.stringContaining('mimicway') })]),
      );

      const sent = page.waitForRequest('**/api/auth/logout');
      await page.getByTestId('app-logout-button').click();
      const session = (await sent).headers().authorization;
      await expect(page.getByTestId('login-signed-out')).toContainText('not of 127.0.0.1');
      expect((await auditScreen(page)).violations).toEqual([]);
      await expect
        .poll(async () => {
          const headers = { authorization: session };
          return (await page.request.get(`${instance.baseUrl}/api/services`, { headers })).status();
        })
        .toBe(401);

      // The provider still knows her: no password this time.
      await page.getByTestId('login-provider-button').click();
      await expect(page.getByTestId('app-user-badge')).toContainText('olivia');
    });

    test('no password is taken here, and an account outside the groups is refused in words', async ({ page }) => {
      const typed = { username: 'olivia', password: 'any' };
      const answer = await page.request.post(`${instance.baseUrl}/api/auth/login`, { data: typed });
      expect(answer.status()).toBe(400);

      await signIn(page, 'stranger');
      await expect(page.getByTestId('login-form-error')).toContainText('not one of those that may use');
      await expect(page.getByTestId('login-provider-button')).toBeEnabled();
    });

    test('a link that carries the sign-in of someone else signs nobody in', async ({ page, browser }) => {
      // Whoever made the link stopped on the way back, with a code that nobody used.
      const context = await browser.newContext({ locale: 'en-US' });
      const theirs = await context.newPage();
      await theirs.route('**/api/auth/finish', (route) => route.abort());
      const wayBack = theirs.waitForRequest((request) => request.url().startsWith(`${instance.baseUrl}/?code=`));
      await signIn(theirs, 'olivia');
      const link = (await wayBack).url();
      await context.close();

      const asked = [];
      page.on('request', (request) => asked.push(new URL(request.url()).pathname));
      await page.goto(link);
      await expect(page.getByTestId('login-form-error')).toContainText('not started from this page');
      expect(page.url()).toBe(`${instance.baseUrl}/`);
      expect(asked).not.toContain('/api/auth/finish');

      // Nor in a browser that has a sign-in of its own under way.
      await page.getByTestId('login-provider-button').click();
      await expect(page.locator('input[name="login"]')).toBeVisible();
      await page.goto(link);
      await expect(page.getByTestId('login-form-error')).toContainText('in another window');
      await expect(page.getByTestId('app-user-badge')).toBeHidden();
    });

    test('a name that a group holds stays with its first account', async ({ page, browser }) => {
      const dave = await elsewhere(browser, 'dave');
      await expect(dave.getByTestId('app-user-badge')).toContainText('dave');
      await dave.context().close();

      await signIn(page, 'olivia');
      await page.getByTestId('app-nav-groups-button').click();
      await page.getByTestId('group-manager-new-group-button').click();
      await page.getByTestId('group-manager-name-input').fill('orders');
      await page.getByTestId('group-manager-create-submit-button').click();
      await expect(page.getByTestId('group-manager-card-orders')).toBeVisible();
      await page.getByTestId('group-manager-manage-button-orders').click();
      await page.getByTestId('group-manager-new-member-input-orders').fill('dave');
      await page.getByTestId('group-manager-add-member-button-orders').click();
      await expect(page.getByTestId('group-manager-new-member-input-orders')).toHaveValue('');

      const newcomer = await elsewhere(browser, 'newcomer');
      await expect(newcomer.getByTestId('login-form-error')).toContainText('"dave" is the one of another account');
      await newcomer.context().close();
      const again = await elsewhere(browser, 'dave');
      await expect(again.getByTestId('app-user-badge')).toContainText('dave');
      await again.context().close();
    });

    test('whoever gives up on the page of the provider is told so here', async ({ page }) => {
      await open(page);
      await page.getByTestId('login-provider-button').click();
      await page.getByRole('link', { name: /cancel/i }).click();
      await expect(page.getByTestId('login-form-error')).toContainText('(access_denied)');
      expect(page.url()).toBe(`${instance.baseUrl}/`);
    });
  });
}
