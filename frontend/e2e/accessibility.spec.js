import { auditScreen, test, expect } from './fixtures.mjs';

// Two adjacent targets avoid the spacing exception. This checks the actual rules loaded by the fixture.
test('the WCAG 2.2 check catches adjacent undersized buttons', async ({ page }) => {
  await page.setContent(
    '<style>button { width: 16px; height: 16px; padding: 0 }</style><button>A</button><button>B</button>',
  );
  const { violations } = await auditScreen(page);
  expect(violations.find((v) => v.id === 'target-size')?.nodes).toHaveLength(2);
});
