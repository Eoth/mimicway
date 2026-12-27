import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { getServices, login } from '../lib/api.js';
import { auth, logout, setAuth } from '../lib/auth.svelte.js';

function answer(status, error) {
  vi.stubGlobal(
    'fetch',
    vi.fn().mockResolvedValue({ ok: false, status, statusText: '', json: async () => ({ error }) }),
  );
}

// What the sign-in screen shows is the message of the error thrown here.
describe('api.js - refused calls with authentication on', () => {
  beforeEach(() => {
    logout();
    auth.enabled = true;
  });
  afterEach(() => {
    logout();
    auth.enabled = false;
    vi.unstubAllGlobals();
  });

  it('says why a sign-in was refused, not that a session expired', async () => {
    answer(401, 'Invalid credentials.');
    await expect(login('alice', 'wrong')).rejects.toThrow('Invalid credentials.');
  });

  it('gives the time to wait after too many failed sign-ins', async () => {
    answer(429, 'Too many failed sign-ins: try again in 6 s.');
    await expect(login('alice', 'wrong')).rejects.toThrow('try again in 6 s.');
  });

  it('ends the session of a call whose token is refused', async () => {
    setAuth({ access_token: 'token', username: 'alice', is_super_admin: false });
    answer(401, 'Invalid or expired token.');
    await expect(getServices()).rejects.toThrow('Session expired, please sign in again');
    expect(auth.token).toBeFalsy();
  });
});
