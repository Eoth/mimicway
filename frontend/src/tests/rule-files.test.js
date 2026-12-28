import { fireEvent, render, waitFor } from '@testing-library/svelte';
import fc from 'fast-check';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import ConfigImport from '../lib/components/ConfigImport.svelte';
import RuleForm from '../lib/components/RuleForm.svelte';
import * as api from '../lib/api.js';
import { exportAs, filesNamed } from '../lib/export-file.js';
import { readFiles, sendFiles } from '../lib/files.js';
import { save } from '../lib/save-file.js';
import { seeded } from './helpers/fast-check-seed.js';
import { importProps, mocked } from './helpers/screens.js';

vi.mock('../lib/api.js');
vi.mock('../lib/save-file.js');

const SHA = 'ab'.repeat(32);
const OTHER = 'cd'.repeat(32);
const file = { sha256: SHA, name: 'invoice.pdf' };

const answering = (response, scenarios = []) => ({
  ...mocked,
  rules: [{ ...mocked.rules[0], response: { status: 200, headers: [], body: [], ...response }, scenarios }],
});

const pdf = (name = 'invoice.pdf', type = 'application/pdf') => new File(['%PDF'], name, { type });
const choose = (input, chosen) => {
  Object.defineProperty(input, 'files', { value: [chosen], configurable: true });
  return fireEvent.change(input);
};

async function opened(response) {
  const onSave = vi.fn();
  const rule = { ...answering(response).rules[0], response_mode: response.file ? 'file' : 'json-paste' };
  const view = render(RuleForm, { props: { rule, existingRules: [], onSave } });
  if (!response.file) await fireEvent.click(view.getByTestId('rule-form-mode-button-file'));
  const input = await view.findByTestId('rule-form-file-input');
  const saved = async () => {
    onSave.mockClear();
    await fireEvent.submit(view.container.querySelector('form'));
    await waitFor(() => expect(onSave).toHaveBeenCalled());
    return onSave.mock.calls[0][0];
  };
  return { ...view, input, saved, onSave };
}

beforeEach(() => {
  vi.resetAllMocks();
  api.checkRuleConflicts.mockResolvedValue({ conflicts: [] });
  api.isFileHere.mockResolvedValue(true);
});

describe('the file of a rule, in its form', () => {
  it('is sent when it is chosen, then named by the rule with its content type', async () => {
    api.sendFile.mockResolvedValue({ sha256: SHA });
    const { input, saved, onSave, container, getByTestId, findByTestId } = await opened({
      headers: [
        { name: 'content-type', value: 'application/json' },
        { name: 'X-A', value: '1' },
      ],
    });
    await fireEvent.submit(container.querySelector('form'));
    expect(onSave).not.toHaveBeenCalled();
    expect(container).toHaveTextContent('Choose the file the rule answers with.');

    await choose(input, pdf());
    expect(await findByTestId('rule-form-file-name')).toHaveTextContent('invoice.pdf');
    const rule = await saved();
    expect(rule.response.file).toEqual(file);
    expect(rule.response.body).toEqual([]);
    expect(rule.response_mode).toBe('file');
    expect(rule.response.headers).toEqual([
      { name: 'Content-Type', value: 'application/pdf' },
      { name: 'X-A', value: '1' },
    ]);
    // Another format: the file goes, and with a warning.
    await fireEvent.click(getByTestId('rule-form-mode-button-empty'));
    await fireEvent.click(getByTestId('rule-form-mode-switch-confirm-button'));
    expect((await saved()).response.file).toBeNull();
  });

  it('takes its type with it when another format is chosen, and brings it back', async () => {
    const headers = [
      { name: 'Content-Type', value: 'application/pdf' },
      { name: 'X-A', value: '1' },
    ];
    const { saved, getByTestId } = await opened({ file, headers });
    const goTo = async (format) => {
      await fireEvent.click(getByTestId(`rule-form-mode-button-${format}`));
      await fireEvent.click(getByTestId('rule-form-mode-switch-confirm-button'));
    };
    await goTo('text');
    expect((await saved()).response).toMatchObject({ file: null, headers: [headers[1]] });
    await fireEvent.click(getByTestId('rule-form-mode-button-file'));
    expect((await saved()).response).toMatchObject({ file, headers });
  });

  it('is forgotten when another format is chosen while it is on its way', async () => {
    let answer;
    api.sendFile.mockImplementation(() => new Promise((resolve) => (answer = resolve)));
    const { input, saved, getByTestId } = await opened({});
    await choose(input, pdf());
    await fireEvent.click(getByTestId('rule-form-mode-button-text'));
    answer({ sha256: SHA });
    await new Promise((resolve) => setTimeout(resolve));
    expect((await saved()).response).toMatchObject({ file: null, headers: [] });
  });

  it('keeps the rule from being saved while it is on its way, and the last one chosen wins', async () => {
    const answers = [];
    api.sendFile.mockImplementation(() => new Promise((resolve) => answers.push(resolve)));
    const { input, findByTestId, queryByTestId, saved } = await opened({});
    await choose(input, pdf('first.pdf'));
    await choose(input, pdf('second.png', ''));
    expect(input.validationMessage).toBe('Sending second.png…');
    answers[1]({ sha256: OTHER });
    expect(await findByTestId('rule-form-file-name')).toHaveTextContent('second.png');
    answers[0]({ sha256: SHA });
    await waitFor(() => expect(input.validationMessage).toBe(''));
    expect(queryByTestId('rule-form-file-refused')).toBeNull();
    const { response } = await saved();
    expect(response.file).toEqual({ sha256: OTHER, name: 'second.png' });
    expect(response.headers).toEqual([{ name: 'Content-Type', value: 'application/octet-stream' }]);
  });

  it('says a refusal, a file too large and a file that the server does not have', async () => {
    api.isFileHere.mockResolvedValue(false);
    const { input, findByTestId, getByTestId } = await opened({ file });
    expect(await findByTestId('rule-form-file-missing')).toBeInTheDocument();
    const large = pdf();
    Object.defineProperty(large, 'size', { value: 10 * 1024 * 1024 + 1 });
    await choose(input, large);
    expect(await findByTestId('rule-form-file-refused')).toHaveTextContent('larger than 10 MiB');
    expect(api.sendFile).not.toHaveBeenCalled();
    api.sendFile.mockRejectedValue(new Error('no room'));
    await choose(input, pdf());
    await waitFor(() => expect(getByTestId('rule-form-file-refused')).toHaveTextContent('no room'));
    expect(getByTestId('rule-form-file-name')).toHaveTextContent('invoice.pdf');
  });
});

describe('the files of a configuration', () => {
  it('are those of the rules and of their scenarios, each once', () => {
    const scenarios = [
      { name: 'a', response: { file: { sha256: OTHER } } },
      { name: 'b', response: { file } },
    ];
    expect(filesNamed({ services: [answering({ file }, scenarios), answering({}), { name: 'x' }] })).toEqual([
      SHA,
      OTHER,
    ]);
  });

  it('come back as they were from the text that holds them', async () => {
    const bytes = fc.uint8Array({ maxLength: 300 });
    await fc.assert(
      fc.asyncProperty(bytes, async (kept) => {
        api.readFile.mockResolvedValue(new Blob([kept]));
        const files = JSON.parse(JSON.stringify(await readFiles([SHA])));
        api.sendFile.mockClear();
        api.sendFile.mockResolvedValue({ sha256: SHA });
        await sendFiles(files, [SHA]);
        const sent = await api.sendFile.mock.calls[0][0].arrayBuffer();
        expect(new Uint8Array(sent)).toEqual(kept);
      }),
      seeded(20261228, { numRuns: 60 }),
    );
  });

  it('leave with it, but those the server does not have, which is said', async () => {
    const notify = vi.fn();
    api.readFile.mockImplementation(async (sha256) => (sha256 === SHA ? new Blob(['%PDF']) : null));
    const services = [answering({ file }, [{ name: 'a', response: { file: { sha256: OTHER } } }])];
    await exportAs({ services, groups: [] }, 'config', notify);
    expect(JSON.parse(save.mock.calls[0][0]).files).toEqual({ [SHA]: btoa('%PDF') });
    expect(notify.mock.calls[0][1]).toBe('error');
    await exportAs({ services: [answering({})], groups: [] }, 'config', notify);
    expect(JSON.parse(save.mock.calls[1][0])).not.toHaveProperty('files');
    expect(notify.mock.calls[1][1]).toBe('success');
    api.readFile.mockRejectedValue(new Error('away'));
    await exportAs({ services, groups: [] }, 'config', notify);
    expect(save).toHaveBeenCalledTimes(2);
    expect(notify.mock.calls[2][1]).toBe('error');
  });

  it('are sent before the services that name them, and a damaged one stops the import', async () => {
    const services = [answering({ file }), answering({ file: { sha256: OTHER, name: 'b' } })];
    const props = {
      ...importProps,
      file: { groups: [], services },
      comparison: {
        groups: [],
        services: [
          { name: 'a', group_name: null, state: 'new' },
          { name: 'b', group_name: null, state: 'same' },
        ],
      },
      files: { [SHA]: btoa('%PDF'), [OTHER]: btoa('other') },
      onImported: vi.fn(),
      onError: vi.fn(),
    };
    const order = [];
    api.sendFile.mockImplementation(async () => (order.push('file'), { sha256: SHA }));
    api.createService.mockImplementation(async () => order.push('service'));
    const { getByTestId, unmount } = render(ConfigImport, { props });
    await fireEvent.click(getByTestId('app-import-merge-button'));
    await waitFor(() => expect(props.onImported).toHaveBeenCalledWith(1, 0, 0));
    expect(order).toEqual(['file', 'service']);
    unmount();

    // The service that is here already has lost its file.
    api.isFileHere.mockResolvedValue(false);
    const sent = api.sendFile.mock.calls.length;
    api.sendFile.mockImplementation(async (blob) => ({ sha256: blob.size === 4 ? SHA : OTHER }));
    const lost = render(ConfigImport, { props });
    await fireEvent.click(lost.getByTestId('app-import-merge-button'));
    await waitFor(() => expect(props.onImported).toHaveBeenCalledTimes(2));
    expect(api.sendFile.mock.calls.length).toBe(sent + 2);
    order.length = 0;
    order.push('file', 'service');
    lost.unmount();

    for (const damaged of [btoa('changed'), 'not base64 !', 7]) {
      api.sendFile.mockResolvedValue({ sha256: OTHER });
      props.onError.mockClear();
      const again = render(ConfigImport, { props: { ...props, files: { [SHA]: damaged } } });
      await fireEvent.click(again.getByTestId('app-import-merge-button'));
      await waitFor(() => expect(props.onError).toHaveBeenCalled());
      again.unmount();
    }
    expect(order).toEqual(['file', 'service']);
  });
});
