// The callbacks of a rule (Callback in src/models/mod.rs) and their cards in the form (components/CallbackCards.svelte):
// a card shows the headers as lines of text.
import { say } from './i18n.svelte.js';
import { headersOf, linesOfHeaders } from './scenarios.js';

/** The pattern of an address, for the browser to refuse one that no call can take. */
export const ADDRESS_PATTERN = String.raw`\s*([hH][tT][tT][pP][sS]?://\S|\{\{).*`;

export const toCard = ({ url = '', method = 'POST', delay_ms = 0, headers = [], body = '' } = {}) => ({
  url,
  method,
  delay: delay_ms,
  headers: linesOfHeaders(headers),
  body,
});

export const fromCard = ({ url, method, delay, headers, body }) => ({
  url: url.trim(),
  method,
  delay_ms: delay ?? 0,
  headers: headersOf(headers).map(({ name, value }) => ({ name, value })),
  body,
});

const isWhole = ({ url, headers }) =>
  new RegExp(`^(?:${ADDRESS_PATTERN})$`).test(url) && headersOf(headers).every((header) => header.name);
export const areWhole = (cards) => cards.every(isWhole);

/** Why these cards make no callbacks, or null. */
export function refusalOf(cards) {
  const wrong = cards.findIndex((card) => headersOf(card.headers).some((header) => !header.name));
  return wrong < 0 ? null : say('Callback {0}: write each header as "Name: value".', wrong + 1);
}
