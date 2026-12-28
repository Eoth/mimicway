// A service whose answers change from one call to the next: a build "in progress" for two polls, then finished. The
// rules are written in the form, then the application calls with nothing from the management API between its calls;
// the request log, the rule tester and the service page say the state. Who moves when, one rule at a time and many
// requests at once, is judged by src/server/states/tests.rs.
import { test, expect } from './fixtures.mjs';
import { docsScreenshot } from './docs-screenshot.js';

const BASE = 'http://localhost:7342';

test('a build is polled until it is finished, then the service goes back to its start', async ({ page, request }) => {
  test.setTimeout(45_000);
  await request.delete(`${BASE}/api/config/reset`);
  const service = {
    name: 'builds',
    listen_path: '',
    real_target_url: '',
    is_mocked: true,
    rewrite_directory_urls: false,
    group_name: null,
    wsdl_mode: 'auto',
    rules: [],
  };
  expect((await request.post(`${BASE}/api/services`, { data: service })).status()).toBe(201);
  await page.goto('/');
  await page.getByTestId('service-group-header-ungrouped').click();
  await page.getByTestId('service-card-configure-button-builds').click();
  // No rule reads a state yet: the page does not speak of it.
  await expect(page.getByTestId('service-state-select')).toHaveCount(0);

  for (const { name, status, onlyIn, goTo, after } of [
    { name: 'in-progress', status: 202, onlyIn: 'start', goTo: 'finished', after: '2' },
    { name: 'finished', status: 200, onlyIn: 'finished' },
  ]) {
    await page.getByTestId('rule-list-add-button').click();
    await page.getByTestId('rule-form-name-input').fill(name);
    await page.getByTestId('rule-form-subpath-input').fill('/last');
    await page.getByTestId('rule-form-state').locator('summary').click();
    await page.getByTestId('rule-form-only-in-input').fill(onlyIn);
    if (goTo) {
      await page.getByTestId('rule-form-go-to-input').fill(goTo);
      // A number refused in the folded block opens it, on the field to correct.
      await page.getByTestId('rule-form-after-input').fill('0');
      await page.getByTestId('rule-form-state').locator('summary').click();
      await expect(page.getByTestId('rule-form-after-input')).toBeHidden();
      await page.getByTestId('rule-form-submit-button').click();
      await expect(page.getByTestId('rule-form-after-input')).toBeFocused();
      await page.getByTestId('rule-form-after-input').fill(after);
      await docsScreenshot(page, 'service-state-rule.png', '[data-testid="rule-form-state"]');
    }
    await page.locator('#resp-status').fill(String(status));
    await page.getByTestId('rule-form-submit-button').click();
    // Two rules on one path are no conflict: each has its state.
    await expect(page.getByTestId(`rule-list-item-${name}`)).toBeVisible();
  }
  const saved = await (await request.get(`${BASE}/api/services/builds`)).json();
  expect(saved.rules.map((rule) => rule.state)).toEqual([
    { only_in: 'start', go_to: 'finished', after: 2 },
    { only_in: 'finished' },
  ]);

  const poll = async () => (await request.get(`${BASE}/builds/last`)).status();
  expect([await poll(), await poll(), await poll(), await poll()]).toEqual([202, 202, 200, 200]);

  const state = page.getByTestId('service-state-select');
  await page.getByTestId('service-state-refresh-button').click();
  await expect(state).toHaveValue('finished');
  await expect(page.getByTestId('notification')).toHaveCount(0, { timeout: 10_000 });
  await docsScreenshot(page, 'service-state-page.png', '.detail-card');

  // The tester replays a kept call in the state it was answered in.
  await page.getByTestId('rule-list-edit-button-in-progress').click();
  await page.getByTestId('rule-tester-log-select').selectOption('0');
  await page.getByTestId('rule-tester-test-button').click();
  await expect(page.getByTestId('rule-tester-state')).toContainText('finished');
  await page.getByTestId('rule-form-cancel-button').click();

  await page.getByTestId('service-state-reset-button').click();
  await expect(state).toHaveValue('start');
  expect(await poll()).toBe(202);

  await page.getByTestId('app-nav-logs-button').click();
  await expect(page.getByText('in-progress [start]').first()).toBeVisible();
  await expect(page.getByText('finished [finished]').first()).toBeVisible();
});
