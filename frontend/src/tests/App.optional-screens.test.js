import { render, waitFor, fireEvent } from '@testing-library/svelte';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import App from '../App.svelte';
import * as api from '../lib/api.js';
import { auth, logout } from '../lib/auth.svelte.js';

vi.mock('../lib/api.js');

// The buttons of the Kafka and TCP screens follow who is signed in: the server answers 401 before the sign-in, and
// lets super-admins alone use either screen (403 on the TCP status, a refused log behind the Kafka one).
describe('App: the buttons of the optional screens follow the signed-in user', () => {
  const kafka = (c) => c.querySelector('[data-testid="app-nav-messaging-button"]');
  const tcp = (c) => c.querySelector('[data-testid="app-nav-tcp-button"]');
  const loginForm = (c) => c.querySelector('form.login-form');

  beforeEach(() => {
    vi.clearAllMocks();
    logout();
    api.getServices.mockResolvedValue([]);
    api.getGroups.mockResolvedValue([]);
    api.getVersion.mockResolvedValue({});
    api.getAuthStatus.mockResolvedValue({ enabled: true, show_reset_button: false });
    api.login.mockImplementation(async (username) => ({
      access_token: `token-${username}`,
      username,
      is_super_admin: username === 'admin',
    }));
    api.getMessagingStatus.mockImplementation(async () => {
      if (!auth.token) throw new Error('401');
      return { available: true };
    });
    api.getTcpStatus.mockImplementation(async () => {
      if (!auth.token) throw new Error('401');
      if (!auth.isSuperAdmin) throw new Error('403');
      return [];
    });
  });

  async function signIn(container, username) {
    await waitFor(() => expect(loginForm(container)).toBeInTheDocument());
    for (const [name, value] of [
      ['username', username],
      ['password', 'p'],
    ]) {
      const field = container.querySelector(`[data-testid="login-form-${name}-input"]`);
      field.value = value;
      await fireEvent.input(field);
    }
    await fireEvent.submit(loginForm(container));
    await waitFor(() => expect(loginForm(container)).not.toBeInTheDocument());
  }

  it('shows them to a super-admin after the sign-in, without a reload, and not to the next user', async () => {
    const { container } = render(App);
    await signIn(container, 'admin');
    await waitFor(() => expect(kafka(container)).toBeInTheDocument());
    expect(tcp(container)).toBeInTheDocument();

    await fireEvent.click(container.querySelector('[data-testid="app-logout-button"]'));
    await waitFor(() => expect(loginForm(container)).toBeInTheDocument());
    expect(kafka(container)).not.toBeInTheDocument();
    expect(tcp(container)).not.toBeInTheDocument();

    api.getTcpStatus.mockClear();
    await signIn(container, 'dave');
    await waitFor(() => expect(api.getTcpStatus).toHaveBeenCalled());
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(kafka(container)).not.toBeInTheDocument();
    expect(tcp(container)).not.toBeInTheDocument();
  });
});
