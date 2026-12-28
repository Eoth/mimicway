import { describe, it, expect } from 'vitest';
import { rulePath, ruleSentence } from '../lib/rule-sentence.js';

const condition = (type, key, operator, value) => ({ source: { type, key }, operator: { type: operator, value } });
const rule = (over = {}) => ({
  method: 'GET',
  action: 'mock',
  conditions: { all_of: [], any_of: [] },
  response: { status: 200, body: [{ type: 'Literal', value: '{"a":\n  1}' }] },
  ...over,
});

describe('a rule read as a sentence', () => {
  const [plan, tenant] = [condition('QueryParam', 'plan', 'Eq', 'vip'), condition('Header', 'x-tenant', 'Exists')];
  const kind = condition('JsonPointer', '/kind', 'Contains', 'a');
  for (const [name, over, sentence] of [
    ['no condition', {}, 'When GET /s/u is called, answer 200 with {"a": 1}.'],
    [
      'conditions',
      { conditions: { all_of: [plan, tenant], any_of: [] } },
      'When GET /s/u is called with query parameter "plan" equal to "vip" and header "x-tenant" present, answer 200 with {"a": 1}.',
    ],
    [
      'conditions of which one is enough',
      { conditions: { all_of: [plan], any_of: [tenant, kind] } },
      'When GET /s/u is called with query parameter "plan" equal to "vip" and header "x-tenant" present or JSON field "/kind" containing "a", answer 200 with {"a": 1}.',
    ],
    ['no body', { response: { status: 204, body: [] } }, 'When GET /s/u is called, answer 204 without a body.'],
    ['a relay', { action: 'proxy' }, 'When GET /s/u is called, send the call to the real service.'],
    [
      'a state',
      { state: { only_in: 'start', go_to: 'finished', after: 2 } },
      'When GET /s/u is called, answer 200 with {"a": 1}. Only in the state "start". After 2 answers, the service goes to the state "finished".',
    ],
    [
      'a state it leads to',
      { state: { go_to: 'finished' } },
      'When GET /s/u is called, answer 200 with {"a": 1}. The service then goes to the state "finished".',
    ],
    [
      'a file',
      { response: { status: 200, body: [], file: { sha256: 'ab'.repeat(32), name: 'a.pdf' } } },
      'When GET /s/u is called, answer 200 with the file "a.pdf".',
    ],
    [
      'callbacks',
      {
        response: {
          status: 202,
          body: [],
          callbacks: [
            { method: 'POST', url: '{{body.url}}' },
            { method: 'PUT', url: 'http://api.test/b' },
          ],
        },
      },
      'When GET /s/u is called, answer 202 without a body. Mimicway then calls POST {{body.url}} and PUT http://api.test/b.',
    ],
    [
      'events',
      { response: { status: 200, body: [], events: { events: [{}, {}] } } },
      'When GET /s/u is called, answer 200 with 2 events.',
    ],
    [
      'a long body, with a part drawn when it is sent',
      { response: { status: 200, body: [{ type: 'Uuid' }, { type: 'Template', template: 'x'.repeat(80) }] } },
      `When GET /s/u is called, answer 200 with …${'x'.repeat(59)}….`,
    ],
  ]) {
    it(name, () => expect(ruleSentence(rule(over), '/s/u')).toBe(sentence));
  }

  it('names the path from the root of Mimicway', () => {
    const path = (listen_path, subPath, code = '') => rulePath({ name: 's', listen_path }, code, subPath);
    expect(path('/v1/{n}', null)).toBe('/s/v1/{n}');
    expect(path('/v1/*', '/x')).toBe('/s/v1/x');
    expect(path('', 'x', 'c0d3e')).toBe('/c0d3e/s/x');
    expect(path('', '')).toBe('/s/*');
    expect(path('/v1', '/')).toBe('/s/v1/');
  });
});
