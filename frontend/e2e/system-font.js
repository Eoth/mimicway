import { expect } from './fixtures.mjs';

// Check on the blank page before navigation. A missing font would silently exercise the fallback.
export async function useSystemFont(page, font) {
  const differs = await page.evaluate((f) => {
    const context = document.createElement('canvas').getContext('2d');
    const width = (family) => {
      context.font = `16px ${family}`;
      return context.measureText('Rafraichir Retour mmmm iiii').width;
    };
    return width(`'${f}', monospace`) !== width('monospace') && width(`'${f}', serif`) !== width('serif');
  }, font);
  expect(differs, `${font} is not installed`).toBe(true);
  await page.addInitScript((f) => {
    const style = document.createElement('style');
    style.textContent = `:root { --font-ui: '${f}' !important; --font-code: '${f} Mono' !important; }`;
    document.addEventListener('DOMContentLoaded', () => document.head.append(style));
  }, font);
}
