import assert from 'node:assert/strict';
import { test } from 'node:test';
import { faults, isKnown, typographyFault, wordsOf } from './check-french-spelling.mjs';

const dictionary = new Set(['la', 'règle', 'est', 'créée', 'glisser', 'déposer', 'erreur']);

test('a word without its accents is refused, the right one is not', () => {
  assert.deepEqual(faults({ a: 'La règle est créée' }, dictionary), []);
  const found = faults({ a: 'La regle est créée' }, dictionary);
  assert.equal(found.length, 1);
  assert.match(found[0], /"regle" is in no dictionary/);
});

test('a compound is known by its parts, and only by all of them', () => {
  assert.ok(isKnown('glisser-déposer', dictionary));
  assert.ok(!isKnown('glisser-deposer', dictionary));
});

test('code is left out, the words around it are not', () => {
  const words = (message) => wordsOf(message).join(' ');
  assert.equal(words('Écrit {{script.champ}} et {0} dans /orders/{id} ou http://host:1/x'), 'Écrit et dans ou');
  assert.equal(words('PROXY_ALLOWED_TARGETS et is_mocked=false, <tag>, regex::bytes, date_past(jours)'), 'et');
  assert.equal(words('{\n  "nom": "exemple"\n}'), '');
  assert.equal(words("l'erreur de l’appel"), 'erreur de appel');
});

test('the typography of French is held', () => {
  const nbsp = '\u00a0';
  assert.equal(typographyFault(`Erreur${nbsp}: «${nbsp}{0}${nbsp}»${nbsp}!`), null);
  assert.match(typographyFault('Erreur : {0}'), /before a punctuation mark/);
  assert.match(typographyFault(`« {0}${nbsp}»`), /after «/);
  assert.match(typographyFault(`«${nbsp}{0} »`), /before a punctuation mark/);
  assert.match(typographyFault('Service "{0}" créé'), /straight quotes/);
  assert.equal(typographyFault('date("fr") et a:b'), null);
});
