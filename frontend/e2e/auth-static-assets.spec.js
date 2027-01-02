import { test, expect } from './fixtures.mjs';
import { docsScreenshot } from './docs-screenshot.js';
import { startInstance } from './own-instance.mjs';
import { readdirSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

// This file starts its own Mimicway, on a port of its own, with AUTH_ENABLED=true: the other specs share the instance
// on :7342, which runs without authentication.
//
// With authentication on, only the management API asks for a token (auth_middleware, src/auth/middleware.rs): the
// files of the interface load without one, or a browser could not even reach the login screen.

const staticDir = fileURLToPath(new URL('../dist', import.meta.url));

test.describe('Auth: the files of the interface load without a token (AUTH_ENABLED=true)', () => {
  let baseUrl;
  let stop;

  test.beforeAll(async () => {
    ({ baseUrl, stop } = await startInstance({
      AUTH_ENABLED: 'true',
      // Never reached, since no login goes to Keycloak here: Mimicway refuses to start with authentication on and these
      // settings empty (AuthConfig::from_env).
      KEYCLOAK_URL: 'http://127.0.0.1:1',
      KEYCLOAK_REALM: 'test-realm',
      KEYCLOAK_CLIENT_ID: 'mimicway',
      SUPER_ADMINS: '',
    }));
  });

  test.afterAll(() => stop?.());

  test('the home page loads without a token and shows the login screen', async ({ page }) => {
    const response = await page.goto(baseUrl + '/');
    expect(response.status()).toBe(200);
    // The login form only shows once the bundle has run, not from the HTML alone: the interface asked
    // /api/auth/status (open without a token), found authentication on, and shows LoginForm.svelte.
    await expect(page.locator('[data-testid="login-form-username-input"]')).toBeVisible();
    await expect(page.locator('[data-testid="login-form-password-input"]')).toBeVisible();
    await docsScreenshot(
      page,
      'authentication-login-screen.png',
      '[data-testid="login-form-username-input"], [data-testid="login-form-submit-button"]',
      { reopenWaitingFor: '[data-testid="login-form-username-input"]' },
    );
  });

  test('a signed-in super-admin sees their name and the reset button', async ({ page }) => {
    // This instance reaches no Keycloak, so the login answer and the data are stubbed in the browser: the test checks
    // how the interface presents a signed-in user. Token validation itself is covered by the server's tests.
    await page.route('**/api/auth/login', (route) =>
      route.fulfill({
        json: { access_token: 'stub-token', refresh_token: null, username: 'alice', is_super_admin: true },
      }),
    );
    await page.route('**/api/services', (route) => route.fulfill({ json: [] }));
    await page.route('**/api/groups', (route) => route.fulfill({ json: [] }));
    // Include both optional features to exercise the longest navigation bar.
    await page.route('**/api/messaging/status', (route) => route.fulfill({ json: { available: true } }));
    await page.route('**/api/tcp/status', (route) => route.fulfill({ json: {} }));
    await page.route('**/api/config/source', (route) => route.fulfill({ json: { read_only: false } }));
    // Asked once signed in, for the foot of the page.
    await page.route('**/api/version', (route) => route.fulfill({ json: { version: '1.2.3' } }));

    await page.goto(baseUrl + '/');
    await page.locator('[data-testid="login-form-username-input"]').fill('alice');
    await page.locator('[data-testid="login-form-password-input"]').fill('not-a-real-password');
    const loginAnswered = page.waitForResponse('**/api/auth/login');
    await page.locator('[data-testid="login-form-submit-button"]').click();
    await loginAnswered;

    await expect(page.locator('[data-testid="app-user-badge"]')).toContainText('alice');
    for (const language of ['fr', 'en']) {
      await page.setViewportSize({ width: 1280, height: 720 });
      await page.getByTestId('app-language-select').selectOption(language);
      await expect(page.locator('html')).toHaveAttribute('lang', language);
      const header = page.locator('header.app-header');
      for (const width of [1280, 360, 320]) {
        await page.setViewportSize({ width, height: 720 });
        await expect(page.getByTestId('app-configuration')).toHaveText(width === 1280 ? 'Configuration' : 'Menu');
        const height = await header.evaluate((h) => h.offsetHeight);
        expect(height, `${language}, ${width}px`).toBeLessThanOrEqual(width === 1280 ? 64 : 104);
      }
    }
    await page.setViewportSize({ width: 1280, height: 720 });
    const configuration = page.getByTestId('app-configuration');
    await configuration.press('Enter');
    await expect(page.getByTestId('app-reset-button')).toBeVisible();
    await page.keyboard.press('Tab');
    await expect(page.getByTestId('app-export-button')).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(configuration).toBeFocused();
    await expect(page.getByTestId('app-reset-button')).toBeHidden();
    // Still signed in once the interface has settled.
    await page.waitForLoadState('networkidle');
    await expect(page.locator('[data-testid="app-user-badge"]')).toContainText('alice');
    await expect(page.locator('[data-testid="app-version"]')).toHaveText('Version 1.2.3');
    await docsScreenshot(page, 'authentication-user-badge.png', '[data-testid="app-user-badge"]');
  });

  test('a file of the built bundle loads without a token', async ({ request }) => {
    const assetFiles = readdirSync(path.join(staticDir, 'assets'));
    const realFile = assetFiles.find((f) => f.endsWith('.js')) || assetFiles[0];
    const res = await request.get(`${baseUrl}/assets/${realFile}`);
    expect(res.status()).toBe(200);
  });

  test('a call to the management API without a token still gets 401', async ({ request }) => {
    // Opening the files of the interface opens nothing of the API: outside its open routes (health, auth status, the
    // two sign-ins, token validation), it still asks for a token.
    const res = await request.get(`${baseUrl}/api/services`);
    expect(res.status()).toBe(401);
    const body = await res.json();
    expect(body.error).toBe('Missing token.');
  });
});

test('with a provider, the login screen leads to its page, and holds no field', async ({ page, startInstance }) => {
  // This provider is a name that leads nowhere; a real sign-in is in openid.spec.js.
  const { baseUrl } = await startInstance({
    AUTH_ENABLED: 'true',
    OIDC_ISSUER: 'https://login.example.com',
    OIDC_CLIENT_ID: 'mimicway',
    OIDC_REDIRECT_URI: 'https://mimicway.example.com/',
  });
  await page.goto(baseUrl + '/');
  await expect(page.locator('.login-card')).toContainText('login.example.com');
  await expect(page.locator('input')).toHaveCount(0);
  await docsScreenshot(page, 'authentication-provider-screen.png', '[data-testid="login-provider-button"]', {
    reopenWaitingFor: '[data-testid="login-provider-button"]',
  });
  await page.getByTestId('login-provider-button').click();
  await expect(page.getByTestId('login-form-error')).toContainText('Authentication service unavailable');
});
