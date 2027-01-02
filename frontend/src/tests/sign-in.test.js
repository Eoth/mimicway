import { render, waitFor, fireEvent } from '@testing-library/svelte';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import App from '../App.svelte';
import * as api from '../lib/api.js';
import { auth, logout } from '../lib/auth.svelte.js';
import { textOf } from '../lib/i18n.svelte.js';
import { comeBack, goToProvider, takeReturn } from '../lib/sign-in.js';

vi.mock('../lib/api.js');

// Signing in on the page of the provider, as the page of Mimicway sees it. The provider itself, and the way there and
// back in a browser, are in e2e/openid.spec.js.
const START = { url: 'https://id.example.com/authorize?state=s', attempt: 'an-attempt' };
const SESSION = { access_token: 'mimicway-session_1', username: 'alice', is_super_admin: false };
const saidBy = async (promise) => {
  const error = await promise.then(
    () => null,
    (e) => e,
  );
  return textOf(error?.said ?? error?.message);
};

beforeEach(() => {
  vi.resetAllMocks();
  logout();
  Object.assign(auth, { enabled: false, provider: null });
  sessionStorage.clear();
  window.history.replaceState({}, '', '/');
});
afterEach(() => vi.restoreAllMocks());

describe('sign-in: the way there and back', () => {
  it('keeps the attempt of this browser, then leaves', async () => {
    api.startSignIn.mockResolvedValue(START);
    const go = vi.fn(() => expect(sessionStorage.length).toBe(1));
    await goToProvider(go);
    expect(go).toHaveBeenCalledExactlyOnceWith(START.url);
  });

  it('does not leave when the browser keeps nothing: the way back would sign nobody in', async () => {
    api.startSignIn.mockResolvedValue(START);
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new DOMException('denied', 'SecurityError');
    });
    const go = vi.fn();
    expect(await saidBy(goToProvider(go))).toContain('allow it to store data');
    expect(go).not.toHaveBeenCalled();
  });

  it('takes what the provider sends once: neither the address nor the browser holds it after', async () => {
    api.startSignIn.mockResolvedValue(START);
    await goToProvider(() => {});
    window.history.replaceState({}, '', '/?code=c&state=s&iss=https%3A%2F%2Fid.example.com');
    expect(takeReturn()).toEqual({ code: 'c', error: null, state: 's', attempt: 'an-attempt' });
    expect(window.location.search).toBe('');
    expect(sessionStorage.length).toBe(0);
    expect(takeReturn()).toBeNull();
  });

  it.each(['', '?token=t', '?state=s', '?code=c', '?error=e'])('leaves the address %j alone', (search) => {
    window.history.replaceState({}, '', `/${search}`);
    expect(takeReturn()).toBeNull();
    expect(window.location.search).toBe(search);
  });

  it('sends nothing to the server without an attempt of this browser', async () => {
    for (const back of [{ code: 'c' }, { code: null, error: 'access_denied' }]) {
      expect(await saidBy(comeBack({ state: 's', attempt: null, ...back }))).toContain('not started from this page');
    }
    expect(api.finishSignIn).not.toHaveBeenCalled();
  });

  it('names a refusal by the word of the standard, and repeats nothing else that the address says', async () => {
    const refusal = (error) => saidBy(comeBack({ code: null, error, state: 's', attempt: 'a' }));
    expect(await refusal('access_denied')).toBe('The identity provider did not sign you in (access_denied).');
    for (const error of ['Call 0800 123 now', '<b>', 'a'.repeat(65), '']) {
      expect(await refusal(error)).toBe('The identity provider did not sign you in (?).');
    }
  });
});

describe('App: signed in on the page of a provider', () => {
  const at = (container, id) => container.querySelector(`[data-testid="${id}"]`);

  beforeEach(() => {
    api.getAuthStatus.mockResolvedValue({ enabled: true, show_reset_button: false, provider: 'id.example.com' });
    api.getServices.mockResolvedValue([]);
    api.getGroups.mockResolvedValue([]);
    api.getVersion.mockResolvedValue({ version: '1.2.3' });
    api.getMessagingStatus.mockRejectedValue(new Error('off'));
    api.getTcpStatus?.mockRejectedValue(new Error('off'));
    api.getConfigSource.mockResolvedValue({ read_only: false });
    api.endSession.mockResolvedValue(null);
  });

  const cameBack = () => {
    sessionStorage.setItem('mimicway-sign-in', 'an-attempt');
    window.history.replaceState({}, '', '/?code=c&state=s');
  };

  it('opens the session of whoever comes back, and ends it on the server at sign-out', async () => {
    cameBack();
    api.finishSignIn.mockResolvedValue(SESSION);
    let tokenAtTheEnd;
    api.endSession.mockImplementation(async () => {
      tokenAtTheEnd = auth.token;
    });
    const { container } = render(App);
    await waitFor(() => expect(at(container, 'app-user-badge')).toHaveTextContent('alice'));
    expect(api.finishSignIn).toHaveBeenCalledExactlyOnceWith({ code: 'c', state: 's', attempt: 'an-attempt' });
    await fireEvent.click(at(container, 'app-logout-button'));
    expect(tokenAtTheEnd).toBe('mimicway-session_1');
    expect(auth.token).toBeNull();
    await waitFor(() => expect(at(container, 'login-signed-out')).toHaveTextContent('not of id.example.com'));
  });

  it('says why whoever comes back is not signed in', async () => {
    cameBack();
    api.finishSignIn.mockRejectedValue(new Error('Your account is not one of those.'));
    const { container } = render(App);
    await waitFor(() => expect(at(container, 'login-form-error')).toHaveTextContent('not one of those'));
    expect(at(container, 'login-provider-button')).toBeEnabled();
  });

  it('takes no token from the address: only the provider signs in', async () => {
    window.history.replaceState({}, '', '/?token=t');
    const { container } = render(App);
    await waitFor(() => expect(at(container, 'login-provider-button')).toBeInTheDocument());
    expect(api.validateToken).not.toHaveBeenCalled();
    expect(container.querySelector('input')).toBeNull();
  });

  it('says why nobody can leave for the provider, and lets them try again', async () => {
    api.startSignIn.mockRejectedValue(new Error('Authentication service unavailable.'));
    const { container } = render(App);
    await waitFor(() => expect(at(container, 'login-provider-button')).toBeInTheDocument());
    await fireEvent.click(at(container, 'login-provider-button'));
    await waitFor(() => expect(at(container, 'login-form-error')).toHaveTextContent('service unavailable'));
    expect(at(container, 'login-provider-button')).toBeEnabled();
  });
});
