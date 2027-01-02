// Judges the sign-in through an OpenID Connect provider (src/auth/openid.rs, decision 8) by the conformance suite of the
// OpenID Foundation for clients: a provider that lies on purpose, one test for each check a client owes. The suite sees
// what Mimicway asks; whether Mimicway then signs someone in is compared here with what the name of the test calls for.
//
//   node scripts/openid-conformance.mjs <address of the suite> [authority.pem] [test…]
//
// Run by hand: the suite is a Java program with a database (https://gitlab.com/openid/conformance-suite, started with
// `--fintechlabs.devmode=true`), served over https; `authority.pem` signed its certificate. Needs `cargo build`.
//
// What it does not see: the page (the calls are made here as the page makes them, frontend/e2e/openid.spec.js signs in
// with a browser), and what the suite does not test: the names, the groups, the settings.
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { request } from 'node:https';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.join(path.dirname(fileURLToPath(import.meta.url)), '..');
const [suite, authority, ...only] = process.argv.slice(2);
if (!suite) {
  console.error('usage: node scripts/openid-conformance.mjs <https address of the suite> [authority.pem] [test…]');
  process.exit(2);
}
const PORT = 7350;
const HERE = `http://localhost:${PORT}/`;
const CLIENT = { client_id: 'mimicway', client_secret: 'a-secret-of-32-letters-or-more-00', redirect_uri: HERE };
const PLANS = {
  'oidcc-client-basic-certification-test-plan': {
    request_type: 'plain_http_request',
    client_registration: 'static_client',
  },
  'oidcc-client-config-certification-test-plan': {
    request_type: 'plain_http_request',
    client_registration: 'static_client',
    client_auth_type: 'client_secret_basic',
    response_mode: 'default',
  },
};
// The tests whose provider tells the truth: someone signs in. Every other one lies, and nobody does.
const TRUE = [
  'oidcc-client-test',
  'oidcc-client-test-kid-absent-single-jwks',
  'oidcc-client-test-idtoken-sig-rs256',
  'oidcc-client-test-scope-userinfo-claims',
  'oidcc-client-test-client-secret-basic',
  'oidcc-client-test-discovery-jwks-uri-keys',
  'oidcc-client-test-signing-key-rotation-just-before-signing',
  'oidcc-client-test-signing-key-rotation',
];
// Two keys fit and the token names neither: a client may refuse, or try both. Either is right.
const EITHER = ['oidcc-client-test-kid-absent-multiple-jwks'];
// Over as soon as the provider's description is read, which Mimicway does when it starts: a call more is a fault there.
const DESCRIPTION_ONLY = ['oidcc-client-test-discovery-openid-config'];
// Over as soon as the keys are read: the name comes from the ID token, UserInfo is not asked.
const NO_USERINFO = ['oidcc-client-test-discovery-jwks-uri-keys'];

const ca = authority && readFileSync(authority);
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

async function ask(method, address, body) {
  const headers = body === undefined ? {} : { 'content-type': 'application/json' };
  const sent = request(address, { method, headers, ca });
  sent.end(body === undefined ? undefined : JSON.stringify(body));
  const [answer] = await once(sent, 'response');
  let text = '';
  for await (const piece of answer) text += piece;
  return { status: answer.statusCode, location: answer.headers.location, text };
}

async function suiteApi(method, call, body) {
  const { status, text } = await ask(method, `${suite}/api/${call}`, body);
  if (status >= 300) throw new Error(`${method} ${call}: ${status} ${text.slice(0, 300)}`);
  return JSON.parse(text);
}

/** Whether Mimicway signs someone in with this provider, and what it said. */
async function signIn(issuer, testModule) {
  const times = DESCRIPTION_ONLY.includes(testModule) ? 0 : /rotation$/.test(testModule) ? 2 : 1;
  const data = mkdtempSync(path.join(tmpdir(), 'mimicway-conformance-'));
  const child = spawn(path.join(root, 'target', 'debug', 'mimicway'), {
    env: {
      ...process.env,
      PORT: String(PORT),
      BIND_ADDRESS: '127.0.0.1',
      DATA_PATH: data,
      AUTH_ENABLED: 'true',
      OIDC_ISSUER: issuer,
      OIDC_CLIENT_ID: CLIENT.client_id,
      OIDC_CLIENT_SECRET: CLIENT.client_secret,
      OIDC_REDIRECT_URI: HERE,
      OIDC_USERNAME_CLAIM: NO_USERINFO.includes(testModule) ? 'sub' : 'name',
      ...(authority && { OIDC_CA_FILE: path.resolve(authority) }),
      NO_COLOR: '1',
    },
    stdio: ['ignore', 'pipe', 'inherit'],
  });
  const log = [];
  child.stdout.on('data', (text) => log.push(...String(text).split('\n')));
  const call = (name, body) =>
    fetch(`${HERE}api/auth/${name}`, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify(body),
    });
  try {
    for (let tries = 0; ; tries += 1) {
      const up = await fetch(`${HERE}api/health`).catch(() => null);
      if (up?.ok) break;
      if (tries > 100) throw new Error('Mimicway did not start');
      await sleep(100);
    }
    let signedIn = false;
    if (times === 0) await sleep(2000);
    for (let time = 0; time < times; time += 1) {
      const start = await call('start', {});
      if (!start.ok) break;
      const { url, attempt } = await start.json();
      const { location } = await ask('GET', url);
      if (!location) break;
      const back = new URL(location).searchParams;
      const finish = await call('finish', { code: back.get('code'), state: back.get('state'), attempt });
      signedIn = finish.ok;
    }
    const why = log.filter((line) => /refused|cannot be used/.test(line)).at(-1);
    return { signedIn, why: why?.replace(/^.*?(why|error)=/, '') };
  } finally {
    if (child.exitCode === null) {
      child.kill();
      await once(child, 'exit');
    }
    rmSync(data, { recursive: true, force: true });
  }
}

let wrong = 0;
for (const [plan, variant] of Object.entries(PLANS)) {
  const alias = `mimicway-${process.pid}`;
  const query = new URLSearchParams({ planName: plan, variant: JSON.stringify(variant) });
  const { id, modules } = await suiteApi('POST', `plan?${query}`, { alias, description: 'Mimicway', client: CLIENT });
  for (const { testModule, variant: own } of modules) {
    if (only.length && !only.includes(testModule)) continue;
    const module = new URLSearchParams({ test: testModule, plan: id, variant: JSON.stringify(own ?? {}) });
    const test = (await suiteApi('POST', `runner?${module}`)).id;
    let info;
    const until = async (...states) => {
      for (let tries = 0; tries < 60; tries += 1) {
        info = await suiteApi('GET', `info/${test}`);
        if (states.includes(info.status)) return;
        await sleep(250);
      }
    };
    await until('WAITING', 'INTERRUPTED', 'FINISHED');
    const { signedIn, why } = await signIn(`${suite}/test/a/${alias}/`, testModule);
    await until('FINISHED', 'INTERRUPTED');
    const expected = EITHER.includes(testModule) ? signedIn : TRUE.includes(testModule);
    // A client that refuses before the suite saw the end of its test leaves it waiting: only what it saw is judged.
    const right = signedIn === expected && !['FAILED'].includes(info.result);
    if (!right) wrong += 1;
    const refused = DESCRIPTION_ONLY.includes(testModule)
      ? 'nobody was sent there'
      : `refused: ${why ?? 'no reason logged'}`;
    const said = signedIn ? 'signed in' : refused;
    console.log(`${right ? 'ok   ' : 'WRONG'} ${testModule} [${info.status} ${info.result}] ${said}`);
  }
}
if (wrong) console.error(`${wrong} test(s) went wrong`);
process.exitCode = wrong ? 1 : 0;
