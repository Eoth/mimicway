import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, it, expect } from 'vitest';
import { textOf } from '../lib/i18n.svelte.js';
import {
  RESERVED_NAMES,
  RESERVED_PATH_PREFIXES,
  NAME_CHARSET,
  validateServiceName,
  isInternalGroupCode,
} from '../lib/service-name.js';

// The server is the judge of a service name (src/server/validation.rs): the browser's checks, which spare a round trip
// and say the reason next to the field, must refuse what it refuses. The reserved names and the allowed characters are
// read from its source, so that changing one side without the other turns this test red.
const rust = readFileSync(join(__dirname, '../../../src/server/validation.rs'), 'utf8');

function rustList(name) {
  const body = rust.match(new RegExp(`const ${name}: &\\[&str\\] = &\\[([^\\]]*)\\]`))[1];
  return [...body.matchAll(/"([^"]*)"/g)].map((m) => m[1]);
}

describe('the name of a service', () => {
  it('has the reserved names of the server', () => {
    expect([...RESERVED_NAMES].sort()).toEqual(rustList('RESERVED_NAMES').sort());
  });

  it('has the starts of the routes of the server', () => {
    expect([...RESERVED_PATH_PREFIXES].sort()).toEqual(rustList('RESERVED_PATH_PREFIXES').sort());
  });

  it('refuses a name exactly when its address starts like a route of the server, in any case', () => {
    // The server refuses a service whose address `/{name}/` starts with one of its routes (is_internal_route), read
    // here from its list. Each start that a name can spell is tried alone and with what may follow it in a name.
    const prefixes = rustList('RESERVED_PATH_PREFIXES');
    const takenByRoute = (name) => prefixes.some((p) => `/${name}/`.toLowerCase().startsWith(p));
    const names = prefixes
      .map((p) => p.slice(1).replace(/\/$/, ''))
      .filter((start) => NAME_CHARSET.test(start))
      .flatMap((start) => [start, `${start}Orders`, `${start.toUpperCase()}-2`, `${start}_x`, `my-${start}`]);
    expect(names.filter(takenByRoute).length).toBeGreaterThan(0);
    for (const name of names) {
      const refused = validateServiceName(name) !== null;
      const expected = takenByRoute(name) || rustList('RESERVED_NAMES').includes(name.toLowerCase());
      expect(refused, name).toBe(expected);
    }
  });

  it('has the allowed characters of the server', () => {
    const pattern = rust.match(/NAME_CHARSET_RE[\s\S]*?Regex::new\(r"([^"]+)"\)/)[1];
    expect(NAME_CHARSET.source).toBe(pattern);
  });

  it('refuses each reserved name in any case, and accepts a plain name', () => {
    for (const reserved of rustList('RESERVED_NAMES')) {
      expect(textOf(validateServiceName(reserved.toUpperCase()))).toMatch(/reserved/);
    }
    expect(validateServiceName(' orders-v2_b ')).toBeNull();
    expect(textOf(validateServiceName('a/b'))).toMatch(/separator/);
    expect(textOf(validateServiceName('a.b'))).toMatch(/letters, digits/);
    expect(textOf(validateServiceName('  '))).toMatch(/required/);
  });
});

describe('the URL code of a group', () => {
  it('is unreachable exactly when its address starts like a route of the server, in any case', () => {
    // The server refuses such a code (is_internal_group_code: is_internal_route of `/{code}/`), and the page of the
    // groups warns about one saved before. A code is 5 letters or digits: every start a code can spell is tried, with
    // each case and what may follow it.
    const prefixes = rustList('RESERVED_PATH_PREFIXES');
    const takenByRoute = (code) => prefixes.some((p) => `/${code}/`.toLowerCase().startsWith(p));
    const codes = prefixes
      .map((p) => p.slice(1).replace(/\/$/, ''))
      .filter((start) => /^[a-z0-9]{1,5}$/i.test(start))
      .flatMap((start) => [start.padEnd(5, 'z'), start.toUpperCase().padEnd(5, '0'), `z${start}`.padEnd(5, 'z')]);
    codes.push('tmaaa', 'ab3f9', 'k2m81');
    expect(codes.filter(takenByRoute).length).toBeGreaterThan(0);
    expect(codes.filter((code) => !takenByRoute(code)).length).toBeGreaterThan(0);
    for (const code of codes) {
      expect(isInternalGroupCode(code), code).toBe(takenByRoute(code));
    }
  });
});
