import { test, expect } from './fixtures.mjs';

const API = 'http://localhost:7342/api';

// The action of a rule (mock or proxy) is a radio group shown as two cards: the keyboard must reach it like any radio
// group, Tab landing on the checked option and the arrow keys moving the choice.
test.describe('Rule form: the action is chosen with the keyboard', () => {
  test.beforeEach(async ({ request }) => {
    await request.delete(`${API}/config/reset`);
    await request.post(`${API}/services`, {
      data: {
        name: 'keyboard-svc',
        listen_path: '',
        real_target_url: 'http://backend:8080',
        is_mocked: true,
        rewrite_directory_urls: false,
        group_name: null,
        wsdl_mode: 'auto',
        rules: [],
      },
    });
  });

  async function openRule(page) {
    await page.goto('/');
    await page.waitForLoadState('networkidle');
    const group = page.locator('button[aria-expanded]').first();
    if ((await group.getAttribute('aria-expanded')) === 'false') await group.click();
    await page.getByRole('button', { name: /Configure the service keyboard-svc/ }).click();
    await page.getByRole('button', { name: /Add a rule/ }).click();
  }

  test('Tab reaches the checked action, and an arrow key switches it to proxy', async ({ page }) => {
    await openRule(page);

    await page.getByTestId('rule-form-subpath-input').focus();
    await page.keyboard.press('Tab');
    await expect(page.getByTestId('rule-form-action-mock-radio')).toBeFocused();

    await page.keyboard.press('ArrowRight');
    await expect(page.getByTestId('rule-form-action-proxy-radio')).toBeChecked();
    await expect(page.getByTestId('rule-form-action-proxy-option')).toHaveClass(/selected/);
  });

  test('the format has one tab stop and asks before leaving an edited response', async ({ page }) => {
    await openRule(page);
    const button = (format) => page.getByTestId(`rule-form-mode-button-${format}`);
    await page.getByTestId('rule-form-response-toggle-button').focus();
    await page.keyboard.press('Tab');
    await expect(button('json')).toBeFocused();
    for (const format of ['xml', 'text', 'advanced', 'events', 'file', 'empty', 'json', 'xml', 'text']) {
      await page.keyboard.press('ArrowRight');
      await expect(button(format)).toBeFocused();
      await expect(button(format)).toBeChecked();
    }
    await page.keyboard.press('Tab');
    await expect(page.getByTestId('rule-form-status-input')).toBeFocused();
    const text = page.getByTestId('rule-form-text-content-textarea');
    await text.fill('draft');
    await button('text').focus();
    await page.keyboard.press('ArrowLeft');
    await expect(button('text')).toBeChecked();
    await expect(page.getByTestId('rule-form-mode-switch-cancel-button')).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(text).toHaveValue('draft');
    await expect(button('text')).toBeFocused();
    await page.keyboard.press('ArrowLeft');
    await page.keyboard.press('Tab');
    await expect(page.getByTestId('rule-form-mode-switch-confirm-button')).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(button('xml')).toBeFocused();
    await expect(button('xml')).toBeChecked();
  });
});
