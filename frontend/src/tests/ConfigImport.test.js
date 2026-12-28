import { fireEvent, render, waitFor } from '@testing-library/svelte';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import ConfigImport from '../lib/components/ConfigImport.svelte';
import * as api from '../lib/api.js';
import { partOf } from '../lib/export-file.js';
import { group, importProps, mocked } from './helpers/screens.js';

vi.mock('../lib/api.js');

const shown = (over = {}) => {
  const told = { onImported: vi.fn(), onError: vi.fn(), onClose: vi.fn(), onReplaceAll: vi.fn() };
  return { told, ...render(ConfigImport, { props: { ...importProps, ...told, ...over } }) };
};

describe('the import of a file', () => {
  beforeEach(() => vi.clearAllMocks());

  it('creates what is new, under the code the server chose, and leaves what is here', async () => {
    const { told, getByTestId } = shown();
    await fireEvent.click(getByTestId('app-import-merge-button'));
    await waitFor(() => expect(told.onImported).toHaveBeenCalledWith(1, 1, 0));
    expect(api.createGroup.mock.calls).toEqual([[{ name: 'g2', code: 'c0d3f', admins: [], members: [] }]]);
    expect(api.createService.mock.calls).toEqual([[importProps.file.services[0]]]);
    expect(api.updateService).not.toHaveBeenCalled();
  });

  it('replaces a service only when the user asks', async () => {
    const { told, getByTestId } = shown();
    await fireEvent.click(getByTestId('config-import-replace-1'));
    await fireEvent.click(getByTestId('app-import-merge-button'));
    await waitFor(() => expect(told.onImported).toHaveBeenCalledWith(1, 1, 1));
    expect(api.updateService.mock.calls).toEqual([['b2', null, importProps.file.services[1]]]);
  });

  it('has nothing to do for a file that is already here', () => {
    const service = { ...importProps.comparison.services[2] };
    const comparison = { groups: [], services: [service] };
    const { getByTestId, queryByTestId } = shown({ comparison, canReplaceAll: false });
    expect(getByTestId('app-import-merge-button').disabled).toBe(true);
    expect(queryByTestId('app-import-replace-button')).toBeNull();
  });

  it('stops at the first refusal and says it', async () => {
    api.createGroup.mockRejectedValueOnce(new Error('no'));
    const { told, getByTestId } = shown();
    await fireEvent.click(getByTestId('app-import-merge-button'));
    await waitFor(() => expect(told.onError).toHaveBeenCalled());
    expect(api.createService).not.toHaveBeenCalled();
    expect(told.onImported).not.toHaveBeenCalled();
  });
});

describe('the export of a part', () => {
  it('holds no user name and no mark of automatic mode', () => {
    const mark = { observation: { name: 'secret-observation', group_name: null }, fingerprint: '1' };
    const service = { ...mocked, automatic: mark, rules: [{ ...mocked.rules[0], automatic: mark }] };
    const file = partOf([service], { ...group, admins: ['alice'], members: ['bob'] });
    expect(JSON.stringify(file)).not.toMatch(/secret-observation|alice|bob/);
    expect(file).toEqual({
      services: [mocked],
      groups: [{ name: group.name, code: group.code, admins: [], members: [] }],
    });
    expect(partOf([service]).groups).toEqual([]);
  });
});
