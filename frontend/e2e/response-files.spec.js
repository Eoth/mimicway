// A rule that answers with a file, chosen in its form, then met by another client; and the same file on the way from one
// configuration to another, inside its export.
import { createHash, randomBytes } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { test, expect } from './fixtures.mjs';

const BASE = 'http://localhost:7342';

test('a rule answers with the file chosen, and an export brings it back after a reset', async ({
  page,
  request,
}, info) => {
  await request.delete(`${BASE}/api/config/reset`);
  const created = await request.post(`${BASE}/api/services`, {
    data: {
      name: 'billing',
      listen_path: '',
      real_target_url: '',
      is_mocked: true,
      rewrite_directory_urls: false,
      group_name: null,
      wsdl_mode: 'auto',
      rules: [
        {
          name: 'invoice',
          method: 'GET',
          sub_path: null,
          action: 'mock',
          script: null,
          conditions: { all_of: [], any_of: [] },
          response: { status: 200, headers: [], body: [] },
        },
      ],
    },
  });
  expect(created.status()).toBe(201);
  // New bytes at each run: the server cannot have the file from an earlier one.
  const newPdf = () => Buffer.concat([Buffer.from('%PDF-1.7\n'), randomBytes(3_000_000)]);
  const digest = (bytes) => createHash('sha256').update(bytes).digest('hex');
  const pdf = newPdf();
  const answered = async (pdf) => {
    const response = await request.get(`${BASE}/billing`);
    expect(response.status()).toBe(200);
    expect(response.headers()['content-type']).toBe('application/pdf');
    expect((await response.body()).equals(pdf)).toBe(true);
  };

  await page.goto('/');
  await page.getByTestId('service-group-header-ungrouped').click();
  await page.getByTestId('service-card-configure-button-billing').click();
  await page.getByTestId('rule-list-edit-button-invoice').click();
  await page.getByTestId('rule-form-mode-button-file').click();
  const chosen = { name: 'invoice 42.pdf', mimeType: 'application/pdf', buffer: pdf };
  await page.getByTestId('rule-form-file-input').setInputFiles(chosen);
  await expect(page.getByTestId('rule-form-file-name')).toContainText('invoice 42.pdf');
  await page.getByTestId('rule-form-submit-button').click();
  await expect(page.getByTestId('rule-form-submit-button')).toBeHidden();
  await expect(page.getByText('answer 200 with the file "invoice 42.pdf"')).toBeVisible();
  await answered(pdf);

  await page.goto('/');
  const downloading = page.waitForEvent('download');
  await page.getByTestId('app-configuration').click();
  await page.getByTestId('app-export-button').click();
  const path = await (await downloading).path();
  const exported = JSON.parse(readFileSync(path, 'utf8'));
  const sha256 = digest(pdf);
  expect(Object.keys(exported.files)).toEqual([sha256]);
  expect(exported.services[0].rules[0].response.file).toEqual({ sha256, name: 'invoice 42.pdf' });

  // An instance that has never seen the file: this one keeps those it was sent, so the export gets another in its place.
  const unseen = newPdf();
  exported.files = { [digest(unseen)]: unseen.toString('base64') };
  exported.services[0].rules[0].response.file.sha256 = digest(unseen);
  await request.delete(`${BASE}/api/config/reset`);
  const elsewhere = info.outputPath('config.json');
  writeFileSync(elsewhere, JSON.stringify(exported));
  await page.reload();
  await page.getByTestId('app-import-file-input').setInputFiles(elsewhere);
  await page.getByTestId('app-import-merge-button').click();
  await expect(page.getByTestId('app-import-merge-button')).toBeHidden();
  await answered(unseen);
});
