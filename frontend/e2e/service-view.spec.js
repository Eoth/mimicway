import { test, expect } from './fixtures.mjs';

const ROOT = 'http://localhost:7342';
const API = `${ROOT}/api`;

// The list of services in compact view: one line per service, which unfolds into its card by keyboard (a disclosure),
// no availability request for a folded service, the search still working on what is folded, and the choice kept
// across a reload like the theme. axe judges the compact list in both themes (fixtures.mjs: the list marks its state).

const NAMES = Array.from({ length: 15 }, (_, i) => `billing-${String(i + 1).padStart(2, '0')}`);

const service = (name) => ({
  name,
  listen_path: `/${name}/*`,
  real_target_url: `http://127.0.0.1:9/${name}-backend`,
  is_mocked: true,
  rewrite_directory_urls: false,
  group_name: 'billing',
  wsdl_mode: 'auto',
  rules: [],
});

test.describe('Compact list of services', () => {
  test.beforeEach(async ({ request }) => {
    await request.delete(`${API}/config/reset`);
    const group = await request.post(`${API}/groups`, { data: { name: 'billing', code: '', admins: [], members: [] } });
    expect(group.ok()).toBe(true);
    for (const name of NAMES) expect((await request.post(`${API}/services`, { data: service(name) })).ok()).toBe(true);
  });

  test('fits a group of fifteen in one screen, unfolds by keyboard, and asks nothing of a folded target', async ({
    page,
  }) => {
    test.setTimeout(45_000);
    await page.setViewportSize({ width: 1280, height: 800 });
    const pings = [];
    page.on('request', (r) => {
      if (r.method() === 'POST' && new URL(r.url()).pathname.endsWith('/ping')) pings.push(new URL(r.url()).pathname);
    });

    await page.goto('/');
    await page.getByTestId('service-group-header-billing').click();
    const compact = page.getByTestId('service-list-compact-button');
    await expect(compact).toHaveAttribute('aria-pressed', 'false');
    await compact.click();
    await expect(compact).toHaveAttribute('aria-pressed', 'true');

    // Fifteen lines, all within the window, none showing its card.
    for (const name of NAMES) {
      const fold = page.getByTestId(`service-card-fold-button-${name}`);
      await expect(fold).toHaveAttribute('aria-expanded', 'false');
      await expect(page.getByTestId(`service-card-configure-button-${name}`)).toBeVisible();
    }
    // The whole group in one screen: scrolled to its header (as far as the page goes), its fifteenth line within the
    // 800 px of the window.
    await page.getByTestId('service-group-header-billing').evaluate((el) => el.scrollIntoView({ block: 'start' }));
    const [top, bottom] = await page.evaluate(() => [
      document.querySelector('[data-testid="service-group-header-billing"]').getBoundingClientRect().top,
      document.querySelector('[data-testid="service-card-billing-15"]').getBoundingClientRect().bottom,
    ]);
    expect(bottom - top, 'from the group header to the fifteenth service').toBeLessThanOrEqual(800);
    expect(bottom, 'the fifteenth service ends within the 800 px of the window').toBeLessThanOrEqual(800);
    await expect(page.getByTestId(`url-health-badge-test-button-${NAMES[0]}`)).toHaveCount(0);
    // The mock switch keeps its visible label on the line (WCAG 2.5.3: a voice says what it reads).
    const label = page.getByTestId(`service-card-${NAMES[0]}`).getByText(`Mock ${NAMES[0]}`, { exact: true });
    expect((await label.boundingBox()).width, 'the label of the switch is shown').toBeGreaterThan(40);

    // A disclosure: the name announced, unfolded with Enter, folded with Space, the focus kept on its button.
    const fold = page.getByRole('button', { name: NAMES[2], exact: true });
    await fold.focus();
    await page.keyboard.press('Enter');
    await expect(fold).toHaveAttribute('aria-expanded', 'true');
    const panel = page.locator(`#${await fold.getAttribute('aria-controls')}`);
    await expect(panel).toContainText(`http://127.0.0.1:9/${NAMES[2]}-backend`);
    await expect(panel.getByTestId(`url-health-badge-test-button-${NAMES[2]}`)).toBeVisible();
    await expect(fold).toBeFocused();
    await page.keyboard.press('Space');
    await expect(fold).toHaveAttribute('aria-expanded', 'false');
    await expect(panel).toHaveCount(0);

    // The search reads what a folded line does not show: the target.
    await page.getByTestId('service-list-search-input').fill(`${NAMES[9]}-backend`);
    await expect(page.getByTestId(`service-card-${NAMES[9]}`)).toBeVisible();
    await expect(page.getByTestId(`service-card-${NAMES[8]}`)).toHaveCount(0);
    await page.getByTestId('service-list-search-input').fill('');

    // The mock switch works from the folded line, and still asks nothing of the target.
    await page.getByRole('switch', { name: `Mock ${NAMES[4]}` }).click();
    await expect
      .poll(
        async () =>
          (await (await page.request.get(`${API}/services`)).json()).find((s) => s.name === NAMES[4]).is_mocked,
      )
      .toBe(false);
    expect(pings, 'no availability request for a folded service').toEqual([]);

    // The check stays a click, on an unfolded card: one request, for that service only.
    await page.getByTestId(`service-card-fold-button-${NAMES[6]}`).click();
    await page.getByTestId(`url-health-badge-test-button-${NAMES[6]}`).click();
    await expect.poll(() => pings.length).toBe(1);
    expect(pings[0]).toContain(NAMES[6]);

    // Kept like the theme: compact after a reload, every service folded again.
    await page.reload();
    await page.getByTestId('service-group-header-billing').click();
    await expect(page.getByTestId('service-list-compact-button')).toHaveAttribute('aria-pressed', 'true');
    await expect(page.getByTestId(`service-card-fold-button-${NAMES[6]}`)).toHaveAttribute('aria-expanded', 'false');

    // Back to the detailed view: full cards, no disclosure.
    await page.getByTestId('service-list-compact-button').click();
    await expect(page.getByTestId(`service-card-fold-button-${NAMES[0]}`)).toHaveCount(0);
    await expect(page.getByTestId(`url-health-badge-test-button-${NAMES[0]}`)).toBeVisible();
    await page.getByTestId('service-list-compact-button').click();
    await page.getByTestId(`service-card-fold-button-${NAMES[0]}`).click();
    await expect(page.getByTestId(`url-health-badge-test-button-${NAMES[0]}`)).toBeVisible();
  });
});
