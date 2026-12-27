import { test, expect } from './fixtures.mjs';

const ROOT = 'http://localhost:7342';
const API = `${ROOT}/api`;

// The interface is one page without a router: a screen opens at its top whatever the scroll of the one before, and the
// list of services comes back where it was left.

const NAMES = Array.from({ length: 12 }, (_, i) => `scroll-${String(i + 1).padStart(2, '0')}`);
const scrollY = (page) => page.evaluate(() => Math.round(window.scrollY));

test('a service opened from below the fold shows its top, and the list comes back where it was', async ({
  page,
  request,
}) => {
  await request.delete(`${API}/config/reset`);
  const group = await request.post(`${API}/groups`, { data: { name: 'scroll', code: '', admins: [], members: [] } });
  expect(group.ok()).toBe(true);
  for (const name of NAMES) {
    const created = await request.post(`${API}/services`, {
      data: {
        name,
        listen_path: `/${name}/*`,
        real_target_url: 'http://127.0.0.1:9',
        is_mocked: true,
        rewrite_directory_urls: false,
        group_name: 'scroll',
        wsdl_mode: 'auto',
        rules: [],
      },
    });
    expect(created.ok()).toBe(true);
  }
  // Low enough for the service page itself to be taller than the window: a short page would sit at its top anyway.
  await page.setViewportSize({ width: 1280, height: 400 });
  await page.goto('/');
  await page.getByTestId('service-group-header-scroll').click();

  const configure = page.getByTestId(`service-card-configure-button-${NAMES[8]}`);
  await configure.scrollIntoViewIfNeeded();
  const left = await scrollY(page);
  expect(left, 'the service is below the fold').toBeGreaterThan(400);
  await configure.click();

  await expect(page.getByTestId('service-detail-back-button')).toBeInViewport();
  expect(await page.evaluate(() => document.documentElement.scrollHeight > window.innerHeight + 100)).toBe(true);
  expect(await scrollY(page)).toBe(0);

  await page.getByTestId('service-detail-back-button').click();
  await expect(configure).toBeInViewport();
  expect(await scrollY(page)).toBe(left);

  // From a scrolled list to another screen, then back by its own button.
  await page.evaluate(() => window.scrollTo(0, 300));
  await page.getByTestId('app-nav-groups-button').evaluate((button) => button.click());
  await expect(page.locator('main')).toHaveAttribute('data-view', 'groups');
  expect(await scrollY(page)).toBe(0);
});
