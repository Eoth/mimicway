// What scrolls sideways on the screen shown, as the browser lays it out (WCAG 1.4.10, reflow): the page itself, and
// every box whose content is wider than the box and that scrolls (`overflow-x` auto or scroll). A box that cuts its
// content (`overflow: hidden`, an ellipsis) does not count: the value is cut on purpose and whole in its details.
//
// What it does not see: content pushed out of view by `overflow: hidden` on an ancestor (cut without an ellipsis), a
// box hidden at the time of the call, and what only appears on hover or focus.
export async function sidewaysScrolls(page) {
  return page.evaluate(() => {
    const found = [];
    const root = document.documentElement;
    if (root.scrollWidth > window.innerWidth) {
      found.push(`the page: ${root.scrollWidth} px wide in a ${window.innerWidth} px window`);
    }
    for (const el of document.querySelectorAll('body *')) {
      if (el.getClientRects().length === 0) continue;
      const overflowX = getComputedStyle(el).overflowX;
      if (overflowX !== 'auto' && overflowX !== 'scroll') continue;
      if (el.scrollWidth <= el.clientWidth + 1) continue;
      const name = el.dataset.testid
        ? `[data-testid="${el.dataset.testid}"]`
        : `${el.tagName.toLowerCase()}.${[...el.classList].join('.')}`;
      found.push(`${name}: ${el.scrollWidth} px of content in ${el.clientWidth} px`);
    }
    return found;
  });
}

// The elements matched by `selector` that are not wholly inside the window, across its width.
export async function outsideTheWindow(page, selector) {
  return page.evaluate((sel) => {
    const out = [];
    for (const el of document.querySelectorAll(sel)) {
      const box = el.getBoundingClientRect();
      if (box.left < 0 || box.right > window.innerWidth) {
        out.push(
          `${el.dataset.testid || sel}: ${Math.round(box.left)} to ${Math.round(box.right)} px of ${window.innerWidth}`,
        );
      }
    }
    return out;
  }, selector);
}
