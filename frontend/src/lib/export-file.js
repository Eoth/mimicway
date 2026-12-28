// The file an export gives: the format of the configuration file, whole or the part of it another team needs. The
// import of either is judged by the server first (src/server/api/comparison.rs, ConfigImport.svelte).
import { withoutMarks } from './automatic-marks.js';
import { save } from './save-file.js';

/**
 * Some services and the group that holds them, if any, for another instance: neither the marks of automatic mode,
 * which name an observation of this one, nor the names of the users of the group. Its situations keep the rules of
 * these services.
 */
export function partOf(services, group = null) {
  const names = new Set(services.map(({ name }) => name));
  const situations = (group?.situations ?? [])
    .map((one) => ({ ...one, answers: one.answers.filter(({ service }) => names.has(service)) }))
    .filter(({ answers }) => answers.length);
  return {
    services: services.map((service) => withoutMarks(service)),
    groups: group
      ? [
          {
            name: group.name,
            code: group.code,
            admins: [],
            members: [],
            ...(group.tables?.length && { tables: group.tables }),
            ...(situations.length && { situations }),
          },
        ]
      : [],
  };
}

/** Downloads a configuration as `mimicway-<name>-<day>.json`. */
export function download(config, name) {
  const day = new Date().toISOString().slice(0, 10);
  save(JSON.stringify(config, null, 2), 'application/json', `mimicway-${name}-${day}.json`);
}
