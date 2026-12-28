// A scenario of a rule and its card in the form (components/ScenarioCards.svelte). A card shows the status, the delay,
// the headers as lines of text and the body as one text; whatever else the response holds is kept as it is.
import { say } from './i18n.svelte.js';

/** The text of a body that is one text, or null: a body in several parts, or a stream of events. */
export function textOfBody(response) {
  const body = response.body ?? [];
  if (response.events || body.length > 1) return null;
  if (!body.length) return '';
  return { Template: body[0].template, Literal: body[0].value }[body[0].type] ?? null;
}

export const linesOfHeaders = (headers = []) => headers.map(({ name, value }) => `${name}: ${value}`).join('\n');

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

function headersOf(text) {
  return text
    .split('\n')
    .filter((line) => line.trim())
    .map((line) => {
      const colon = line.indexOf(':');
      return { line, name: line.slice(0, Math.max(colon, 0)).trim(), value: line.slice(colon + 1).trim() };
    });
}

function chaosOf(kept, delay) {
  if (delay === (kept?.delay_ms ?? 0)) return kept ?? null;
  const base = kept ?? { error_rate: 0, error_status: 500 };
  return { ...base, delay_ms: delay, delay_min_ms: null, delay_max_ms: null };
}

function bodyOf(kept, text) {
  if (text === null) return { body: kept.body ?? [], events: kept.events ?? null };
  if (text === textOfBody(kept)) return { body: kept.body ?? [], events: null };
  return { body: text ? [{ type: 'Template', template: text }] : [], events: null };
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
