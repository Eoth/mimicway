import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, it, expect } from 'vitest';
import { RESERVED_NAMES, NAME_CHARSET, validateServiceName } from '../lib/service-name.js';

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
