// The judge of the sign-in on the page of a provider (decision 8): `oidc-provider`, an implementation certified by the
// OpenID Foundation and written by someone else, which holds Mimicway to the rules a real provider does. It refuses a
// client without PKCE, a code used twice, a redirect address that is not declared, letter for letter.
//
// What it does not see: a provider that lies (src/auth/openid/tests.rs, scripts/openid-conformance.mjs), and what each
// product adds of its own.
import { generateKeyPairSync, randomBytes } from 'node:crypto';
import { once } from 'node:events';
import { createServer } from 'node:http';
import { Provider } from 'oidc-provider';

const CLIENT = 'mimicway';

/**
 * A provider that signs in whoever is in `people`, by any password: `{ login: claims }`, where the login is also the
 * `sub`. `home`: the address Mimicway is opened at. `inIdToken`: the claims come with the ID token; otherwise, as the
 * standard has it, the UserInfo endpoint alone gives them. Gives the settings of an instance, and `stop`.
 */
export async function startProvider({ home, people, secret, inIdToken = false }) {
  const server = createServer().listen(0, '127.0.0.1');
  await once(server, 'listening');
  const issuer = `http://127.0.0.1:${server.address().port}`;
  const { privateKey } = generateKeyPairSync('rsa', { modulusLength: 2048 });
  const provider = new Provider(issuer, {
    clients: [
      {
        client_id: CLIENT,
        ...(secret && { client_secret: secret }),
        token_endpoint_auth_method: secret ? 'client_secret_basic' : 'none',
        redirect_uris: [home],
        response_types: ['code'],
        grant_types: ['authorization_code'],
      },
    ],
    claims: { openid: ['sub'], profile: ['preferred_username', 'groups'] },
    conformIdTokenClaims: !inIdToken,
    ttl: { Interaction: 600, Session: 600, Grant: 600, AccessToken: 60, IdToken: 60 },
    pkce: { required: () => true },
    cookies: { keys: [randomBytes(32).toString('hex')] },
    jwks: { keys: [{ ...privateKey.export({ format: 'jwk' }), use: 'sig', alg: 'RS256', kid: 'k1' }] },
    findAccount: (_, login) => people[login] && { accountId: login, claims: () => ({ sub: login, ...people[login] }) },
  });
  server.on('request', provider.callback());
  return {
    issuer,
    settings: {
      AUTH_ENABLED: 'true',
      OIDC_ISSUER: issuer,
      OIDC_CLIENT_ID: CLIENT,
      OIDC_REDIRECT_URI: home,
      ...(secret && { OIDC_CLIENT_SECRET: secret }),
    },
    stop: () => {
      server.closeAllConnections();
      server.close();
    },
  };
}

/** Signs in on the page of the provider, which then asks whether Mimicway may know who it is. */
export async function signInThere(page, login) {
  await page.locator('input[name="login"]').fill(login);
  await page.locator('input[name="password"]').fill('any');
  await page.getByRole('button', { name: 'Sign-in' }).click();
  await page.getByRole('button', { name: 'Continue' }).click();
}
