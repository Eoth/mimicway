import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { test, expect } from './fixtures.mjs';
import { startInstance } from './own-instance.mjs';

// Mocks read from files (docs/en/mocks-as-files.md): the interface says so, refuses a change with the reason, names the
// file that is wrong, and shows what the files hold once they are right.
test.describe('Mocks written as files', () => {
  let mocks;
  let instance;
  const write = (name, text) => writeFileSync(path.join(mocks, name), text);

  test.beforeAll(async () => {
    mocks = mkdtempSync(path.join(tmpdir(), 'mimicway-e2e-mocks-'));
    write('orders.yaml', 'name: orders\nis_mocked: true\n');
    instance = await startInstance({ MOCKS_DIR: mocks });
  });

  test.afterAll(async () => {
    await instance?.stop();
    rmSync(mocks, { recursive: true, force: true });
  });

  test('a wrong file is named, and a right one shows', async ({ page }) => {
    await page.goto(instance.baseUrl + '/');
    const notice = page.getByTestId('source-notice');
    await expect(notice).toContainText('they are changed there, not here');
    await expect(notice).toContainText(mocks);
    const unfold = () => page.getByRole('button', { name: /^No group/ }).click();
    await unfold();
    await expect(page.getByTestId('service-card-orders')).toBeVisible();

    const created = await page.request.post(`${instance.baseUrl}/api/groups`, {
      data: { name: 'team', code: '', admins: [], members: [] },
    });
    expect(created.status()).toBe(409);
    expect((await created.json()).error).toContain('read from files');

    write('team.yaml', 'name: payments\nis_mocked: true\nmock: true\n');
    // Read on demand here, whether or not this system tells its changes: a test of its own holds the rest.
    const read = () => page.request.post(`${instance.baseUrl}/api/config/reload`);
    expect((await read()).status()).toBe(400);
    await page.reload();
    await expect(notice).toContainText('team.yaml Unknown key: mock.');
    await expect(notice).toContainText('those of the last good reading');

    write('team.yaml', 'name: payments\nis_mocked: true\n');
    await notice.getByRole('button', { name: 'Read the files again' }).click();
    await expect(page.getByRole('button', { name: /^No group/ })).toContainText('2 services');
    await unfold();
    await expect(page.getByTestId('service-card-payments')).toBeVisible();
    await expect(notice).not.toContainText('team.yaml');
  });
});
