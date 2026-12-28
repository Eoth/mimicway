import { render, waitFor, fireEvent } from '@testing-library/svelte';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import App from '../App.svelte';
import * as api from '../lib/api.js';
import { resetGroupExpansionState } from '../lib/group-expansion-state.svelte.js';

vi.mock('../lib/api.js');

describe('App: duplicating a service', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    resetGroupExpansionState();
    api.getGroups.mockResolvedValue([]);
    api.getAuthStatus.mockResolvedValue({ enabled: false, show_reset_button: false });
    api.getMessagingStatus.mockRejectedValue(new Error('404 Not Found'));
  });

  it.each([undefined, 'es-ES'])('keeps the fake data locale of its source: %s', async (locale) => {
    const source = {
      name: 'customers',
      listen_path: '',
      real_target_url: '',
      is_mocked: true,
      rules: [],
      ...(locale && { fake_data_locale: locale }),
    };
    api.getServices.mockResolvedValue([source]);
    const { getByText, findByTestId, getByLabelText } = render(App);
    await waitFor(() => expect(getByText('1 service')).toBeInTheDocument());
    await fireEvent.click(getByText('1 service').closest('button'));
    await fireEvent.click(await findByTestId('service-card-clone-button-customers'));
    await waitFor(() => expect(getByLabelText('Fake data locale')).toHaveValue(locale ?? ''));
  });
});
