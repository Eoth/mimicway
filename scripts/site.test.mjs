// Tests of the site (site/build.mjs): every language builds a page that holds all its sentences, every link and image
// of a page leads somewhere, a language with a gap is refused by the name of its sentence, and each choice of the
// demonstration shows one state, and the page speaks to someone who is no developer. That Mimicway gives these answers is checked by
// site/record.mjs --check, on a real one. Run with: node --test scripts/*.test.mjs
import assert from 'node:assert/strict';
import { existsSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { after, test } from 'node:test';
import { fileURLToPath } from 'node:url';

import { buildSite, gaps, readLanguages, tokensCss } from '../site/build.mjs';
import { STATES } from '../site/demo.mjs';

const ROOT = path.join(path.dirname(fileURLToPath(import.meta.url)), '..');
const out = mkdtempSync(path.join(tmpdir(), 'mimicway-site-test-'));
after(() => rmSync(out, { recursive: true, force: true }));
const codes = buildSite(out, '9.8.7');
const pages = codes.map((code) => {
  const folder = path.join(out, code === 'en' ? '' : code);
  return { code, folder, html: readFileSync(path.join(folder, 'index.html'), 'utf8') };
});

test('the site has a page per language, with nothing left to fill', () => {
  assert.equal(codes[0], 'en');
  assert.ok(codes.includes('fr'));
  for (const { code, html } of pages) {
    assert.match(html, new RegExp(`<html lang="${code}">`));
    // The examples of code hold templates of their own.
    const prose = html.replace(/<pre[\s\S]*?<\/pre>/g, '');
    assert.doesNotMatch(prose, /\{\{|<!--|undefined|\{\w+\}/);
  }
});

test('every link and image of a page leads somewhere', () => {
  const repository = 'https://github.com/Eoth/mimicway';
  let checked = 0;
  for (const { code, folder, html } of pages) {
    for (const [, target] of html.matchAll(/\s(?:href|src)="([^"]+)"/g)) {
      const guide = target.match(/^https:\/\/github\.com\/Eoth\/mimicway\/blob\/main\/([^#]+)/);
      if (guide) assert.ok(existsSync(path.join(ROOT, guide[1])), `${code}: ${target}`);
      else if (target.startsWith('#')) assert.ok(html.includes(`id="${target.slice(1)}"`), `${code}: ${target}`);
      else if (!/^https?:/.test(target)) assert.ok(existsSync(path.join(folder, target)), `${code}: ${target}`);
      else
        assert.ok(
          /^(http:\/\/localhost:7342$|https:\/\/eoth\.github\.io\/mimicway\/)/.test(target) ||
            target.startsWith(repository),
          target,
        );
      checked += 1;
    }
  }
  assert.ok(checked > 60, `${checked} links read`);
});

test('the download links name the files the release workflow makes', () => {
  const release = readFileSync(path.join(ROOT, '.github/workflows/release.yml'), 'utf8');
  const files = [
    ...pages[0].html.matchAll(/releases\/download\/v9\.8\.7\/mimicway-9\.8\.7-([\w-]+)\.(?:zip|tar\.gz)"/g),
  ];
  assert.equal(files.length, 5);
  for (const [, platform] of files) assert.ok(release.includes(platform), platform);
});

test('each choice shows one state, drawn from what Mimicway answered in it', () => {
  const recorded = JSON.parse(readFileSync(path.join(ROOT, 'site/recorded.json'), 'utf8'));
  const css = readFileSync(path.join(out, 'choices.css'), 'utf8');
  assert.deepEqual(
    Object.keys(recorded),
    STATES.map(({ id }) => id),
  );
  assert.equal(css.match(/:checked/g).length, STATES.length);
  for (const { id, mocked } of STATES) {
    assert.ok(css.includes(`.demo:has(#state-${id}:checked) [data-state='${id}']`), id);
    assert.equal(recorded[id].mode, mocked ? 'mock' : 'proxy');
    for (const { html } of pages) {
      assert.equal(html.split(`class="state ${mocked ? 'mock' : 'real'}" data-state="${id}"`).length, 2, id);
      assert.equal(html.split(`class="exchange" data-state="${id}"`).length, 2, id);
      assert.ok(html.includes(`HTTP ${recorded[id].status}\n`), id);
    }
  }
});

test('outside what is folded for developers, a page holds no word of the trade', () => {
  const trade =
    /\b(API|HTTP|JSON|XML|SOAP|mock\w*|proxy|stub|endpoint|backend|request|requête|(?<!se )règle|rule)s?\b/i;
  for (const { code, html } of pages) {
    const body = html.slice(html.indexOf('<body'));
    const open = body.replace(/<details[\s\S]*?<\/details>/g, ' ').replace(/<[^>]+>|https?:\/\/\S+/g, ' ');
    assert.doesNotMatch(open, trade, code);
  }
});

test('a language with a gap is refused by the name of its sentence', () => {
  const model = readLanguages().get('en');
  assert.deepEqual(gaps(model, model), []);
  assert.deepEqual(gaps({ ...model, copy: '' }, model), ['"copy" is missing']);
  assert.deepEqual(gaps({ ...model, copi: 'x' }, model), ['"copi" is no sentence of the site']);
  assert.match(gaps({ ...model, 'trust.text': 'x' }, model)[0], /"trust\.text" must hold .*\{security\}/);
});

test('the dark theme follows the system, with every color of the interface', () => {
  const css = readFileSync(path.join(ROOT, 'frontend/src/tokens.css'), 'utf8');
  const dark = tokensCss(css).split('@media (prefers-color-scheme: dark)')[1];
  assert.equal(
    dark.match(/--color-[\w-]+:/g).length,
    css.split("[data-theme='dark'] {")[1].match(/--color-[\w-]+:/g).length,
  );
  assert.throws(() => tokensCss(':root {}'), /has no/);
});
