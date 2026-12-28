import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, it, expect } from 'vitest';
import { conditionLabel, sourceLabel } from '../lib/condition-labels.js';

// The names an enum of the server takes in the configuration file, read from its source: a source or an operator added
// there without its words here fails below.
const models = readFileSync(join(__dirname, '../../../src/models/mod.rs'), 'utf8');
function variants(name) {
  const body = models.match(new RegExp(`pub enum ${name} \\{([^}]*)\\}`))[1];
  return [...body.matchAll(/^\s*([A-Z]\w*)/gm)].map((m) => m[1]);
}

const SOURCES = {
  QueryParam: 'Query parameter "k"',
  Header: 'HTTP header "k"',
  PathParam: 'Path parameter "k"',
  JsonPointer: 'JSON field of the body "k"',
  XPath: 'XML element of the body "k"',
  FormField: 'Form field "k"',
  BodyRaw: 'Raw body',
};
const OPERATORS = {
  Eq: ' = "v"',
  Contains: ' contains "v"',
  Regex: ' matches the regular expression v',
  Exists: ' is present',
  InTable: ' is in the table t, column "c"',
};

describe('the words of a condition', () => {
  it('covers every source and operator of the server', () => {
    expect(variants('ConditionSource').sort()).toEqual(Object.keys(SOURCES).sort());
    expect(variants('Operator').sort()).toEqual(Object.keys(OPERATORS).sort());
  });

  for (const [source, field] of Object.entries(SOURCES)) {
    for (const [operator, end] of Object.entries(OPERATORS)) {
      it(`words ${source} with ${operator}`, () => {
        const condition = {
          source: source === 'BodyRaw' ? { type: source } : { type: source, key: 'k' },
          operator: {
            type: operator,
            value: { Exists: undefined, InTable: { table: 't', column: 'c' } }[operator] ?? 'v',
          },
        };
        expect(conditionLabel(condition)).toBe(field + end);
      });
    }
  }

  it('shows no type name', () => {
    for (const type of Object.keys(SOURCES)) expect(sourceLabel(type)).not.toBe(type);
  });
});
