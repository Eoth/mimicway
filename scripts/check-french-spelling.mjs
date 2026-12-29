#!/usr/bin/env node
// Fails when a French message of the interface, of the server or of the site holds a word no French dictionary knows, or breaks the
// typography of French: the space before ":", ";", "!", "?" and inside « » does not break, and a value is quoted with
// « », not with straight quotes.
//
// The dictionary is the word list of the Debian and Ubuntu package `wfrench`; the words of the product and of its
// formats that it does not hold (TCP, backend, mocké) are in scripts/french-terms.txt, one per line.
//
// What it cannot see: a word that exists but is the wrong one ("supprime" for "supprimé"), and code. A piece of a
// message that is code (a placeholder, an expression, a path, a name with an underscore, a message of several lines,
// which is an example to paste) is skipped.
// Usage: node scripts/check-french-spelling.mjs [repository root] (defaults to this script's repository).
import { existsSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

export const CATALOGUES = ['src/locales/fr.json', 'frontend/src/locales/fr.json', 'site/languages/fr.json'];
export const DICTIONARY = '/usr/share/dict/french';

const CODE = [
  /\{\{.*?\}\}/g, // an expression of a template
  /\{[^{}]*\}/g, // a placeholder, a parameter of a path
  /<code>.*?<\/code>/g, // code in a sentence of the site
  /<\/?[\w-]+(?: [^<>]*)?>/g, // an XML or HTML tag, with its attributes
  /"[^"]*"/g, // a literal of a script: French prose quotes with « »
  /[a-z]+:\/\/\S+/g, // an address
  /(?<![\p{L}])\/\S+/gu, // a path
  /\S*\w(?:[._=&]|::)\w\S*/g, // a dotted or underscored name, key=value
  /\b\w+\([^)]*\)/g, // a call
];

/** The words of a message, its code left out; `l'` and its like are cut from the word they precede. */
export function wordsOf(message) {
  if (message.includes('\n')) return [];
  const prose = CODE.reduce((text, code) => text.replace(code, ' '), message.replaceAll('’', "'"));
  return (prose.match(/\p{L}[\p{L}-]*/gu) ?? []).map((word) => word.replace(/-+$/, '')).filter((w) => w.length > 1);
}

/** Whether a word is known: as written, in lower case (a capital opens a sentence), or by the parts of a compound. */
export function isKnown(word, dictionary) {
  const known = (w) => w.length < 2 || dictionary.has(w) || dictionary.has(w.toLowerCase());
  return known(word) || (word.includes('-') && word.split('-').every(known));
}

/** What a message breaks of French typography, or null. */
export function typographyFault(message) {
  if (message.includes('\n')) return null;
  if (/ [:;!?»](?=\s|$|[.,)])/.test(message))
    return 'an ordinary space before a punctuation mark that wants a non-breaking one';
  if (/« /.test(message)) return 'an ordinary space after «';
  if (/(["'])\{\d+\}\1/.test(message)) return 'a value between straight quotes instead of « »';
  return null;
}

/** Every fault of a catalogue, one line each. */
export function faults(catalogue, dictionary) {
  return Object.entries(catalogue).flatMap(([english, french]) => {
    const unknown = wordsOf(french).filter((word) => !isKnown(word, dictionary));
    const typography = typographyFault(french);
    return [
      ...unknown.map((word) => `"${word}" is in no dictionary: ${french}`),
      ...(typography ? [`${typography}: ${french}`] : []),
    ].map((fault) => `${fault}  (${english.slice(0, 60)})`);
  });
}

export const wordList = (text) =>
  text
    .split('\n')
    .map((line) => line.trim())
    .filter((line) => line && !line.startsWith('#'));

function main(root) {
  if (!existsSync(DICTIONARY)) {
    console.error(`No French dictionary at ${DICTIONARY}: install it with "sudo apt-get install wfrench".`);
    return 2;
  }
  const terms = wordList(readFileSync(path.join(root, 'scripts/french-terms.txt'), 'utf8'));
  const dictionary = new Set([...wordList(readFileSync(DICTIONARY, 'utf8')), ...terms]);
  const catalogues = CATALOGUES.map((file) => [file, JSON.parse(readFileSync(path.join(root, file), 'utf8'))]);
  const found = catalogues.flatMap(([file, catalogue]) => faults(catalogue, dictionary).map((f) => `${file}: ${f}`));
  // A term nothing uses any more would hide a typo one day.
  const used = new Set(
    catalogues
      .flatMap(([, c]) => Object.values(c).flatMap(wordsOf))
      .flatMap((w) => [w, w.toLowerCase(), ...w.split('-')]),
  );
  for (const term of terms) if (!used.has(term)) found.push(`scripts/french-terms.txt: no message uses "${term}"`);
  if (found.length === 0) {
    console.log(
      `The French of ${catalogues.map(([file, c]) => `${file} (${Object.keys(c).length} messages)`).join(' and ')} is spelled right.`,
    );
    return 0;
  }
  for (const line of found) console.error(line);
  console.error(
    `\n${found.length} fault(s). A term of the product that no dictionary holds goes in scripts/french-terms.txt.`,
  );
  return 1;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  process.exit(main(path.resolve(process.argv[2] ?? path.join(path.dirname(fileURLToPath(import.meta.url)), '..'))));
}
