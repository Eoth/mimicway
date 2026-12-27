import { test, expect } from './fixtures.mjs';
import { freePort } from './own-instance.mjs';

// The interface calls the API on the origin that served it (relative /api/... paths), unless API_BASE_URL is set on
// the process that serves it, which tells the page another base through /runtime-config.json: for an infrastructure
// that routes /api to another origin than the static files. Both cases are checked.
//
// This file starts its own instances of Mimicway, never the shared one on :7342: two of them when front and back stand
// on different origins.

test.describe('API base URL apart from the origin of the interface', () => {
  test('by default, /runtime-config.json gives an empty base and the interface uses its own origin', async ({
    page,
    startInstance,
  }) => {
    const { baseUrl } = await startInstance();

    const configRes = await page.request.get(`${baseUrl}/runtime-config.json`);
    expect(configRes.status()).toBe(200);
    expect((await configRes.json()).api_base_url).toBe('');

    await page.goto(baseUrl + '/');
    // The list header and its add button show once start-up is over, start-up including the relative /api/...
    // calls.
    await expect(page.getByText('Mimicway')).toBeVisible();
    await expect(page.locator('[data-testid="app-add-service-button"]')).toBeVisible();
  });

  test('with front and back on different origins, the interface calls the API at API_BASE_URL', async ({
    page,
    startInstance,
  }) => {
    // The API answers a browser on another origin only if that origin is listed.
    const frontPort = await freePort();
    const { baseUrl: backBaseUrl } = await startInstance({ CORS_ALLOWED_ORIGINS: `http://127.0.0.1:${frontPort}` });

    // The service exists on the back only, created there directly: the front, whose own store stays empty, can show
    // it only by calling this API.
    const createRes = await page.request.post(`${backBaseUrl}/api/services`, {
      data: {
        name: 'cross-origin-demo',
        listen_path: '/v1/*',
        real_target_url: '',
        is_mocked: true,
        rewrite_directory_urls: false,
        group_name: null,
        wsdl_mode: 'auto',
        rules: [],
      },
    });
    expect(createRes.status()).toBe(201);

    const { baseUrl: frontBaseUrl } = await startInstance({ API_BASE_URL: backBaseUrl }, frontPort);

    const configRes = await page.request.get(`${frontBaseUrl}/runtime-config.json`);
    expect(configRes.status()).toBe(200);
    expect((await configRes.json()).api_base_url).toBe(backBaseUrl);

    await page.goto(frontBaseUrl + '/');
    // Groups start collapsed, the ungrouped one too.
    await page.locator('[data-testid="service-group-header-ungrouped"]').click();
    await expect(page.locator('[data-testid="service-card-cross-origin-demo"]')).toBeVisible();

    // The front's own store never got the service.
    const frontOwnServices = await page.request.get(`${frontBaseUrl}/api/services`);
    const frontOwnBody = await frontOwnServices.json();
    expect(frontOwnBody.find((s) => s.name === 'cross-origin-demo')).toBeUndefined();
  });

  test('an origin missing from CORS_ALLOWED_ORIGINS cannot call the management API from a browser', async ({
    page,
    startInstance,
  }) => {
    const { baseUrl: backBaseUrl } = await startInstance();
    const { baseUrl: frontBaseUrl } = await startInstance();
    await page.goto(`${frontBaseUrl}/`);

    const outcome = await page.evaluate(async (url) => {
      try {
        await fetch(`${url}/api/config`);
        return 'readable';
      } catch {
        return 'blocked';
      }
    }, backBaseUrl);
    expect(outcome).toBe('blocked');
  });
});
