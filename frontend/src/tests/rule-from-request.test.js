import { describe, it, expect } from 'vitest';
import { ruleFromRequest } from '../lib/rule-from-request.js';

const log = (path, method = 'GET') => ({ method, path: `/svc${path}`, captured: { remaining_path: path } });

describe('ruleFromRequest', () => {
  it('takes the method and the path of the request, after its service', () => {
    expect(ruleFromRequest(log('/orders/7', 'POST'), [])).toEqual({
      name: 'POST /orders/7',
      method: 'POST',
      sub_path: '/orders/7',
    });
  });

  it('takes a name that no rule of the service has, whatever its case', () => {
    expect(ruleFromRequest(log('/a'), ['get /a', 'GET /a (2)']).name).toBe('GET /a (3)');
  });

  it('takes the root of the service alone when nothing follows it', () => {
    for (const path of ['', '/']) {
      expect(ruleFromRequest(log(path), [])).toEqual({ name: 'GET /', method: 'GET', sub_path: '/' });
    }
  });

  it('encodes what the matcher would read as a parameter, a wildcard or nothing', () => {
    const written = (path) => ruleFromRequest(log(path), []).sub_path;
    expect(written('/:id/{id}/*')).toBe('/%3Aid/%7Bid%7D/%2A');
    expect(written('/a:b/{open/close}/a*/é')).toBe('/a:b/{open/close}/a*/é');
    expect(written('/a b/c ')).toBe('/a b/c%20');
  });

  it('cuts a long name between two characters', () => {
    expect(ruleFromRequest(log(`/${'a'.repeat(500)}`), []).name).toHaveLength(100);
    const { name } = ruleFromRequest(log(`/${'a'.repeat(94)}🚀🚀`), []);
    expect(name.endsWith('a🚀')).toBe(true);
    expect([...name]).toHaveLength(100);
  });
});
