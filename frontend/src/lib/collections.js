// The collections of a service (src/server/collections.rs): items that calls create, read, change and delete, with no
// rule. Here, their fields in the service form, and what a call did as the request log says it.
import { isLongNumber, parseExact } from './exact-json.js';
import { t } from './i18n.svelte.js';

/** The fields of the form: the examples as the text of a JSON list. */
export function toFields(collections) {
  return (collections ?? []).map(({ path, table, items }) => ({
    path,
    table: table ?? '',
    items: items?.length ? JSON.stringify(items, null, 2) : '',
  }));
}

/**
 * The collections as the service keeps them, from the fields that say something; or `{ wrong }`, the path of the first
 * one whose examples are no JSON list of objects. The server says the rest.
 */
export function fromFields(fields) {
  const collections = [];
  for (const { path, table, items } of fields) {
    if (!path.trim() && !table && !items.trim()) continue;
    const collection = { path: path.trim() };
    if (table) collection.table = table;
    if (items.trim()) {
      const read = listOfObjects(items);
      if (!read) return { wrong: path };
      if (read.length) collection.items = read;
    }
    collections.push(collection);
  }
  return { collections };
}

function listOfObjects(text) {
  try {
    const list = parseExact(text);
    const isObject = (item) => item !== null && typeof item === 'object' && !Array.isArray(item) && !isLongNumber(item);
    return Array.isArray(list) && list.every(isObject) ? list : null;
  } catch {
    return null;
  }
}

/** What a call did to a collection, from its line of the log. */
export function whatWasDone({ collection, act, id }) {
  const done = {
    Listed: () => t('{0}: every item read', collection),
    Read: () => t('{0}: {1} read', collection, id),
    Created: () => t('{0}: {1} created', collection, id),
    Replaced: () => t('{0}: {1} replaced', collection, id),
    Changed: () => t('{0}: {1} changed', collection, id),
    Deleted: () => t('{0}: {1} deleted', collection, id),
    NotFound: () => t('{0}: no item {1}', collection, id),
  }[act];
  return done ? done() : t('{0}: request refused', collection);
}
