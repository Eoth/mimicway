// @vitest-environment node
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { gunzipSync } from 'node:zlib';
import { build } from 'vite';
import { compressAssets, compressAssetsPlugin } from '../../compress-assets.js';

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

  it('leaves a build that failed its own error', async () => {
    const root = mkdtempSync(path.join(tmpdir(), 'mimicway-build-'));
    writeFileSync(path.join(root, 'index.html'), '<script type="module" src="/main.js"></script>');
    writeFileSync(path.join(root, 'main.js'), 'console.log(1);');
    const refuses = {
      name: 'refuses',
      transform(code, id) {
        if (id.endsWith('main.js')) throw new Error('the real reason');
      },
    };
    const failing = build({ root, configFile: false, logLevel: 'silent', plugins: [refuses, compressAssetsPlugin()] });
    await expect(failing).rejects.toThrow('the real reason');
    await build({ root, configFile: false, logLevel: 'silent', plugins: [compressAssetsPlugin()] });
    expect(readdirSync(path.join(root, 'dist', 'assets')).some((name) => name.endsWith('.js'))).toBe(true);
    rmSync(root, { recursive: true });
  });
});
