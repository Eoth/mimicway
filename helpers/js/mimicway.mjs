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
import { AssertionError } from 'node:assert';
import { readFile } from 'node:fs/promises';

/** An exported file of a rule, by its digest: a quote of a text inside the JSON is escaped, and never matches. */
const EXPORTED_FILE = /"([0-9a-f]{64})"\s*:\s*"([A-Za-z0-9+/=]*)"/g;

export class Mimicway {
  #token;

  /**
   * @param {string} [url] The address of the instance.
   * @param {{ token?: string }} [options] An API token, for an instance with authentication.
   */
  constructor(url = 'http://localhost:7342', { token } = {}) {
    this.url = url.replace(/\/+$/, '');
    this.#token = token;
  }

  /**
   * Replaces the services and the groups by those of an exported file, as "Import" does, and starts again.
   * @param {string | URL} file
   */
  async load(file) {
    // Sent as it is written: parsing it would round its longest numbers.
    const exported = await readFile(file, 'utf8');
    for (const [, , base64] of exported.matchAll(EXPORTED_FILE)) {
      await this.#call('POST', '/api/files', Buffer.from(base64, 'base64'), 'application/octet-stream');
    }
    await this.#call('PUT', '/api/config', exported);
    await this.reset();
  }

  /** Puts the services back as before their first call: the calls received, the states, the collections... */
  async reset() {
    await this.#call('POST', '/api/runtime/reset');
  }

  /**
   * Fails with an AssertionError that says what was called instead, unless the calls received are those expected.
   * @param {Calls | object} expected `calls(...)`, or the JSON of POST /api/verify.
   */
  async verify(expected) {
    const verdict = JSON.parse(await this.#call('POST', '/api/verify', JSON.stringify(expected)));
    if (!verdict.verified) throw new AssertionError({ message: verdict.message });
  }

  async #call(method, path, body, type = 'application/json') {
    const headers = {
      ...(body && { 'Content-Type': type }),
      ...(this.#token && { Authorization: `Bearer ${this.#token}` }),
    };
    const answer = await fetch(this.url + path, { method, headers, body });
    const text = await answer.text();
    if (!answer.ok) throw new Error(`${method} ${this.url}${path} answered ${answer.status}: ${text}`);
    return text;
  }
}

/**
 * The calls of this method and path, `{id}` standing for one segment and `*` for all the rest. At least one, unless a
 * number is given.
 * @param {string} method
 * @param {string} path The path as the application calls it, the name of the service included.
 */
export const calls = (method, path) => new Calls({ method, path });

export class Calls {
  #expected;

  constructor(expected) {
    this.#expected = expected;
  }

  /** The value at a JSON pointer of the body, such as `/order/id`. */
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
    return this.#with({ count });
  }

  never() {
    return this.times(0);
  }

  atLeast(count) {
    return this.#with({ at_least: count });
  }

  atMost(count) {
    return this.#with({ at_most: count });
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
    const one = { source, operator: { type: 'Eq', value: String(value) } };
    return this.#with({ conditions: { all_of: [...met, one] } });
  }
}
