// The checks of a service name made in the browser, before the server's (src/server/validation.rs, which stays the
// judge): the service form and the creation of several services in one go both use these, never a copy. The reserved
// names and the allowed characters are those of the server; a test reads them from its source.
import { t } from './i18n.svelte.js';

export const RESERVED_NAMES = ['api', 'auth', 'index.html', 'assets', 'favicon.ico', 'runtime-config.json'];

export const NAME_CHARSET = /^[A-Za-z0-9_-]+$/;

/** Why `name` cannot name a service, in the user's language, or null when the browser sees nothing against it. */
export function validateServiceName(name) {
  const trimmed = name.trim();
  if (!trimmed) return t('The service name is required.');
  if (RESERVED_NAMES.includes(trimmed.toLowerCase())) {
    return t('The name "{0}" is reserved by Mimicway (forbidden names: {1}).', trimmed, RESERVED_NAMES.join(', '));
  }
  if (trimmed.includes('/') || trimmed.includes('\\')) {
    return t('A service name cannot contain a path separator (/ or \\).');
  }
  if (!NAME_CHARSET.test(trimmed)) {
    return t('A service name can only contain letters, digits, dashes (-) and underscores (_).');
  }
  return null;
}
