import { describe, it, expect, vi } from 'vitest';
import { render, fireEvent, waitFor } from '@testing-library/svelte';
import * as fc from 'fast-check';
import ServiceForm from '../lib/components/ServiceForm.svelte';
import { fromFields, toFields } from '../lib/collections.js';
import { parseExact } from '../lib/exact-json.js';
import ServiceCollections from '../lib/components/ServiceCollections.svelte';
import { getCollections } from '../lib/api.js';
import { seeded } from './helpers/fast-check-seed.js';

vi.mock('../lib/api.js');

describe('the fields of the collections', () => {
  const item = fc.dictionary(fc.string(), fc.jsonValue({ maxDepth: 2 }), { maxKeys: 5 });
  const collection = fc.record({
    path: fc.constantFrom('/orders/{id}', '/{n}'),
    table: fc.constantFrom(undefined, 'customers'),
    items: fc.array(item, { maxLength: 5 }),
  });

  it('give back the collections they were filled from', async () => {
    await fc.assert(
      fc.property(fc.array(collection), (collections) => {
        const kept = collections.map(({ path, table, items }) => ({
          path,
          table,
          items: items.length ? items : undefined,
        }));
        // As the server sends them.
        const sent = JSON.parse(JSON.stringify(kept));
        expect(JSON.stringify(fromFields(toFields(sent)))).toBe(JSON.stringify({ collections: sent }));
      }),
      seeded(3101, { numRuns: 300 }),
    );
    expect(toFields(undefined)).toEqual([]);
  });

  // Every whole number the server keeps as such, on both sides of what JavaScript holds.
  it('keep the whole numbers past 2^53', async () => {
    const near = (n) => fc.bigInt(n - 9n, n + 9n);
    const number = fc.oneof(
      fc.bigInt(-(2n ** 63n), 2n ** 64n - 1n),
      ...[0n, 2n ** 53n, -(2n ** 53n), 10n ** 15n, 10n ** 16n, 2n ** 64n - 10n].map(near),
    );
    await fc.assert(
      fc.property(fc.array(number, { minLength: 1 }), (numbers) => {
        const list = `[${numbers.map((n) => `{"id":${n},"in":[${n},{"n":${n}}],"text":"${n}"}`).join(',')}]`;
        const sent = `[{"path":"/o/{id}","items":${list}}]`;
        const read = fromFields(toFields(parseExact(sent)));
        // As a page that saves a rule sends the service back.
        expect(JSON.stringify({ ...read })).toBe(`{"collections":${sent}}`);
      }),
      seeded(3102, { numRuns: 300 }),
    );
  });

  for (const items of ['{', '{}', '1', '[1]', '[9007199254740993]', '[null]', '[[]]', '[{}, "a"]']) {
    it(`refuse ${items}, which is no list of objects`, () => {
      const fields = [
        { path: ' ', items: '' },
        { path: '/a/{id}', items: '[]' },
        { path: '/b/{id}', items },
      ];
      expect(fromFields(fields)).toEqual({ wrong: '/b/{id}' });
      expect(fromFields(fields.slice(0, 2))).toEqual({ collections: [{ path: '/a/{id}' }] });
    });
  }
});

describe('the collections in the service form', () => {
  const service = {
    name: 'shop',
    listen_path: '',
    real_target_url: '',
    is_mocked: true,
    wsdl_mode: 'auto',
    rules: [],
    collections: [{ path: '/orders/{id}', items: [{ id: 1 }] }],
  };

  it('are kept by a change of something else, and saved when they change', async () => {
    const onSave = vi.fn();
    const { container, getByTestId } = render(ServiceForm, { props: { service, isEdit: true, onSave } });
    await fireEvent.submit(container.querySelector('form'));
    expect(onSave.mock.lastCall[0].collections).toEqual(service.collections);

    await fireEvent.click(getByTestId('service-form-collection-add-button'));
    const path = getByTestId('service-form-collection-path-1');
    await waitFor(() => expect(document.activeElement).toBe(path));
    await fireEvent.input(path, { target: { value: '/customers/{number}' } });
    await fireEvent.click(getByTestId('service-form-collection-remove-0'));
    await fireEvent.submit(container.querySelector('form'));
    expect(onSave.mock.lastCall[0].collections).toEqual([{ path: '/customers/{number}' }]);

    await fireEvent.click(getByTestId('service-form-collection-remove-0'));
    await fireEvent.submit(container.querySelector('form'));
    expect(onSave.mock.lastCall[0]).not.toHaveProperty('collections');
  });

  it('ask for a path only when there are items', async () => {
    const { container, getByTestId } = render(ServiceForm, { props: { service, isEdit: true } });
    await fireEvent.click(getByTestId('service-form-collection-add-button'));
    const added = getByTestId('service-form-collection-path-1');
    expect(added.checkValidity()).toBe(true);
    await fireEvent.input(getByTestId('service-form-collection-items-1'), { target: { value: '[{}]' } });
    expect(added.checkValidity()).toBe(false);
    expect(container.querySelector('form').checkValidity()).toBe(false);
  });

  it('say which one is no list, and save nothing', async () => {
    const onSave = vi.fn();
    const { container, getByTestId } = render(ServiceForm, { props: { service, isEdit: true, onSave } });
    await fireEvent.input(getByTestId('service-form-collection-items-0'), { target: { value: '{"id": 1}' } });
    await fireEvent.submit(container.querySelector('form'));
    expect(getByTestId('service-form-error').textContent).toContain('/orders/{id}');
    expect(onSave).not.toHaveBeenCalled();
  });
});

it('counts two collections of one path, which a file written by hand may hold', async () => {
  getCollections.mockResolvedValue([
    { path: '/o/{id}', count: 1 },
    { path: '/o/{id}', count: 2 },
  ]);
  const page = render(ServiceCollections, { props: { service: { name: 's', group_name: null } } });
  expect(await page.findAllByTestId('service-collection-/o/{id}')).toHaveLength(2);
});
