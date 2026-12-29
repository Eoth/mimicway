#!/usr/bin/env node
// Builds the site into site/dist, one page per file of languages/: English at the root, every other language in the
// folder of its name. It needs nothing but Node.
//
//   node site/build.mjs                 # then: python3 -m http.server --directory site/dist
//   MIMICWAY_VERSION=0.6.0 node ...     the version its download links name (default: that of Cargo.toml)
import { copyFileSync, cpSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { STATES, command } from './demo.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.join(here, '..');
const ADDRESS = 'https://eoth.github.io/mimicway/';
const REPOSITORY = 'https://github.com/Eoth/mimicway';
const FIRST = 'en';
const SHOWN_FIRST = 'storm';
const DOWNLOADS = [
  ['Windows', 'x86_64-pc-windows-msvc.zip'],
  ['Mac', 'aarch64-apple-darwin.tar.gz'],
  ['Linux', 'x86_64-unknown-linux-musl.tar.gz'],
];
// Folded, for whoever knows the chip of the computer; their names are sentences of the languages.
const OTHER_DOWNLOADS = [
  ['install.intel', 'x86_64-apple-darwin.tar.gz'],
  ['install.arm', 'aarch64-unknown-linux-musl.tar.gz'],
];

const read = (...file) => readFileSync(path.join(...file), 'utf8');
const escape = (text) =>
  text.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;').replaceAll('"', '&quot;');
const holes = (text) => (text.match(/\{\w+\}|<\/?\w+/g) ?? []).sort().join(' ');

/** What a language lacks or has too much of, compared with the first one: sentences, places to fill, tags. */
export function gaps(words, model) {
  return [
    ...Object.keys(model)
      .filter((key) => !words[key])
      .map((key) => `"${key}" is missing`),
    ...Object.keys(words)
      .filter((key) => !(key in model))
      .map((key) => `"${key}" is no sentence of the site`),
    ...Object.keys(model)
      .filter((key) => words[key] && holes(words[key]) !== holes(model[key]))
      .map((key) => `"${key}" must hold ${holes(model[key]) || 'no tag and no {place}'}`),
  ];
}

/** The languages by code, that of the root first. Refuses one with gaps. */
export function readLanguages(directory = path.join(here, 'languages')) {
  const model = JSON.parse(read(directory, `${FIRST}.json`));
  const codes = readdirSync(directory).map((file) => path.basename(file, '.json'));
  codes.sort((a, b) => Number(b === FIRST) - Number(a === FIRST) || a.localeCompare(b, 'en'));
  return new Map(
    codes.map((code) => {
      const words = JSON.parse(read(directory, `${code}.json`));
      const found = gaps(words, model);
      if (found.length > 0) throw new Error(`site/languages/${code}.json:\n  ${found.join('\n  ')}`);
      return [code, words];
    }),
  );
}

const choice = ({ id }, words, chosen) =>
  `<label><input type="radio" name="state" id="state-${id}"${chosen ? ' checked' : ''} />` +
  `<span>${escape(words[`state.${id}`])}</span></label>`;

const drawing = (id, name = id) => `<svg class="${name}" aria-hidden="true"><use href="#${id}" /></svg>`;

/** The screen of the weather application, drawn from what it received. */
function screen({ status, body }, words) {
  const { city, temperature, sky } = body;
  const shown =
    status === 200
      ? `<b>${escape(city)}</b>${drawing(sky, 'sky')}<strong>${`${temperature}`.replace('-', '−')}°</strong><span>${escape(words[`app.${sky}`])}</span>`
      : `${drawing('down', 'sky')}<b>${escape(words['app.down'])}</b><span>${escape(words['app.retry'])}</span>`;
  return `<div class="screenful ${status === 200 ? sky : 'down'}">${shown}</div>`;
}

/** Every state of the demonstration, all in the page: the choice shows one of them, by the rules of choices.css. */
function state({ id }, answer, words) {
  const real = answer.mode === 'proxy';
  const said = (name) => `<span>${escape(words[`${id}.${name}`])}</span>`;
  return `
            <div class="state ${real ? 'real' : 'mock'}" data-state="${id}">
              <div class="scene">
                <div class="app"><h3>${escape(words['node.app'])}</h3>${screen(answer, words)}</div>
                ${drawing(real ? 'twig' : 'stick', real ? 'link real' : 'link mock')}
                <div class="mimicway"><h3>Mimicway</h3>${said('mimicway')}</div>
                ${drawing('twig', real ? 'link real' : 'link real unused')}
                <div class="service${real ? '' : ' unused'}"><h3>${escape(words['node.service'])}</h3>${said('service')}</div>
              </div>
              <p>${escape(words[`${id}.said`])}</p>
            </div>`;
}

const exchange = (given, { status, body }, words) =>
  `<div class="exchange" data-state="${given.id}"><div class="code"><h3>${escape(words['dev.ask'])}</h3>` +
  `<pre tabindex="0"><code>${escape(command(given))}</code></pre>` +
  `<button type="button" class="copy" hidden>${escape(words.copy)}</button></div>` +
  `<div><h3>${escape(words['dev.receive'])}</h3>` +
  `<pre tabindex="0"><code>HTTP ${status}\n${escape(JSON.stringify(body, null, 2))}</code></pre></div></div>`;

/** What Mimicway does, in the order of the languages' `all.<page of the guide>`. */
const features = (words, guide) =>
  Object.keys(words)
    .filter((key) => key.startsWith('all.') && key !== 'all.title')
    .map((key) => `<li><a href="${guide}${key.slice(4)}.md">${escape(words[key])}</a></li>`)
    .join('');

/** The tokens of the interface, their dark theme following the reader's system instead of a button. */
export function tokensCss(css) {
  const dark = css.match(/\[data-theme='dark'\] \{\n([\s\S]*?)\n\}/);
  if (!dark) throw new Error("frontend/src/tokens.css has no [data-theme='dark'] block");
  return `${css}\n@media (prefers-color-scheme: dark) {\n  :root {\n${dark[1]}\n  }\n}\n`;
}

const folder = (code) => (code === FIRST ? '' : `${code}/`);

/** Fills the page with the words of a language; refuses a name of index.html that the language does not hold. */
export function page(code, languages, recorded, version) {
  const words = languages.get(code);
  const up = code === FIRST ? '' : '../';
  // The guide exists in the languages of docs/; the others read the English one.
  const guided = existsSync(path.join(root, 'docs', code, 'index.md')) ? code : FIRST;
  const guide = `${REPOSITORY}/blob/main/docs/${guided}/`;
  const places = {
    security: `${guide}security-review.md`,
    verify: `${REPOSITORY}/blob/main/SECURITY.md#verifying-a-release`,
  };
  const given = { language: code, address: ADDRESS + folder(code), root: up, guide, repository: REPOSITORY };
  const links = [...languages].map(([other, { name }]) => {
    const current = other === code ? ' aria-current="true"' : '';
    return `<a href="${up}${folder(other) || './'}" lang="${other}" hreflang="${other}"${current}>${escape(name)}</a>`;
  });
  const download = ([label, file]) =>
    `<li><a href="${REPOSITORY}/releases/download/v${version}/mimicway-${version}-${file}">${escape(label)}</a></li>`;
  const parts = {
    choices: STATES.map((one) => choice(one, words, one.id === SHOWN_FIRST)).join(''),
    states: STATES.map((one) => state(one, recorded[one.id], words)).join(''),
    exchanges: STATES.map((one) => exchange(one, recorded[one.id], words)).join(''),
    features: features(words, guide),
    languages: links.join(''),
    alternates: [...languages.keys()]
      .map((other) => `<link rel="alternate" hreflang="${other}" href="${ADDRESS}${folder(other)}" />`)
      .join('\n    '),
    downloads: DOWNLOADS.map(download).join(''),
    others: OTHER_DOWNLOADS.map(([key, file]) => download([words[key], file])).join(''),
  };
  return read(here, 'index.html')
    .replace(/\{\{([\w.-]+)\}\}/g, (_, name) => {
      const text = given[name] ?? words[name];
      if (text === undefined) throw new Error(`${code}: index.html asks for ${name}, which the language lacks`);
      // A sentence may hold the few tags of the first language, which `gaps` compares: links, <code>, <strong>.
      return text.replace(/\{(\w+)\}/g, (_, place) => places[place]);
    })
    .replace(/<!-- (\w+) -->/g, (_, name) => parts[name]);
}

export function buildSite(out, version = process.env.MIMICWAY_VERSION || cargoVersion()) {
  rmSync(out, { recursive: true, force: true });
  const languages = readLanguages();
  const recorded = JSON.parse(read(here, 'recorded.json'));
  for (const code of languages.keys()) {
    const to = path.join(out, folder(code));
    mkdirSync(to, { recursive: true });
    writeFileSync(path.join(to, 'index.html'), page(code, languages, recorded, version));
    const shot = path.join(root, 'docs', code, 'screenshots/home-service-list.png');
    copyFileSync(existsSync(shot) ? shot : shot.replace(`/${code}/`, `/${FIRST}/`), path.join(to, 'services.png'));
    copyFileSync(path.join(here, 'weather.json'), path.join(to, 'weather.json'));
  }
  writeFileSync(path.join(out, 'tokens.css'), tokensCss(read(root, 'frontend/src/tokens.css')));
  for (const file of ['theme.css', 'choices.css', 'copy.js']) copyFileSync(path.join(here, file), path.join(out, file));
  copyFileSync(path.join(root, 'frontend/public/favicon.svg'), path.join(out, 'favicon.svg'));
  cpSync(path.join(here, 'service'), path.join(out, 'service'), { recursive: true });
  return [...languages.keys()];
}

const cargoVersion = () => read(root, 'Cargo.toml').match(/^version = "([^"]+)"/m)[1];

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const out = path.join(here, 'dist');
  try {
    console.log(`The site is in ${out}, in ${buildSite(out).join(', ')}.`);
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
