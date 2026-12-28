// The tutorial, from the empty home screen to the entry of the request log, with the keyboard alone, against a real
// server. Its steps are judged by axe-core like any screen (fixtures.mjs): each one is named by `data-a11y-state`.
// What the panel must never do to the user's own services is checked by src/tests/TutorialPanel.test.js.
import { test, expect } from './fixtures.mjs';
import { docsScreenshot, DOCS_SCREENSHOTS_ENABLED } from './docs-screenshot.js';
import scenario from '../src/tutorial/first-mock.json' with { type: 'json' };

const API = 'http://localhost:7342/api';

// Counts what runs or waits in the page: timers not fired yet, observers at work, and listeners on what is still in
// it (one on a removed element is collected with it).
function countWhatIsLeft() {
  const timers = new Set();
  const listeners = [];
  const observers = new Set();
  for (const [start, stop, once] of [
    ['setTimeout', 'clearTimeout', true],
    ['setInterval', 'clearInterval', false],
  ]) {
    const [original, cancel] = [window[start], window[stop]];
    window[start] = (work, ...rest) => {
      const id = original(
        (...args) => {
          if (once) timers.delete(id);
          return work(...args);
        },
        ...rest,
      );
      timers.add(id);
      return id;
    };
    window[stop] = (id) => {
      timers.delete(id);
      return cancel(id);
    };
  }
  const { addEventListener, removeEventListener } = EventTarget.prototype;
  EventTarget.prototype.addEventListener = function (type, listener, options) {
    listeners.push({ target: this, type, listener });
    return addEventListener.call(this, type, listener, options);
  };
  EventTarget.prototype.removeEventListener = function (type, listener, options) {
    const at = listeners.findIndex((l) => l.target === this && l.type === type && l.listener === listener);
    if (at >= 0) listeners.splice(at, 1);
    return removeEventListener.call(this, type, listener, options);
  };
  for (const name of ['MutationObserver', 'ResizeObserver', 'IntersectionObserver']) {
    const { observe, disconnect } = window[name].prototype;
    window[name].prototype.observe = function (...args) {
      observers.add(this);
      return observe.apply(this, args);
    };
    window[name].prototype.disconnect = function () {
      observers.delete(this);
      return disconnect.call(this);
    };
  }
  window.__whatIsLeft = () => ({
    timers: timers.size,
    observers: observers.size,
    listeners: listeners
      .filter(({ target }) => !(target instanceof Node) || target.isConnected)
      .map(({ target, type }) => `${target.nodeName ?? target.constructor?.name} ${type}`)
      .sort(),
    styles: [...document.head.querySelectorAll('style')].map((s) => s.textContent),
  });
}

/** Presses Tab until `testId` has the focus: a control no keyboard reaches fails here. */
async function tabTo(page, testId) {
  for (let i = 0; i < 40; i += 1) {
    if (await page.evaluate((id) => document.activeElement?.dataset.testid === id, testId)) return;
    await page.keyboard.press('Tab');
  }
  throw new Error(`Tab never reaches ${testId}`);
}

test.describe('Tutorial', () => {
  // Each step is a screen of its own, judged by axe-core in both themes at the end of the test: about ten screens, where
  // the other tests show one or two.
  test.slow();

  test.beforeEach(async ({ request }) => {
    await request.delete(`${API}/config/reset`);
    await request.delete(`${API}/logs`);
  });

  test('a first mock from the empty home screen, by keyboard alone, and nothing left behind', async ({
    page,
    request,
  }) => {
    const loaded = [];
    page.on('request', (r) => loaded.push(r.url()));
    await page.addInitScript(countWhatIsLeft);
    await page.goto('/');
    await expect(page.getByTestId('app-tutorial-offer-button')).toBeVisible();
    await page.waitForLoadState('networkidle');
    expect(loaded.filter((url) => /Tutorial/.test(url))).toEqual([]);
    // The screens the tutorial shows are visited first: what they leave behind on their own is not the panel's.
    await page.getByTestId('app-nav-logs-button').click();
    await page.getByTestId('app-title-button').click();
    await expect(page.getByTestId('app-tutorial-offer-button')).toBeVisible();
    await expect.poll(async () => (await page.evaluate(() => window.__whatIsLeft())).timers).toBe(0);
    const before = await page.evaluate(() => window.__whatIsLeft());

    await tabTo(page, 'app-tutorial-offer-button');
    await page.keyboard.press('Enter');
    await expect(page.getByRole('heading', { name: 'Tutorial: a first mock' })).toBeFocused();
    expect(loaded.filter((url) => /TutorialPanel.*\.js/.test(url))).toHaveLength(1);

    const step = page.getByTestId('tutorial-step');
    await tabTo(page, 'tutorial-action-button');
    for (const [i, { title, target, done }] of scenario.steps.entries()) {
      await expect(step).toContainText(`Step ${i + 1} of ${scenario.steps.length}: ${title}`);
      const pointed = (id) => page.getByTestId(id.replace('{service}', 'first-mock'));
      await expect(pointed(target)).toHaveCSS('outline-style', 'solid');
      await page.keyboard.press('Enter');
      await expect(step).toContainText(done.text.replace('{0}', 'first-mock'));
      await expect(pointed(done.target)).toHaveCSS('outline-style', 'solid');
      if (title === 'Call the service') await expect(page.getByTestId('tutorial-answer')).toContainText('"discount":0');
      if (title === 'See the answer change') {
        await expect(page.getByTestId('tutorial-answer')).toContainText('"discount":20');
      }
      await expect(page.getByTestId('tutorial-action-button')).toBeFocused();
      if (i < scenario.steps.length - 1) await page.keyboard.press('Enter');
    }
    await expect(page.getByTestId('request-log-row-0')).toContainText('vip-customer');
    await expect(page.getByTestId('request-log-row-1')).toContainText('any-customer');
    // The mock is a real one: it answers outside of the interface too.
    const answer = await request.get('http://localhost:7342/first-mock/customers/7?plan=vip');
    expect(await answer.json()).toEqual({ customer: '7', discount: 20 });

    await page.keyboard.press('Enter');
    await expect(page.getByTestId('tutorial-question')).toBeFocused();
    await tabTo(page, 'tutorial-delete-button');
    await page.keyboard.press('Enter');
    await expect(page.getByTestId('tutorial-panel')).toHaveCount(0);
    await expect(page.getByTestId('app-tutorial-button')).toBeFocused();
    expect(await (await request.get(`${API}/services`)).json()).toEqual([]);
    await expect.poll(() => page.evaluate(() => window.__whatIsLeft())).toEqual(before);
  });

  test('reopens at its step after a reload, brings the keyboard to what it shows, and can be turned off', async ({
    page,
  }) => {
    await page.goto('/');
    await page.getByTestId('app-tutorial-button').click();
    const action = page.getByTestId('tutorial-action-button');
    for (let i = 0; i < 5; i += 1) {
      await action.click();
      await expect(page.getByTestId('tutorial-done')).toHaveCount(i % 2 ? 0 : 1);
    }
    const step = page.getByTestId('tutorial-step');
    await expect(step).toContainText('Step 3 of 5');
    await docsScreenshot(page, 'tutorial.png', '[data-testid="tutorial-panel"]');
    // The captures leave the page in the last language.
    if (DOCS_SCREENSHOTS_ENABLED) return;

    await page.reload();
    await page.getByTestId('app-tutorial-button').click();
    await expect(step).toContainText('Step 3 of 5');
    await expect(page.getByTestId('tutorial-done')).toBeVisible();
    await page.getByTestId('tutorial-show-button').click();
    await expect(page.getByTestId('rule-list-movedown-button-vip-customer')).toBeFocused();

    await page.getByTestId('tutorial-off-button').click();
    await page.getByTestId('tutorial-delete-button').click();
    await expect(page.getByTestId('tutorial-panel')).toHaveCount(0);
    await expect(page.getByTestId('app-load-demo-button')).toBeVisible();
    for (let i = 0; i < 2; i += 1) {
      await expect(page.getByTestId('app-tutorial-button')).toHaveCount(0);
      await expect(page.getByTestId('app-tutorial-offer-button')).toHaveCount(0);
      await page.reload();
      await expect(page.getByTestId('app-load-demo-button')).toBeVisible();
    }
  });
});
