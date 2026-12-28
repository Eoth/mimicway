// The file an export gives: the format of the configuration file, whole or the part of it another team needs. The
// import of either is judged by the server first (src/server/api/comparison.rs, ConfigImport.svelte).
import { withoutMarks } from './automatic-marks.js';

/**
 * Some services and the group that holds them, if any, for another instance: neither the marks of automatic mode,
 * which name an observation of this one, nor the names of the users of the group.
 */
export function partOf(services, group = null) {
  return {
    services: services.map((service) => withoutMarks(service)),
    groups: group ? [{ name: group.name, code: group.code, admins: [], members: [] }] : [],
  };
}

/** Downloads a configuration as `mimicway-<name>-<day>.json`. */
export function download(config, name) {
  const blob = new Blob([JSON.stringify(config, null, 2)], { type: 'application/json' });
  const link = document.createElement('a');
  link.href = URL.createObjectURL(blob);
  link.download = `mimicway-${name.replace(/[^\p{L}\p{N}_-]+/gu, '-')}-${new Date().toISOString().slice(0, 10)}.json`;
  link.click();
  URL.revokeObjectURL(link.href);
}
