// Where a rule closes the connection instead of answering (src/server/faults.rs).
import { t } from './i18n.svelte.js';

export const FAULTS = ['NoResponse', 'AfterHeaders', 'MidBody'];

export function faultText(fault) {
  if (fault === 'NoResponse') return t('connection closed without a response');
  if (fault === 'AfterHeaders') return t('connection closed after the headers');
  return t('connection closed halfway through the body');
}
