import { vi } from 'vitest';
import { textOf } from '../../lib/i18n.svelte.js';

/** An `onNotify` whose `texts` spy receives each notification as it reads on screen: a component hands over a message
 * that is translated when shown, not its text. */
export function notifySpy() {
  const texts = vi.fn();
  return Object.assign((message, type) => texts(textOf(message), type), { texts });
}
