// How a condition of a rule reads on screen: `Query parameter "plan" = "vip"`, in the language of the interface. The
// list of a rule's conditions and the suggestions from the traffic share these words, so that no screen shows the type
// names of the configuration file (`QueryParam`, `Eq`).
//
// A label is translated when it is asked for: it follows a change of language as long as it is computed while rendering.
import { t } from './i18n.svelte.js';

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
    default:
      return field;
  }
}
