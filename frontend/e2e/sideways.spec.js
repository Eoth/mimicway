import { test, expect } from './fixtures.mjs';
import { sidewaysScrolls, notWhollyShown } from './sideways.js';

// The judge of sideways scrolling (sideways.js), on pages made to catch it out: what it must report, and what it must
// let pass. The scroll bars are shown, as in the specs that use it: the room they take is what the judge measures.
test.use({ launchOptions: { ignoreDefaultArgs: ['--hide-scrollbars'] } });

// A page taller than its window, so that a vertical scroll bar takes room beside the content.
const page300 = (body) => `<!doctype html><html><head><style>
  body { margin: 0; } .tall { height: 2000px; }
  .clip { overflow: hidden; width: 100px; } .scroll { overflow-x: auto; width: 100px; }
  .cut { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; width: 100px; }
</style></head><body>${body}<div class="tall"></div></body></html>`;

test.describe('The judge of sideways scrolling', () => {
  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 300, height: 400 });
  });

  test('reports content wider than the room the scroll bar leaves, though narrower than the window', async ({
    page,
  }) => {
    await page.setContent(page300('<div id="wide" style="height:10px"></div>'));
    const [inner, client] = await page.evaluate(() => [window.innerWidth, document.documentElement.clientWidth]);
    expect(inner - client, 'a scroll bar takes room').toBeGreaterThan(4);
    await page.evaluate((w) => (document.getElementById('wide').style.width = `${w}px`), client + 2);
    expect(await sidewaysScrolls(page)).toHaveLength(1);
  });

  test('reports a button under the scroll bar, or cut by a box that hides its overflow', async ({ page }) => {
    await page.setContent(
      page300(
        '<button id="under" style="position:absolute;top:0;right:0">x</button>' +
          '<div class="clip"><button id="cut" style="margin-left:90px;width:40px">y</button></div>' +
          '<button id="shown">z</button>',
      ),
    );
    await page.evaluate(() => (document.getElementById('under').style.right = '-6px'));
    const client = await page.evaluate(() => document.documentElement.clientWidth);
    const right = await page.evaluate(() => document.getElementById('under').getBoundingClientRect().right);
    expect(right).toBeGreaterThan(client);
    expect(right).toBeLessThanOrEqual(300);
    expect(await notWhollyShown(page, '#under')).toHaveLength(1);
    expect(await notWhollyShown(page, '#cut')).toEqual(['#cut: cut by div.clip']);
    expect(await notWhollyShown(page, '#shown')).toEqual([]);
  });

  test('reports a box that scrolls sideways, not one that cuts its text on purpose', async ({ page }) => {
    await page.setContent(
      page300(`<div class="scroll"><div style="width:200px">a</div></div><div class="cut">${'b'.repeat(80)}</div>`),
    );
    expect(await sidewaysScrolls(page)).toEqual(['div.scroll: 200 px of content in 100 px']);
  });
});
