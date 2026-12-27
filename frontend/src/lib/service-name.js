// The checks of a service name made in the browser, before the server's (src/server/validation.rs, which stays the
// judge): the service form and the creation of several services in one go both use these, never a copy. The reserved
// names and the allowed characters are those of the server; a test reads them from its source.
import { say } from './i18n.svelte.js';

export const RESERVED_NAMES = ['api', 'auth', 'index.html', 'assets', 'favicon.ico', 'runtime-config.json'];

export const NAME_CHARSET = /^[A-Za-z0-9_-]+$/;

// The starts of Mimicway's own routes (RESERVED_PATH_PREFIXES on the server): a service is reached at `/{name}/...`,
// so a name whose address starts like one of them, in any case, would be taken for that route.
export const RESERVED_PATH_PREFIXES = [
  '/api/',
  '/api',
  '/index.html',
  '/assets/',
  '/favicon.ico',
  '/runtime-config.json',
];

/**
 * The start of a route of Mimicway that the address `/{segment}/...` would be taken for, in any case, or undefined:
 * a service without a group is reached at `/{name}/...`, the services of a group at `/{code}/...`.
 */
export function internalRoutePrefix(segment) {
  const address = `/${segment}/`.toLowerCase();
  return RESERVED_PATH_PREFIXES.find((p) => address.startsWith(p));
}

/** True when no call can reach the services of a group with this URL code (is_internal_group_code on the server). */
export function isInternalGroupCode(code) {
  return internalRoutePrefix(code) !== undefined;
}

/** Why `name` cannot name a service, as a message to show with `textOf`, or null when the browser sees nothing against it. */
export function validateServiceName(name) {
  const trimmed = name.trim();
  if (!trimmed) return say('The service name is required.');
  if (RESERVED_NAMES.includes(trimmed.toLowerCase())) {
    return say('The name "{0}" is reserved by Mimicway (forbidden names: {1}).', trimmed, RESERVED_NAMES.join(', '));
  }
  if (trimmed.includes('/') || trimmed.includes('\\')) {
    return say('A service name cannot contain a path separator (/ or \\).');
  }
  if (!NAME_CHARSET.test(trimmed)) {
    return say('A service name can only contain letters, digits, dashes (-) and underscores (_).');
  }
  const prefix = internalRoutePrefix(trimmed);
  if (prefix) {
    return say(
      'A service name cannot start with "{0}": its address would be taken for a route of Mimicway.',
      prefix.slice(1),
    );
  }
  return null;
}
