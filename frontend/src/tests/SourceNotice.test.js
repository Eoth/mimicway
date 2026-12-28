import { fireEvent, render, waitFor } from '@testing-library/svelte';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import App from '../App.svelte';
import * as api from '../lib/api.js';
import { logout } from '../lib/auth.svelte.js';

vi.mock('../lib/api.js');

// The mocks of a server may come from files: every screen says so, and what is wrong with them.
describe('mocks that come from files', () => {
  const notice = (container) => container.querySelector('[data-testid="source-notice"]');

  beforeEach(() => {
    vi.resetAllMocks();
    logout();
    api.getServices.mockResolvedValue([]);
    api.getGroups.mockResolvedValue([]);
    api.getAuthStatus.mockResolvedValue({ enabled: false, show_reset_button: false });
  });

  it.each([[{ read_only: false }], [null], [undefined]])('are not spoken of for the answer %j', async (answer) => {
    api.getConfigSource.mockResolvedValue(answer);
    const { container } = render(App);
    await waitFor(() => expect(api.getConfigSource).toHaveBeenCalled());
    await waitFor(() => expect(api.getServices).toHaveBeenCalled());
    expect(notice(container)).not.toBeInTheDocument();
  });

  it('are said to be changed there, without a button when all is well', async () => {
    api.getConfigSource.mockResolvedValue({ read_only: true, directory: '/mocks', followed: true });
    const { container } = render(App);
    await waitFor(() => expect(notice(container)).toHaveTextContent('Directory: /mocks'));
    expect(notice(container)).toHaveTextContent('they are changed there, not here');
    expect(notice(container).querySelector('button')).not.toBeInTheDocument();
  });

  it('show what is wrong with each file, until they are read again', async () => {
    const wrong = { read_only: true, directory: '/mocks', followed: true };
    const problems = [
      { file: 'a.yaml', message: 'Unknown key: x.' },
      { file: 'a.yaml', message: 'Unknown key: x.' },
    ];
    api.getConfigSource.mockResolvedValue({ ...wrong, problems });
    api.reloadConfig.mockRejectedValue(new Error('a.yaml: Unknown key: x.'));
    const { container } = render(App);
    await waitFor(() => expect(notice(container)?.querySelectorAll('li')).toHaveLength(2));
    await fireEvent.click(notice(container).querySelector('button'));
    await waitFor(() => expect(container).toHaveTextContent('Error: a.yaml: Unknown key: x.'));

    api.reloadConfig.mockResolvedValue(null);
    api.getConfigSource.mockResolvedValue(wrong);
    const asked = api.getServices.mock.calls.length;
    await waitFor(() => expect(notice(container).querySelector('button')).toBeEnabled());
    await fireEvent.click(notice(container).querySelector('button'));
    await waitFor(() => expect(notice(container).querySelector('li')).not.toBeInTheDocument());
    expect(api.getServices.mock.calls.length).toBeGreaterThan(asked);
  });

  it('are read again by hand where the system does not tell their changes', async () => {
    api.getConfigSource.mockResolvedValue({ read_only: true, directory: '/mocks', followed: false });
    const { container } = render(App);
    await waitFor(() => expect(notice(container)).toHaveTextContent('read them again after a change'));
    expect(notice(container).querySelector('button')).toBeInTheDocument();
  });
});
