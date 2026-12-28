// Mimicway from a JavaScript test: load mocks, start again, check what the application called.
//
// One file without any dependency, for Node 20 and later: copy it beside your tests, whatever runs them (Playwright,
// Vitest, node:test...). It calls the management API of Mimicway and does nothing else.
//
//   const mimicway = new Mimicway('http://localhost:7342');
//   await mimicway.load('mocks.json');
//   await mimicway.reset();
//   ...the application makes its calls...
//   await mimicway.verify(calls('POST', '/payments/payments').withJson('/amount', 42).times(1));
//
// Starting again is for everyone who uses the instance: the test files that share one run one at a time
// (node --test --test-concurrency=1, Vitest --no-file-parallelism, Playwright --workers=1), or a check is refused.
import { AssertionError } from 'node:assert';
import { createHash } from 'node:crypto';
import { readFile } from 'node:fs/promises';

/** What an exported file of a rule looks like, by its digest: a quote of a text inside the JSON is escaped, and never matches. */
const EXPORTED_FILE = /"([0-9a-f]{64})"\s*:\s*"([A-Za-z0-9+/=]*)"/g;

const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex');

export class Mimicway {
  #token;
  #reset;

  /**
   * @param {string} [url] The address of the instance.
   * @param {{ token?: string }} [options] An API token, for an instance with authentication.
   */
  constructor(url = 'http://localhost:7342', { token } = {}) {
    this.url = url.replace(/\/+$/, '');
    this.#token = typeof token === 'string' ? token.trim() : '';
    // Said here: the error of the HTTP client would show the token.
    if (token !== undefined && !/^[\x21-\x7e]+$/.test(this.#token)) throw new TypeError('This is not an API token.');
  }

  /**
   * Replaces the services and the groups by those of an exported file, as "Import" does, and starts again.
   * @param {string | URL} file
   */
  async load(file) {
    // Sent as it is written, without the bytes of its files: parsing it would round its longest numbers.
    const files = [];
    const exported = (await readFile(file, 'utf8')).replace(EXPORTED_FILE, (written, digest, base64) => {
      const bytes = Buffer.from(base64, 'base64');
      if (sha256(bytes) !== digest) return written;
      files.push(bytes);
      return `"${digest}":""`;
    });
    for (const bytes of files) await this.#call('POST', '/api/files', bytes, 'application/octet-stream');
    await this.#call('PUT', '/api/config', exported);
    await this.reset();
  }

  /** Puts the services back as before their first call: the calls received, the states, the collections... */
  async reset() {
    this.#reset = JSON.parse(await this.#call('POST', '/api/runtime/reset')).reset;
  }

  /**
   * Fails with an AssertionError that says what was called instead, unless the calls received are those expected; with
   * an Error when the check means nothing, for example because another test has started again since this one did.
   * @param {Calls | object} expected `calls(...)`, or the JSON of POST /api/verify.
   */
  async verify(expected) {
    const check = expected instanceof Calls ? expected.toJSON() : checked(expected);
    const verdict = JSON.parse(
      await this.#call('POST', '/api/verify', JSON.stringify({ reset: this.#reset, ...check })),
    );
    if (verdict.verified !== true) throw new AssertionError({ message: verdict.message });
  }

  async #call(method, path, body, type = 'application/json') {
    const headers = {
      ...(body !== undefined && { 'Content-Type': type }),
      ...(this.#token && { Authorization: `Bearer ${this.#token}` }),
    };
    const answer = await fetch(this.url + path, { method, headers, body });
    const text = await answer.text();
    if (!answer.ok) throw new Error(`${method} ${this.url}${path} answered ${answer.status}: ${text}`);
    return text;
  }
}

/** The JSON of a check, where `undefined` would silently leave a field out. */
function checked(expected) {
  if (typeof expected !== 'object' || expected === null || Array.isArray(expected)) {
    throw new TypeError('A check is made of calls(...), or of the JSON of POST /api/verify.');
  }
  for (const [name, value] of Object.entries(expected)) {
    if (value === undefined) throw new TypeError(`"${name}" is undefined.`);
    if (typeof value === 'object' && value !== null && !Array.isArray(value)) checked(value);
    if (Array.isArray(value)) value.forEach(checked);
  }
  return expected;
}

/** What a variable of a test holds before it is set would make "never called" true: only a text, a number, a boolean. */
function text(what, value) {
  const written = ['string', 'boolean', 'bigint'].includes(typeof value) || Number.isFinite(value);
  if (!written)
    throw new TypeError(`${what} is a text, a number or a boolean, not ${value === null ? null : typeof value}.`);
  return String(value);
}

function number(count) {
  if (!Number.isSafeInteger(count) || count < 0) throw new TypeError(`A number of calls is expected, not ${count}.`);
  return count;
}

/**
 * The calls of this method and path, `{id}` standing for one segment and `*` for all the rest. At least one, unless a
 * number is given.
 * @param {string} method
 * @param {string} path The path as the application calls it, the name of the service included.
 */
export const calls = (method, path) => new Calls({ method: text('A method', method), path: text('A path', path) });

export class Calls {
  #expected;

  constructor(expected) {
    this.#expected = expected;
  }

  /** The value at a JSON pointer of the body, such as `/order/id`; a number is compared by its value, not its writing. */
  withJson(pointer, value) {
    return this.#where({ type: 'JsonPointer', key: pointer }, value);
  }

  /** The text of an element of an XML body, such as `Envelope/Body/id`. */
  withXml(path, value) {
    return this.#where({ type: 'XPath', key: path }, value);
  }

  withFormField(name, value) {
    return this.#where({ type: 'FormField', key: name }, value);
  }

  withHeader(name, value) {
    return this.#where({ type: 'Header', key: name }, value);
  }

  withQuery(name, value) {
    return this.#where({ type: 'QueryParam', key: name }, value);
  }

  times(count) {
    return this.#with({ count: number(count) });
  }

  never() {
    return this.times(0);
  }

  atLeast(count) {
    return this.#with({ at_least: number(count) });
  }

  atMost(count) {
    return this.#with({ at_most: number(count) });
  }

  /** The JSON of POST /api/verify. */
  toJSON() {
    return this.#expected;
  }

  #with(more) {
    return new Calls({ ...this.#expected, ...more });
  }

  #where(source, value) {
    const met = this.#expected.conditions?.all_of ?? [];
    const read = { ...source, key: text('What a condition reads', source.key) };
    const one = {
      source: read,
      operator: { type: 'Eq', value: text(`The value of ${read.key}`, value) },
    };
    return this.#with({ conditions: { all_of: [...met, one] } });
  }
}
