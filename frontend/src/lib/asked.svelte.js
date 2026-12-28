// What the server says of a service while it is shown: the state it is in, the items it holds. Read when the service
// changes, read again on request, and changed by hand. The questions are asked one after the other: what is read while
// a change is on its way may be what there was before it.
import { untrack } from 'svelte';
import { say, reasonOf } from './i18n.svelte.js';

export class Asked {
  /** The last answer; null until there is one for the service shown. */
  answer = $state(null);
  /** Why the last question got no answer, or ''. */
  error = $state('');
  #service = null;
  #identity = '';
  #last = Promise.resolve();

  /** Shows a service, and asks `call` of it; nothing of the service before stays. */
  show(service, call) {
    if (!service) return;
    const identity = JSON.stringify([service.group_name, service.name]);
    this.#service = service;
    untrack(() => {
      if (identity !== this.#identity) {
        [this.#identity, this.answer, this.error] = [identity, null, ''];
        this.#last = Promise.resolve();
      }
      this.ask(call);
    });
  }

  /** Asks `call(name, group)` once the questions before have their answer. */
  ask(call) {
    const { name, group_name } = this.#service;
    const identity = this.#identity;
    // An error said since this question was asked is that of another one, and stays.
    const before = this.error;
    this.#last = this.#last.then(async () => {
      try {
        const answer = await call(name, group_name);
        if (identity !== this.#identity) return;
        this.answer = answer;
        if (this.error === before) this.error = '';
      } catch (e) {
        if (identity === this.#identity) this.error = say('Error: {0}', reasonOf(e));
      }
    });
    return this.#last;
  }
}
