// The names the server gives the fields whose values it replaces (src/server/recording/personal.rs), as a user reads them.
import { t } from './i18n.svelte.js';

export function fieldLabel(field) {
  if (field === '') return t('a text without a field name');
  return field === '/' ? t('the paths of the addresses') : field;
}
