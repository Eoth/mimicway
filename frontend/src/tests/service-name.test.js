import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, it, expect } from 'vitest';
import { RESERVED_NAMES, RESERVED_PATH_PREFIXES, NAME_CHARSET, validateServiceName } from '../lib/service-name.js';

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
      expect(validateServiceName(reserved.toUpperCase())).toMatch(/reserved/);
    }
    expect(validateServiceName(' orders-v2_b ')).toBeNull();
    expect(validateServiceName('a/b')).toMatch(/separator/);
    expect(validateServiceName('a.b')).toMatch(/letters, digits/);
    expect(validateServiceName('  ')).toMatch(/required/);
  });
});
