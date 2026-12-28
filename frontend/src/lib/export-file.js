// The file an export gives: the format of the configuration file, whole or the part of it another team needs. The
// import of either is judged by the server first (src/server/api/comparison.rs, ConfigImport.svelte).
import { withoutMarks } from './automatic-marks.js';
import { readFiles } from './files.js';
import { reasonOf, say } from './i18n.svelte.js';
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

/** The files that the rules of a configuration answer with, by their SHA-256. */
export function filesNamed({ services }) {
  const rules = services.flatMap((service) => service.rules ?? []);
  const responses = rules.flatMap(({ response, scenarios }) => [
    response,
    ...(scenarios ?? []).map((one) => one.response),
  ]);
  return [...new Set(responses.map((response) => response?.file?.sha256).filter(Boolean))];
}

/** Downloads a configuration as `mimicway-<name>-<day>.json`, with the files of its rules; `notify(message, type)`. */
export async function exportAs(config, name, notify) {
  try {
    const missing = await download(config, name);
    if (missing) {
      notify(
        say('Configuration exported, without {0} file(s) of its rules that are not on this server', missing),
        'error',
      );
      return;
    }
    notify(say('Configuration exported'), 'success');
  } catch (e) {
    notify(say('Export error: {0}', reasonOf(e)), 'error');
  }
}

/** Resolves to the number of files that are not on this server. */
async function download(config, name) {
  const named = filesNamed(config);
  const files = named.length ? await readFiles(named) : {};
  const whole = named.length ? { ...config, files } : config;
  const day = new Date().toISOString().slice(0, 10);
  save(JSON.stringify(whole, null, 2), 'application/json', `mimicway-${name}-${day}.json`);
  return named.length - Object.keys(files).length;
}
