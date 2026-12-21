import { auditScreen, test, expect } from './fixtures.mjs';
import { docsScreenshot } from './docs-screenshot.js';
import { openAddRuleForm, validService } from './rule-form-helpers.js';
import { useSystemFont } from './system-font.js';

const API = 'http://localhost:7342/api';

test.use({ launchOptions: { ignoreDefaultArgs: ['--hide-scrollbars'] } });

test.beforeEach(async ({ request }) => {
  await request.delete(`${API}/config/reset`);
  await request.post(`${API}/services`, { data: validService('autocomplete-svc') });
});

test('autocompletion: a click inserts the function with its parameters', async ({ page }) => {
  await openAddRuleForm(page);
  await page.locator('input#rule-name').fill('ac-rule-click');
  await page.getByRole('switch', { name: 'Custom script' }).click();

  const scriptField = page.locator('#rule-script');
  await scriptField.click();
  await scriptField.type('seed');

  const option = page.getByRole('option', { name: /seeded_pick/ });
  await expect(option).toBeVisible();
  await docsScreenshot(
    page,
    'rhai-autocompletion.png',
    '[data-testid="rhai-script-editor-textarea-rule-script"], [data-testid="rhai-script-editor-suggestions-rule-script"]',
  );
  await option.click();

  await expect(scriptField).toHaveValue('seeded_pick(seed, ["a", "b"])');
  await expect(page.getByRole('listbox')).not.toBeVisible();
});

test('autocompletion: Enter inserts the highlighted function', async ({ page }) => {
  await openAddRuleForm(page);
  await page.locator('input#rule-name').fill('ac-rule-kbd');
  await page.getByRole('switch', { name: 'Custom script' }).click();

  const scriptField = page.locator('#rule-script');
  await scriptField.click();
  await scriptField.type('date_n');

  await expect(page.getByRole('listbox')).toBeVisible();
  await scriptField.press('Enter');

  await expect(scriptField).toHaveValue('date_now("iso")');
});

test('autocompletion: Escape closes the list and inserts nothing', async ({ page }) => {
  await openAddRuleForm(page);
  await page.locator('input#rule-name').fill('ac-rule-esc');
  await page.getByRole('switch', { name: 'Custom script' }).click();

  const scriptField = page.locator('#rule-script');
  await scriptField.click();
  await scriptField.type('uuid');
  await expect(page.getByRole('listbox')).toBeVisible();

  await scriptField.press('Escape');
  await expect(page.getByRole('listbox')).not.toBeVisible();
  await expect(scriptField).toHaveValue('uuid');
});

test('autocompletion: filtering after wrapping to the last option resets the selection', async ({ page }) => {
  const { editor, list } = await openFullList(page);
  await page.keyboard.press('ArrowUp');
  expect(await list.evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
  await page.keyboard.type('seed');
  const first = list.getByRole('option').first();
  await expect(first).toContainText('seeded_int');
  await expect(first).toHaveAttribute('aria-selected', 'true');
  await expect(first).toBeInViewport({ ratio: 1 });
  await page.keyboard.press('Tab');
  await page.keyboard.press('Space');
  await expect(editor).toBeFocused();
  await expect(editor).toHaveValue(/^seeded_int\(/);
});

// Read the boxes directly. A Playwright action on an option could scroll it into view itself.
function readSelection(list) {
  const selected = list.querySelectorAll('[aria-selected="true"]');
  const box = selected[0].getBoundingClientRect();
  const top = list.getBoundingClientRect().top + list.clientTop;
  const left = list.getBoundingClientRect().left + list.clientLeft;
  return {
    selected: selected[0].id,
    count: selected.length,
    announced: document.activeElement.getAttribute('aria-activedescendant'),
    // Scroll positions round to CSS pixels while text can have fractional line heights.
    fullyVisible:
      box.top >= Math.max(0, top) - 1 &&
      box.bottom <= Math.min(innerHeight, top + list.clientHeight) + 1 &&
      box.left >= Math.max(0, left) - 1 &&
      box.right <= Math.min(innerWidth, left + list.clientWidth) + 1,
  };
}

async function openFullList(page, language = 'en') {
  await openAddRuleForm(page);
  if (language === 'fr') {
    await page.getByTestId('app-configuration').click();
    await page.getByTestId('app-language-select').selectOption(language);
    await expect(page.locator('html')).toHaveAttribute('lang', language);
    await page.keyboard.press('Escape');
  }
  await page.getByTestId('toggle-switch-rule-script').click();
  const editor = page.locator('#rule-script');
  await editor.click();
  await page.keyboard.press('Control+Space');
  const list = page.getByRole('listbox');
  await expect(list).toBeVisible();
  expect(await list.evaluate((el) => el.scrollHeight > el.clientHeight)).toBe(true);
  return { editor, list };
}

for (const [width, height, language] of [
  [1280, 720, 'en'],
  [320, 568, 'fr'],
]) {
  test(`autocompletion: every option is visible in both directions at ${width}px (${language})`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    const { editor, list } = await openFullList(page, language);
    await expect(list).toBeInViewport({ ratio: 0.99 });
    await expect(editor).toBeInViewport({ ratio: 0.99 });
    const ids = await list.getByRole('option').evaluateAll((items) => items.map((item) => item.id));
    expect(new Set(ids).size).toBe(ids.length);
    await expect(editor).toHaveAttribute('aria-controls', await list.getAttribute('id'));
    expect(await list.evaluate((el) => el.scrollWidth - el.clientWidth)).toBe(0);
    const check = async (id) => {
      await expect(editor).toBeFocused();
      expect(await list.evaluate(readSelection), id).toEqual({
        selected: id,
        count: 1,
        announced: id,
        fullyVisible: true,
      });
    };
    await check(ids[0]);
    for (const id of [...ids.slice(1), ids[0]]) {
      await page.keyboard.press('ArrowDown');
      await check(id);
    }
    for (const id of ids.reverse()) {
      await page.keyboard.press('ArrowUp');
      await check(id);
    }
    await expect(editor).toBeInViewport({ ratio: 0.99 });
    await page.keyboard.press('Escape');
    await expect(list).toBeHidden();
    await expect(editor).toHaveValue('');
    await expect(editor).not.toHaveAttribute('aria-activedescendant');
  });
}

test('autocompletion: opening and closing the list keep the desktop form in place', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 720 });
  await openAddRuleForm(page);
  await page.getByTestId('toggle-switch-rule-script').click();
  const editor = page.locator('#rule-script');
  const validate = page.getByTestId('rule-form-validate-script-button-rule-script');
  await editor.click();
  const positions = async () => ({
    scroll: await page.evaluate(() => window.scrollY),
    editorTop: (await editor.boundingBox()).y,
    validate: await validate.boundingBox(),
  });
  const before = await positions();
  await page.keyboard.press('Control+Space');
  await expect(page.getByRole('listbox')).toBeInViewport({ ratio: 0.99 });
  expect(await positions()).toEqual(before);
  await page.keyboard.press('Escape');
  await expect(page.getByRole('listbox')).toBeHidden();
  expect(await positions()).toEqual(before);
});

// The font changes how the French help wraps. A fully covered target can escape axe, so also
// check the first control below the editor and click it without letting Playwright retry.
test('autocompletion: the list leaves the validation button clear and stable during a click', async ({ page }) => {
  await page.setViewportSize({ width: 340, height: 720 });
  const { list } = await openFullList(page, 'fr');
  const validate = page.getByTestId('rule-form-validate-script-button-rule-script');
  await validate.scrollIntoViewIfNeeded();
  const popup = await list.boundingBox();
  const button = await validate.boundingBox();
  expect(popup.y + popup.height).toBeLessThanOrEqual(button.y);
  await page.mouse.move(button.x + button.width / 2, button.y + button.height / 2);
  await page.mouse.down();
  expect(await validate.boundingBox()).toEqual(button);
  await page.mouse.up();
  await expect(list).toBeHidden();
  await expect(page.getByTestId('rule-form-script-invalid-rule-script')).toBeVisible();
});

test.describe('touch input', () => {
  test.use({ hasTouch: true });

  test('autocompletion: the first tap on the validation button reaches it', async ({ page }) => {
    await page.setViewportSize({ width: 340, height: 720 });
    const { list } = await openFullList(page, 'fr');
    await page.getByTestId('rule-form-validate-script-button-rule-script').tap();
    await expect(list).toBeHidden();
    await expect(page.getByTestId('rule-form-script-invalid-rule-script')).toBeVisible();
  });
});

// Run axe last on the live page. A snapshot can miss the popup when the editor loses focus.
for (const [width, font] of [[1280], [480], [360], [340], [340, 'DejaVu Sans']]) {
  test(`autocompletion: axe checks the open list with focus in the editor at ${width}px${font ? ` (${font})` : ''}`, async ({
    page,
  }) => {
    await page.setViewportSize({ width, height: 720 });
    if (font) await useSystemFont(page, font);
    const { editor, list } = await openFullList(page, width === 1280 ? 'en' : 'fr');
    const { violations } = await auditScreen(page);
    await expect(editor).toBeFocused();
    await expect(list).toBeVisible();
    expect(
      violations.map(({ id, nodes }) => [id, nodes.map(({ target, failureSummary }) => ({ target, failureSummary }))]),
    ).toEqual([]);
  });
}

test('autocompletion: Tab reaches and leaves the list, Escape and Enter return to the caret', async ({ page }) => {
  const { editor, list } = await openFullList(page);
  await page.keyboard.press('Tab');
  await expect(list).toBeFocused();
  await page.keyboard.press('Shift+Tab');
  await expect(editor).toBeFocused();
  await expect(list).toBeVisible();
  await page.keyboard.press('Tab');
  await page.keyboard.press('ArrowUp');
  const last = await list.getByRole('option').last().getAttribute('id');
  expect(await list.evaluate(readSelection)).toEqual({ selected: last, count: 1, announced: last, fullyVisible: true });
  await page.keyboard.press('Escape');
  await expect(editor).toBeFocused();
  await expect(editor).toHaveValue('');
  await page.keyboard.type('seeded_');
  await page.keyboard.press('Tab');
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Enter');
  await expect(editor).toBeFocused();
  await expect(editor).toHaveValue('seeded_pick(seed, ["a", "b"])');
  await page.keyboard.type('other');
  await expect(editor).toHaveValue('seeded_pick(other)');
  await editor.fill('');
  await page.keyboard.press('Control+Space');
  await page.keyboard.press('Tab');
  await page.keyboard.press('Tab');
  await expect(list).toBeHidden();
  await expect(page.getByTestId('rule-form-validate-script-button-rule-script')).toBeFocused();
});

test('a function inserted by autocompletion is saved as inserted', async ({ page, request }) => {
  await openAddRuleForm(page);
  await page.locator('input#rule-name').fill('ac-rule-persist');
  await page.getByRole('switch', { name: 'Custom script' }).click();

  const scriptField = page.locator('#rule-script');
  await scriptField.click();
  await scriptField.type('seeded_int');
  const option = page.getByRole('option', { name: /^seeded_int/ });
  await option.click();
  // The suggested parameters come selected: typing replaces them.
  await page.keyboard.type('request.path.id, 0, 10');

  await page.getByRole('button', { name: /Add the rule/ }).click();

  // The rule is saved through the API: wait for that call rather than for a fixed time.
  await expect
    .poll(async () => {
      const svc = await (await request.get(`${API}/services/autocomplete-svc`)).json();
      return svc.rules.find((r) => r.name === 'ac-rule-persist')?.script;
    })
    .toBe('seeded_int(request.path.id, 0, 10)');
});
