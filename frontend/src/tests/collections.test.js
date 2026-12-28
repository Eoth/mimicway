import { describe, it, expect, vi } from 'vitest';
import { render, fireEvent, waitFor } from '@testing-library/svelte';
import fc from 'fast-check';
import ServiceForm from '../lib/components/ServiceForm.svelte';
import { fromFields, toFields } from '../lib/collections.js';
import { seeded } from './helpers/fast-check-seed.js';

describe('the fields of the collections', () => {
  const item = fc.dictionary(fc.string(), fc.jsonValue());
  const collection = fc.record({ path: fc.constantFrom('/orders/{id}', '/{n}'), items: fc.array(item) });

  it('give back the collections they were filled from', () => {
    fc.assert(
      fc.property(fc.array(collection), (collections) => {
        const kept = collections.map(({ path, items }) => (items.length ? { path, items } : { path }));
        // As the server sends them.
        const sent = JSON.parse(JSON.stringify(kept));
        expect(JSON.stringify(fromFields(toFields(sent)))).toBe(JSON.stringify({ collections: sent }));
      }),
      seeded(3101, { numRuns: 300 }),
    );
    expect(toFields(undefined)).toEqual([]);
  });

  for (const items of ['{', '{}', '1', '[1]', '[null]', '[[]]', '[{}, "a"]']) {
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

  it('say which one is no list, and save nothing', async () => {
    const onSave = vi.fn();
    const { container, getByTestId } = render(ServiceForm, { props: { service, isEdit: true, onSave } });
    await fireEvent.input(getByTestId('service-form-collection-items-0'), { target: { value: '{"id": 1}' } });
    await fireEvent.submit(container.querySelector('form'));
    expect(getByTestId('service-form-error').textContent).toContain('/orders/{id}');
    expect(onSave).not.toHaveBeenCalled();
  });
});
