// Signing in on the page of the identity provider (decision 8, src/auth/openid.rs). The server makes the address of that
// page and an attempt, which this browser keeps until it is back: without it, the code that comes back opens nothing, so
// that a link made by someone else signs nobody in under their account.
//
// The attempt is in the session storage because the page goes away meanwhile. It opens nothing by itself, and the answer
// of a service, which shares this origin, is shown in an origin of its own and cannot write there.
import { finishSignIn, startSignIn } from './api.js';
import { SaidError, say } from './i18n.svelte.js';

const ATTEMPT = 'mimicway-sign-in';

/** Leaves for the page of the provider. */
export async function goToProvider(go = (url) => window.location.assign(url)) {
  const { url, attempt } = await startSignIn();
  try {
    sessionStorage.setItem(ATTEMPT, attempt);
  } catch {
    throw new SaidError(
      say('This browser lets the page keep nothing: allow it to store data for Mimicway, then sign in.'),
    );
  }
  go(url);
}

/**
 * What the provider sends back in the address of the page, which then no longer shows it, with the attempt of this browser;
 * `null` when the page is opened in any other way.
 */
export function takeReturn(location = window.location) {
  const sent = new URLSearchParams(location.search);
  if (!sent.has('state') || !(sent.has('code') || sent.has('error'))) return null;
  window.history.replaceState({}, '', location.pathname);
  let attempt = null;
  try {
    attempt = sessionStorage.getItem(ATTEMPT);
    sessionStorage.removeItem(ATTEMPT);
  } catch {
    // Nothing could be kept there either.
  }
  return { code: sent.get('code'), error: sent.get('error'), state: sent.get('state'), attempt };
}

/** The session of whoever comes back, or why there is none. */
export async function comeBack({ code, error, state, attempt }) {
  // Before the refusal of the provider: anyone can write one in a link.
  if (!attempt) throw new SaidError(say('This sign-in was not started from this page: sign in again.'));
  if (code === null) {
    const known = /^[a-z_]{1,64}$/.test(error) ? error : '?';
    throw new SaidError(say('The identity provider did not sign you in ({0}).', known));
  }
  return finishSignIn({ code, state, attempt });
}
