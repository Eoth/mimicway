// @vitest-environment node
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { gunzipSync } from 'node:zlib';
import { compressAssets } from '../../compress-assets.js';

describe('the compressed copies of the built assets', () => {
  let dir;
  beforeEach(() => {
    dir = mkdtempSync(path.join(tmpdir(), 'mimicway-assets-'));
    mkdirSync(path.join(dir, 'assets'));
    writeFileSync(path.join(dir, 'index.html'), 'x'.repeat(5000));
    writeFileSync(path.join(dir, 'assets', 'index.js'), "console.log('ui');\n".repeat(200));
    writeFileSync(path.join(dir, 'assets', 'tiny.css'), 'a{}');
  });
  afterEach(() => rmSync(dir, { recursive: true }));

  it('holds the bytes of the file, for a file that gets smaller only', () => {
    compressAssets(dir);
    expect(readdirSync(path.join(dir, 'assets')).sort()).toEqual(['index.js', 'index.js.gz', 'tiny.css']);
    expect(readdirSync(dir).sort()).toEqual(['assets', 'index.html']);
    const copy = readFileSync(path.join(dir, 'assets', 'index.js.gz'));
    expect(gunzipSync(copy).toString()).toBe(readFileSync(path.join(dir, 'assets', 'index.js'), 'utf8'));
  });

  it('is the same on every build', () => {
    compressAssets(dir);
    const first = readFileSync(path.join(dir, 'assets', 'index.js.gz'));
    // No time in the header (bytes 4 to 7), and no file name (flags, byte 3).
    expect([...first.subarray(3, 8)]).toEqual([0, 0, 0, 0, 0]);
    compressAssets(dir);
    expect(readFileSync(path.join(dir, 'assets', 'index.js.gz')).equals(first)).toBe(true);
    expect(readdirSync(path.join(dir, 'assets'))).toHaveLength(3);
  });
});
