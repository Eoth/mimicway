import { test, expect } from './fixtures.mjs';
import { sidewaysScrolls, notWhollyShown } from './sideways.js';

const ROOT = 'http://localhost:7342';
const API = `${ROOT}/api`;

// Every screen fits its window, from a desktop to a 320 px screen (WCAG 1.4.10), in both themes and both languages,
// with a request log that holds a path of 300 characters: nothing scrolls sideways, neither the page nor a box inside
// it (a long value is cut or wrapped on its line, whole in its details), and the button each screen names (details,
// close, "Configure") stays wholly shown, neither past the window's scroll bar nor cut by a box, and no value covers the
// end of its label.

// Scroll bars take room at narrow widths: this file keeps them, which a launch option does for a whole file only.
test.use({ launchOptions: { ignoreDefaultArgs: ['--hide-scrollbars'] } });

const WIDTHS = [1280, 768, 320];

// The labels of the details lists (`dt`) whose text is wider than their box: the value beside them covers it, though
// nothing scrolls.
const coveredLabels = (page) =>
  page.evaluate(() =>
    [...document.querySelectorAll('dt')]
      .filter((dt) => dt.offsetParent && dt.scrollWidth > dt.clientWidth)
      .map((dt) => `label "${dt.textContent.trim()}" is ${dt.scrollWidth} px wide in ${dt.clientWidth} px`),
  );

const LONG_ID = 'x'.repeat(300 - '/narrow-svc/customers//orders'.length);
const LONG_PATH = `/narrow-svc/customers/${LONG_ID}/orders`;

const rule = (name, method, action) => ({
  name,
  method,
  sub_path: null,
  action,
  script: null,
  conditions: { all_of: [], any_of: [] },
  response: {
    status: 200,
    headers: [{ name: 'Content-Type', value: 'application/json' }],
    body: [{ type: 'Literal', value: '{"ok":true}' }],
    chaos: null,
  },
});

// The Kafka and TCP screens exist on a binary built with their feature only: their routes are answered here, so that
// the default binary shows them too. One message of the Kafka log has a topic of 300 characters.
const LONG_TOPIC = `orders.${'y'.repeat(293)}`;
const MESSAGES = [
  {
    timestamp: Date.now(),
    direction: 'in',
    topic: LONG_TOPIC,
    service_name: 'narrow-svc',
    rule_matched: 'a-rule-with-a-rather-long-name-for-a-narrow-screen',
    matched: true,
    body_preview: '{"type":"order.created"}',
    body_truncated: true,
    body_size_bytes: 123456,
  },
  {
    timestamp: Date.now(),
    direction: 'out',
    topic: 'orders.out',
    service_name: null,
    rule_matched: null,
    matched: false,
    body_preview: '{}',
    body_truncated: false,
    body_size_bytes: 2,
  },
];

// The backends a directory named, as the observation of `narrow-proxy` would list them: one origin of three long
// addresses, offered one service per address.
const LONG_ORIGIN = 'http://a-rather-long-backend-name-for-a-narrow-screen.internal.example:8080';
const draft = (name, path) => ({ name, real_target_url: `${LONG_ORIGIN}${path}`, group_name: null });
const LINKED = [
  {
    origin: LONG_ORIGIN,
    addresses: [`${LONG_ORIGIN}/soap/${'z'.repeat(80)}`],
    routes: ['GET /service/{hash}/{name}'],
    served_by: [],
    draft: draft('a-rather-long-backend-name-for-a-narrow-screen', ''),
    address_drafts: [
      draft('OrderManagementServiceWithARatherLongName', '/soap/OrderManagementServiceWithARatherLongName'),
      draft('Inventory', `/soap/${'z'.repeat(80)}`),
      draft('Invoicing', '/soap/Invoicing'),
    ],
    more_addresses: true,
  },
];

async function answerFeatureRoutes(page) {
  const json = (body) => (route) => route.fulfill({ json: body });
  await page.route('**/api/observation/status', json([{ service_name: 'narrow-proxy', group_name: null }]));
  await page.route('**/api/services/narrow-proxy/suggestions', json([]));
  await page.route('**/api/services/narrow-proxy/linked-backends', json(LINKED));
  await page.route('**/api/messaging/status', json({ available: true }));
  await page.route('**/api/messaging/logs*', json(MESSAGES));
  await page.route('**/api/tcp/status', json([]));
  await page.route('**/api/tcp/services', json([]));
}

const configure = (page) => page.getByTestId('service-card-configure-button-narrow-svc').click();

// Each screen, reached from the service list. Returns the selector of what must stay wholly in view, if any.
const screens = {
  'the service list': async () => '.service-card dd code',
  'the configuration actions': async (page) => {
    await page.getByTestId('app-configuration').click();
    return '.configuration-actions > button';
  },
  'a service page': async (page) => {
    await configure(page);
    await expect(page.getByTestId('rule-list-item-narrow-get')).toBeVisible();
    return null;
  },
  'the rule form': async (page) => {
    await configure(page);
    await page.getByTestId('rule-list-edit-button-narrow-get').click();
    await expect(page.getByTestId('rule-form-name-input')).toBeVisible();
    return null;
  },
  'the form of a new service': async (page) => {
    await page.getByTestId('app-add-service-button').click();
    await expect(page.locator('main form')).toBeVisible();
    return null;
  },
  'the request log': async (page) => {
    await page.getByTestId('app-nav-logs-button').click();
    await page.getByTestId('request-log-filter-search').fill(LONG_ID);
    await expect(page.getByTestId('request-log-row-0')).toContainText(LONG_ID.slice(0, 8));
    return '[data-testid^="request-log-detail-button-"]';
  },
  'the details of a request of 300 characters': async (page) => {
    await page.getByTestId('app-nav-logs-button').click();
    await page.getByTestId('request-log-filter-search').fill(LONG_ID);
    await page.getByTestId('request-log-detail-button-0').click();
    await expect(page.getByTestId('request-log-detail-modal')).toContainText(LONG_ID.slice(0, 8));
    return '[data-testid="request-log-detail-modal-close-button"]';
  },
  'the Kafka messages': async (page) => {
    if (!(await page.getByTestId('app-nav-messaging-button').isVisible()))
      await page.getByTestId('app-configuration').click();
    await page.getByTestId('app-nav-messaging-button').click();
    await expect(page.getByTestId('messaging-log-row-0')).toContainText(LONG_TOPIC.slice(0, 12));
    return '[data-testid^="messaging-log-detail-button-"]';
  },
  'the TCP mock': async (page) => {
    if (!(await page.getByTestId('app-nav-tcp-button').isVisible()))
      await page.getByTestId('app-configuration').click();
    await page.getByTestId('app-nav-tcp-button').click();
    await page.getByTestId('tcp-manager-add-button').click();
    await expect(page.getByTestId('tcp-manager-form')).toBeVisible();
    return null;
  },
  'the groups': async (page) => {
    await page.getByTestId('app-nav-groups-button').click();
    await expect(page.getByTestId('group-manager-new-group-button')).toBeVisible();
    return null;
  },
  'the backups': async (page) => {
    await page.getByTestId('app-configuration').click();
    await page.getByTestId('app-nav-backups-button').click();
    await expect(page.getByTestId('backup-manager-back-button')).toBeVisible();
    return null;
  },
  'the creation of the services a directory names': async (page) => {
    await page.getByTestId('service-card-configure-button-narrow-proxy').click();
    await page.getByTestId('observation-refresh-suggestions-button-narrow-proxy').click();
    await page.getByTestId('observation-create-all-toggle-narrow-proxy').click();
    await expect(page.getByTestId('observation-create-all-name-narrow-proxy-0-a-2')).toHaveValue('Invoicing');
    return '[data-testid^="observation-create-all-"]:is(button, input, select)';
  },
  // Last: the choice of view is kept in the browser for the screens after it.
  'the compact list of services': async (page) => {
    await page.getByTestId('service-list-compact-button').click();
    await page.getByTestId('service-card-fold-button-narrow-svc').click();
    await expect(page.getByTestId('url-health-badge-test-button-narrow-svc')).toBeVisible();
    return '[data-testid^="service-card-configure-button-"]';
  },
};

test.describe('Every screen fits its window, down to 320 px', () => {
  test.beforeEach(async ({ request }) => {
    await request.delete(`${API}/config/reset`);
    const created = await request.post(`${API}/services`, {
      data: {
        name: 'narrow-svc',
        listen_path: '/customers/{id}/orders',
        real_target_url: 'http://a-rather-long-backend-name.internal.example:8080',
        is_mocked: true,
        rewrite_directory_urls: false,
        group_name: null,
        wsdl_mode: 'auto',
        rules: [rule('narrow-get', 'GET', 'mock'), rule('narrow-proxy', 'POST', 'proxy')],
      },
    });
    expect(created.ok()).toBe(true);
    const proxy = await request.post(`${API}/services`, {
      data: {
        name: 'narrow-proxy',
        listen_path: '',
        real_target_url: 'http://another-rather-long-backend-name.internal.example:8080',
        is_mocked: false,
        rewrite_directory_urls: false,
        group_name: null,
        wsdl_mode: 'auto',
        rules: [],
      },
    });
    expect(proxy.ok()).toBe(true);
    // Traffic, so that the request log has rows, one of them with a path of 300 characters.
    expect((await request.get(`${ROOT}/narrow-svc/customers/42/orders`)).status()).toBe(200);
    expect((await request.get(`${ROOT}${LONG_PATH}`)).status()).toBe(200);
  });

  // The interface asks for the system's font, which differs from one machine to the next: GitHub's runners give
  // DejaVu Sans, wider than the Noto Sans of a workstation, and a French label that fits in one may not in the other.
  // At 320 px, both languages are also laid out in DejaVu Sans, the widest of the fonts the interface may receive.
  const cases = [];
  for (const [language, theme] of [
    ['en', 'light'],
    ['en', 'dark'],
    ['fr', 'light'],
    ['fr', 'dark'],
  ]) {
    for (const width of WIDTHS) cases.push({ language, theme, width, font: null });
  }
  for (const language of ['en', 'fr']) cases.push({ language, theme: 'light', width: 320, font: 'DejaVu Sans' });

  for (const { language, theme, width, font } of cases) {
    test(`${width} px, ${language}, ${theme} theme${font ? `, ${font}` : ''}`, async ({ page }) => {
      test.setTimeout(90_000);
      await page.setViewportSize({ width, height: 800 });
      await page.addInitScript(
        ([l, t]) => {
          localStorage.setItem('mimicway-locale', l);
          localStorage.setItem('mimicway-theme', t);
        },
        [language, theme],
      );
      if (font) {
        await page.addInitScript((f) => {
          const style = document.createElement('style');
          style.textContent = `:root { --font-ui: '${f}' !important; --font-code: '${f} Mono' !important; }`;
          document.addEventListener('DOMContentLoaded', () => document.head.append(style));
        }, font);
      }
      await answerFeatureRoutes(page);
      if (font) {
        // A font the machine lacks is replaced without a word: the text must be laid out in it, or this case judges
        // nothing.
        await page.goto('/');
        const differs = await page.evaluate((f) => {
          const context = document.createElement('canvas').getContext('2d');
          const width = (family) => {
            context.font = `16px ${family}`;
            return context.measureText('Rafraichir Retour mmmm iiii').width;
          };
          return width(`'${f}', monospace`) !== width('monospace') && width(`'${f}', serif`) !== width('serif');
        }, font);
        expect(differs, `${font} is not installed`).toBe(true);
      }
      const problems = [];
      for (const [name, reach] of Object.entries(screens)) {
        await page.goto('/');
        const group = page.locator('button[aria-expanded]').first();
        if ((await group.getAttribute('aria-expanded')) === 'false') await group.click();
        const inView = await reach(page);
        for (const p of await sidewaysScrolls(page)) problems.push(`${name}: ${p}`);
        for (const p of await coveredLabels(page)) problems.push(`${name}: ${p}`);
        if (inView) {
          for (const p of await notWhollyShown(page, inView)) problems.push(`${name}: not wholly shown, ${p}`);
        }
      }
      expect(problems).toEqual([]);
    });
  }
});
