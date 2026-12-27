import { test, expect } from './fixtures.mjs';

// The headless shell reports no errors even for a missing manifest. Use the full browser.
test.use({ channel: 'chromium' });

test('the browser can open Mimicway in its own window under its icon', async ({ page, request }) => {
  await page.goto('/');
  const session = await page.context().newCDPSession(page);
  const { installabilityErrors } = await session.send('Page.getInstallabilityErrors');
  // Playwright isolates each test in a private window.
  expect(installabilityErrors.filter((error) => error.errorId !== 'in-incognito')).toEqual([]);

  const link = page.locator('link[rel="manifest"]');
  const response = await request.get(await link.getAttribute('href'));
  expect(response.status()).toBe(200);
  expect(response.headers()['content-type']).toBe('application/manifest+json');
  const manifest = await response.json();
  const color = (token) =>
    page.evaluate((name) => getComputedStyle(document.documentElement).getPropertyValue(name).trim(), token);
  expect(manifest).toMatchObject({
    name: 'Mimicway',
    short_name: 'Mimicway',
    start_url: '/',
    scope: '/',
    display: 'standalone',
    theme_color: await color('--color-primary'),
    background_color: await color('--color-bg'),
    icons: expect.arrayContaining([{ src: '/favicon.svg', sizes: 'any', type: 'image/svg+xml' }]),
  });
  for (const icon of manifest.icons) {
    const image = await request.get(icon.src);
    expect(image.status()).toBe(200);
    expect(image.headers()['content-type']).toBe(icon.type);
  }
});
