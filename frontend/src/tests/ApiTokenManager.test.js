import { render, fireEvent, waitFor, screen } from '@testing-library/svelte';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import ApiTokenManager from '../lib/components/ApiTokenManager.svelte';
import * as api from '../lib/api.js';

vi.mock('../lib/api.js');

const NOW = Date.now();
const token = (name, more = {}) => ({
  name,
  scope: 'read',
  groups: ['orders'],
  created_by: 'alice',
  created_at: NOW,
  expires_at: NOW + 86_400_000,
  ...more,
});
const groups = [{ name: 'orders' }, { name: 'stock' }];

describe('ApiTokenManager', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    api.getTokens.mockResolvedValue([]);
  });

  const type = (testid, value) => {
    const el = screen.getByTestId(testid);
    el.value = value;
    return fireEvent.input(el);
  };

  it('shows the secret of the token it creates, and forgets it once that token is revoked', async () => {
    api.createToken.mockImplementation(async (asked) => ({ ...token(asked.name), secret: 'mimicway_abc' }));
    api.revokeToken.mockResolvedValue(null);
    render(ApiTokenManager, { groups });
    await screen.findByTestId('token-manager-empty-message');
    await type('token-manager-name-input', ' ci ');
    await fireEvent.click(screen.getByTestId('token-manager-group-orders'));
    await fireEvent.submit(screen.getByTestId('token-manager-create-button').closest('form'));
    expect(await screen.findByTestId('token-manager-secret')).toHaveTextContent('mimicway_abc');
    expect(api.createToken).toHaveBeenCalledWith({
      name: 'ci',
      scope: 'read',
      groups: ['orders'],
      expires_in_days: 90,
    });
    await fireEvent.click(screen.getByTestId('token-manager-revoke-button-ci'));
    expect(api.revokeToken).not.toHaveBeenCalled();
    await fireEvent.click(screen.getByTestId('confirm-dialog-confirm-button'));
    await waitFor(() => expect(screen.queryByTestId('token-manager-secret')).toBeNull());
    expect(api.revokeToken).toHaveBeenCalledWith('ci');
  });

  it('asks for no group for an admin token, even those chosen before', async () => {
    api.createToken.mockRejectedValue(new Error('no'));
    render(ApiTokenManager, { groups });
    await type('token-manager-name-input', 'ci');
    await fireEvent.click(screen.getByTestId('token-manager-group-orders'));
    await fireEvent.change(screen.getByTestId('token-manager-scope-select'), { target: { value: 'admin' } });
    expect(screen.queryByTestId('token-manager-group-orders')).toBeNull();
    await fireEvent.submit(screen.getByTestId('token-manager-create-button').closest('form'));
    await waitFor(() => expect(api.createToken).toHaveBeenCalled());
    expect(api.createToken.mock.calls[0][0].groups).toEqual([]);
    expect(await screen.findByTestId('token-manager-error')).toHaveTextContent('no');
    expect(screen.queryByTestId('token-manager-secret')).toBeNull();
  });

  it('tells a token that ended, and one that lost its groups', async () => {
    api.getTokens.mockResolvedValue([token('old', { expires_at: NOW - 1 }), token('lost', { groups: [] })]);
    render(ApiTokenManager, { groups });
    expect(await screen.findByTestId('token-manager-item-old')).toHaveTextContent('Expired');
    expect(screen.getByTestId('token-manager-item-lost')).toHaveTextContent('it opens nothing');
    expect(screen.getByTestId('token-manager-item-lost')).not.toHaveTextContent('Expired');
  });
});
