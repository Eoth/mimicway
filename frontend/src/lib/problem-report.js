// A problem report: the text a user pastes in a ticket, with the request, the verdict of each condition, the rule and
// the version. It opens with sentences to read, and ends with the same facts as data, which the rule tester of another
// instance reads back. It is copied and sent nowhere. Its secrets are those the server left out: the headers of a
// request of the log, and the rule of an explanation (src/engine/explanation.rs), hold none.
//
// What this does not see: a credential in an address, in a body, or in a header whose name the server does not know
// (REDACT_HEADERS), which the log shows too.
import { conditionLabel } from './condition-labels.js';
import { t } from './i18n.svelte.js';
import { START } from './rule-state.js';

const KEY = 'mimicway_report';
const SIGNS = { matched: '✓', failed: '✗', unknown: '⚠' };

/** `about`: `{ service, group, version, answer, sentence }`, what the text says beside the request and the verdicts. */
export function writeReport({ request, explanation, about }) {
  const { rule = null, all_of = [], any_of = [], outcome = null } = explanation ?? {};
  const line = (group) => (c) =>
    `  ${SIGNS[c.verdict]} ${conditionLabel(c.condition)}${group}` +
    (c.found_value === null ? '' : ` (${t('value found: {0}', c.found_value)})`);
  // The state the rule asks for is one more condition, and the one that was found says why it did not answer.
  const only_in = rule?.state?.only_in;
  const ofState = only_in && [
    `  ${SIGNS[explanation.state_matches ? 'matched' : 'failed']} ${t('State "{0}"', only_in)}` +
      ` (${t('the service was in the state "{0}"', request.state ?? START)})`,
  ];
  const lines = [
    t('Mimicway problem report'),
    '',
    `${t('Request')}: ${request.method} ${request.path}`,
    `${t('Service')}: ${about.service}`,
    `${t('Answer')}: ${about.answer}`,
    `${t('Rule')}: ${rule ? `${rule.name}. ${about.sentence}` : '-'}`,
    ...(ofState || []),
    ...all_of.map(line('')),
    ...any_of.map(line(` (${t('one is enough')})`)),
    `${t('Version')}: ${about.version || '-'}`,
    '',
    t('To replay it, paste this text in the rule tester of a Mimicway instance.'),
    JSON.stringify({ [KEY]: 1, version: about.version, service: about.service, outcome, rule, request }),
  ];
  return lines.join('\n');
}

/** The report in a text, whatever a ticket added around it, or null. */
export function readReport(text) {
  const start = text.indexOf(`{"${KEY}"`);
  const end = text.lastIndexOf('}');
  if (start < 0 || end < start) return null;
  try {
    const { rule, request, service } = JSON.parse(text.slice(start, end + 1));
    const isWhole =
      typeof request?.method === 'string' &&
      typeof request.remaining_path === 'string' &&
      (rule === null || (typeof rule?.name === 'string' && Array.isArray(rule.conditions?.all_of)));
    return isWhole ? { rule, request, service: typeof service === 'string' ? service : '' } : null;
  } catch {
    return null;
  }
}

/** The request of a log line, as the rule tester and the explanation read it; null when the log kept none. */
export function requestOf(log) {
  return log.captured && { method: log.method, path: log.path, ...log.captured };
}
