// A Keycloak realm for the specs that sign in for real: it publishes the key it signs its tokens with, and signs in
// any user whose password is `PASSWORD`. The one of the server's tests is src/auth/test_realm.rs.
import { generateKeyPairSync, sign } from 'node:crypto';
import { once } from 'node:events';
import { createServer } from 'node:http';

export const PASSWORD = 'right';
const REALM = 'test-realm';
const CLIENT = 'mimicway';

/** The settings an instance needs to sign users in there, and `stop`. */
export async function startRealm(superAdmins) {
  const { privateKey, publicKey } = generateKeyPairSync('ec', { namedCurve: 'P-256' });
  const base64 = (value) => Buffer.from(JSON.stringify(value)).toString('base64url');
  let url;
  const tokenOf = (username) => {
    const now = Math.floor(Date.now() / 1000);
    const claims = {
      iss: `${url}/realms/${REALM}`,
      azp: CLIENT,
      preferred_username: username,
      iat: now,
      exp: now + 300,
    };
    const signed = `${base64({ alg: 'ES256', kid: 'k1' })}.${base64(claims)}`;
    const signature = sign('sha256', Buffer.from(signed), { key: privateKey, dsaEncoding: 'ieee-p1363' });
    return `${signed}.${signature.toString('base64url')}`;
  };
  const server = createServer(async (req, res) => {
    let body = '';
    for await (const piece of req) body += piece;
    const form = new URLSearchParams(body);
    const answer = (status, json) =>
      res.writeHead(status, { 'content-type': 'application/json' }).end(JSON.stringify(json));
    if (req.url === `/realms/${REALM}/protocol/openid-connect/certs`) {
      const key = { ...publicKey.export({ format: 'jwk' }), use: 'sig', alg: 'ES256', kid: 'k1' };
      return answer(200, { keys: [key] });
    }
    if (form.get('password') !== PASSWORD) return answer(401, {});
    return answer(200, { access_token: tokenOf(form.get('username')), expires_in: 300 });
  }).listen(0, '127.0.0.1');
  await once(server, 'listening');
  url = `http://127.0.0.1:${server.address().port}`;
  return {
    settings: {
      AUTH_ENABLED: 'true',
      KEYCLOAK_URL: url,
      KEYCLOAK_REALM: REALM,
      KEYCLOAK_CLIENT_ID: CLIENT,
      SUPER_ADMINS: superAdmins,
    },
    stop: () => {
      server.closeAllConnections();
      server.close();
    },
  };
}
