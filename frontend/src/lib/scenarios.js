// A scenario of a rule and its card in the form (components/ScenarioCards.svelte). A card shows the status, the delay,
// the headers as lines of text and the body as one text; whatever else the response holds is kept as it is.
import { faultText } from './faults.js';
import { say, t } from './i18n.svelte.js';

/** The text of a body that is one text, or null: a body in several parts, a stream of events or a file. */
export function textOfBody(response) {
  const body = response.body ?? [];
  if (response.events || response.file || body.length > 1) return null;
  if (!body.length) return '';
  return { Template: body[0].template, Literal: body[0].value }[body[0].type] ?? null;
}

export const linesOfHeaders = (headers = []) => headers.map(({ name, value }) => `${name}: ${value}`).join('\n');

/** The failures and the varying delay of a response, which a card shows and does not edit; '' when it has none. */
export function chaosText(chaos) {
  const { error_rate, error_status, delay_min_ms: least, delay_max_ms: most, fault, limit } = chaos ?? {};
  const error = fault ? faultText(fault) : error_status;
  return [
    error_rate > 0 && t('fails {0} % of the time with {1}', Math.round(error_rate * 1000) / 10, error),
    chaos?.bytes_per_second && t('sends {0} bytes per second', chaos.bytes_per_second),
    limit && t('takes {0} calls every {1} s', limit.calls, limit.seconds),
    least != null && most != null && t('waits from {0} to {1} ms', least, most),
  ]
    .filter(Boolean)
    .join(', ');
}

/** The calls a response is followed by, one per line, or '' when it has none. */
export const callsBack = ({ callbacks = [] }) => callbacks.map(({ method, url }) => `${method} ${url}`).join('\n');

/** Whether a card may be saved: the browser says why not, on a field that is seen. */
const isWhole = ({ name, status, headers }) =>
  /^[\w.-]{1,64}$/.test(name.trim()) &&
  Number.isInteger(status) &&
  status >= 100 &&
  status <= 599 &&
  headersOf(headers).every((header) => header.name);
export const areWhole = (cards) => cards.every(isWhole) && !refusalOf(cards);

export function toCard({ name = '', response }) {
  return {
    name,
    kept: response,
    status: response.status,
    delay: response.chaos?.delay_ms ?? 0,
    headers: linesOfHeaders(response.headers),
    body: textOfBody(response),
  };
}

/** The headers that lines of text write; one without a name has no colon. */
export function headersOf(text) {
  return text
    .split('\n')
    .filter((line) => line.trim())
    .map((line) => {
      const colon = line.indexOf(':');
      return { line, name: line.slice(0, Math.max(colon, 0)).trim(), value: line.slice(colon + 1).trim() };
    });
}

/** The delay of the card, and the rest as it was: a delay that varies goes once another one is written. */
function chaosOf(kept, delay) {
  if (delay === (kept?.delay_ms ?? 0)) return kept ?? null;
  const base = kept ?? { error_rate: 0, error_status: 500 };
  return { ...base, delay_ms: delay, delay_min_ms: null, delay_max_ms: null };
}

function bodyOf(kept, text) {
  if (text === null) return {};
  const body = text ? [{ type: 'Template', template: text }] : [];
  return { body: text === textOfBody(kept) ? (kept.body ?? []) : body, events: null, file: null };
}

export function fromCard({ name, kept, status, delay, headers, body }) {
  const same = headers === linesOfHeaders(kept.headers);
  return {
    name: name.trim(),
    response: {
      ...kept,
      status,
      headers: same ? (kept.headers ?? []) : headersOf(headers).map(({ name, value }) => ({ name, value })),
      chaos: chaosOf(kept.chaos, delay ?? 0),
      ...bodyOf(kept, body),
    },
  };
}

/** Why these cards make no scenarios, or null. */
export function refusalOf(cards) {
  const names = cards.map((card) => card.name.trim());
  const twice = names.find((name, at) => names.indexOf(name) !== at);
  if (twice !== undefined) return say('Two scenarios have the name "{0}".', twice);
  for (const card of cards) {
    const wrong = headersOf(card.headers).find((header) => !header.name);
    if (wrong) return say('Scenario "{0}": write each header as "Name: value".', card.name);
  }
  return null;
}
