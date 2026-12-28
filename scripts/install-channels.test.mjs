// Tests of install-channels.mjs: each package manager gets the archives of the release with their own checksums.
// Run with: node --test scripts/*.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { channels, readSums } from './install-channels.mjs';

const TARGETS = {
  'aarch64-apple-darwin': 'a',
  'x86_64-apple-darwin': 'b',
  'aarch64-unknown-linux-musl': 'c',
  'x86_64-unknown-linux-musl': 'd',
  'x86_64-pc-windows-msvc': 'e',
};
const name = (target) => `mimicway-1.2.3-${target}.${target.includes('windows') ? 'zip' : 'tar.gz'}`;
const listing = Object.entries(TARGETS)
  .map(([target, digit]) => `${digit.repeat(64)}  ${name(target)}\n`)
  .join('');
const url = (target) => `https://github.com/Eoth/mimicway/releases/download/v1.2.3/${name(target)}`;

test('the formula has the archive of each system and processor, each with its checksum', () => {
  const formula = channels('1.2.3', readSums(listing))['homebrew/Formula/mimicway.rb'];
  const sources = [...formula.matchAll(/on_(macos|linux|arm|intel) do|url "(.+)"|sha256 "(.+)"/g)];
  let system, processor, address;
  const found = {};
  for (const [, block, link, sum] of sources) {
    if (block === 'macos' || block === 'linux') system = block;
    else if (block) processor = block;
    else if (link) address = link;
    else found[`${system} ${processor}`] = [address, sum[0]];
  }
  assert.deepEqual(found, {
    'macos arm': [url('aarch64-apple-darwin'), 'a'],
    'macos intel': [url('x86_64-apple-darwin'), 'b'],
    'linux arm': [url('aarch64-unknown-linux-musl'), 'c'],
    'linux intel': [url('x86_64-unknown-linux-musl'), 'd'],
  });
});

test('Scoop and winget have the Windows archive, and the folder the binary is in', () => {
  const files = channels('1.2.3', readSums(listing));
  const windows = JSON.parse(files['scoop/bucket/mimicway.json']).architecture['64bit'];
  assert.deepEqual(windows, {
    url: url('x86_64-pc-windows-msvc'),
    hash: 'e'.repeat(64),
    extract_dir: 'mimicway-1.2.3-x86_64-pc-windows-msvc',
  });
  const installer = files['winget/manifests/e/Eoth/Mimicway/1.2.3/Eoth.Mimicway.installer.yaml'];
  assert.match(installer, new RegExp(`InstallerUrl: ${url('x86_64-pc-windows-msvc')}\n`));
  assert.match(installer, new RegExp(`InstallerSha256: ${'E'.repeat(64)}\n`));
  assert.match(installer, /RelativeFilePath: mimicway-1\.2\.3-x86_64-pc-windows-msvc\\mimicway\.exe\n/);
});

test('an archive without a checksum, or a listing that is none, writes nothing', () => {
  const sums = readSums(listing);
  sums.delete(name('x86_64-apple-darwin'));
  assert.throws(() => channels('1.2.3', sums), /the checksums have no mimicway-1\.2\.3-x86_64-apple-darwin\.tar\.gz/);
  assert.throws(() => readSums('<html>Not found</html>\n'), /not a line of sha256sum/);
  assert.throws(() => channels('1.2.3"; system("x', readSums(listing)), /not a version/);
});
