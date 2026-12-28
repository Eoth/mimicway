// How a condition of a rule reads on screen: `Query parameter "plan" = "vip"`, in the language of the interface. The
// list of a rule's conditions and the suggestions from the traffic share these words, so that no screen shows the type
// names of the configuration file (`QueryParam`, `Eq`).
//
// `conditionPhrase` says the same within the sentence of a rule (`rule-sentence.js`): `query parameter "plan" equal to
// "vip"`.
//
// A label is translated when it is asked for: it follows a change of language as long as it is computed while rendering.
import { t } from './i18n.svelte.js';
import { columnLabel } from './tables.js';

export function sourceLabel(type) {
  switch (type) {
    case 'QueryParam':
      return t('Query parameter');
    case 'Header':
      return t('HTTP header');
    case 'PathParam':
      return t('Path parameter');
    case 'JsonPointer':
      return t('JSON field of the body');
    case 'XPath':
      return t('XML element of the body');
    case 'FormField':
      return t('Form field');
    case 'BodyRaw':
      return t('Raw body');
    default:
      return type;
  }
}

// The raw body is the one source without a key: there is one per request.
export function conditionLabel({ source, operator }) {
  const field =
    source.type === 'BodyRaw' ? sourceLabel(source.type) : t('{0} "{1}"', sourceLabel(source.type), source.key);
  switch (operator.type) {
    case 'Eq':
      return t('{0} = "{1}"', field, operator.value);
    case 'Contains':
      return t('{0} contains "{1}"', field, operator.value);
    case 'Regex':
      return t('{0} matches the regular expression {1}', field, operator.value);
    case 'Exists':
      return t('{0} is present', field);
    case 'InTable':
      return t('{0} is in the table {1}', field, columnLabel(operator.value));
    default:
      return field;
  }
}

/** At most `length` characters of a text, on one line. */
export function cut(text, length) {
  const line = text.replace(/\s+/g, ' ').trim();
  return line.length > length ? `${line.slice(0, length)}…` : line;
}

function sourcePhrase({ type, key }) {
  switch (type) {
    case 'QueryParam':
      return t('query parameter "{0}"', key);
    case 'Header':
      return t('header "{0}"', key);
    case 'PathParam':
      return t('path parameter "{0}"', key);
    case 'JsonPointer':
      return t('JSON field "{0}"', key);
    case 'XPath':
      return t('XML element "{0}"', key);
    case 'FormField':
      return t('form field "{0}"', key);
    default:
      return t('the raw body');
  }
}

export function conditionPhrase({ source, operator }) {
  const field = sourcePhrase(source);
  if (operator.type === 'InTable') return t('{0} found in the table {1}', field, columnLabel(operator.value));
  const value = cut(operator.value ?? '', 60);
  switch (operator.type) {
    case 'Eq':
      return t('{0} equal to "{1}"', field, value);
    case 'Contains':
      return t('{0} containing "{1}"', field, value);
    case 'Regex':
      return t('{0} matching the regular expression {1}', field, value);
    default:
      return t('{0} present', field);
  }
}
