// What scrolls sideways on the screen shown, as the browser lays it out (WCAG 1.4.10, reflow): the page itself, and
// every box whose content is wider than the box and that scrolls (`overflow-x` auto or scroll). A box that cuts its
// content (`overflow: hidden`, an ellipsis) does not count: the value is cut on purpose and whole in its details.
// Widths are those of the room left by a vertical scroll bar (`clientWidth`), never the window's whole width, which
// includes it.
//
// What it does not see: a box hidden at the time of the call, what only appears on hover or focus, and content cut by
// an ancestor that hides its overflow, unless that content is one of the elements `notWhollyShown` is asked about.
export async function sidewaysScrolls(page) {
  return page.evaluate(() => {
    const found = [];
    const root = document.documentElement;
    if (root.scrollWidth > root.clientWidth) {
      found.push(`the page: ${root.scrollWidth} px wide in ${root.clientWidth} px`);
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

// The elements matched by `selector` that are not wholly shown across their width: past the room the window leaves
// beside its scroll bar, or past the edge of an ancestor that cuts what overflows it.
export async function notWhollyShown(page, selector) {
  return page.evaluate((sel) => {
    const out = [];
    const right = document.documentElement.clientWidth;
    for (const el of document.querySelectorAll(sel)) {
      const box = el.getBoundingClientRect();
      const name = el.dataset.testid || sel;
      if (box.left < 0 || box.right > right) {
        out.push(`${name}: ${Math.round(box.left)} to ${Math.round(box.right)} px of ${right}`);
        continue;
      }
      for (let up = el.parentElement; up && up !== document.body; up = up.parentElement) {
        if (getComputedStyle(up).overflowX === 'visible') continue;
        const edge = up.getBoundingClientRect();
        if (box.left < edge.left - 0.5 || box.right > edge.right + 0.5) {
          out.push(`${name}: cut by ${up.tagName.toLowerCase()}.${[...up.classList].join('.')}`);
          break;
        }
      }
    }
    return out;
  }, selector);
}
