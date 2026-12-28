<script>
  // The callbacks of a rule, once their section is open: a card for each, in the order they are sent.
  import { tick, untrack } from 'svelte';
  import { t } from '../i18n.svelte.js';
  import { ADDRESS_PATTERN, areWhole, fromCard, refusalOf, toCard } from '../callbacks.js';
  import { HTTP_METHODS } from '../http-methods.js';
  import Sentence from './Sentence.svelte';

  let { init = [], disabled = false } = $props();

  let cards = $state(untrack(() => init.map((callback) => ({ ...toCard(callback), key: {} }))));
  let block;

  export const getPayload = () => $state.snapshot(cards).map(fromCard);
  export const validate = () => refusalOf(cards);
  export const isWhole = () => areWhole(cards);

  async function add() {
    cards.push({ ...toCard(), key: {} });
    await tick();
    block?.querySelector(`#callback-url-${cards.length - 1}`)?.focus();
  }
  async function remove(at) {
    cards.splice(at, 1);
    await tick();
    block?.querySelector('[data-testid="rule-form-callback-add-button"]')?.focus();
  }
</script>

<div bind:this={block}>
  {#each cards as card, at (card.key)}
    <fieldset class="card" {disabled} data-testid="rule-form-callback-{at}">
      <legend>{t('Callback {0}', at + 1)}</legend>
      <div class="form-row">
        <div class="form-field method">
          <label for="callback-method-{at}">{t('Method')}</label>
          <select id="callback-method-{at}" bind:value={card.method} data-testid="rule-form-callback-method-{at}">
            {#each HTTP_METHODS as method}<option>{method}</option>{/each}
          </select>
        </div>
        <div class="form-field">
          <label for="callback-url-{at}">{t('Address to call')}</label>
          <input
            id="callback-url-{at}"
            type="text"
            required
            pattern={ADDRESS_PATTERN}
            title={t('It starts with http:// or https://, or is a template.')}
            placeholder={'{{body.callback_url}}'}
            autocomplete="off"
            spellcheck="false"
            bind:value={card.url}
            data-testid="rule-form-callback-url-{at}"
          />
        </div>
        <div class="form-field method">
          <label for="callback-delay-{at}">{t('Wait before it (ms)')}</label>
          <input
            id="callback-delay-{at}"
            type="number"
            min="0"
            max="600000"
            bind:value={card.delay}
            data-testid="rule-form-callback-delay-{at}"
          />
        </div>
      </div>
      <div class="form-field">
        <label for="callback-headers-{at}">{t('Headers, one per line')}</label>
        <textarea
          id="callback-headers-{at}"
          rows="2"
          spellcheck="false"
          placeholder="Content-Type: application/json"
          bind:value={card.headers}
          data-testid="rule-form-callback-headers-{at}"></textarea>
      </div>
      <div class="form-field">
        <label for="callback-body-{at}">{t('Body')}</label>
        <textarea
          id="callback-body-{at}"
          rows="4"
          spellcheck="false"
          placeholder={'{"id": "{{body.id}}", "status": "paid"}'}
          bind:value={card.body}
          data-testid="rule-form-callback-body-{at}"></textarea>
      </div>
      <button
        type="button"
        class="btn btn-outline btn-sm"
        onclick={() => remove(at)}
        data-testid="rule-form-callback-remove-{at}"
      >
        {t('Remove the callback {0}', at + 1)}
      </button>
    </fieldset>
  {/each}
  {#if cards.length}
    <p class="field-hint">
      <Sentence
        text={t(
          'The address, the headers and the body are templates, as in the response: {0} is a field of the request.',
        )}
        codes={['{{body.id}}']}
      />
    </p>
  {/if}
  <button
    type="button"
    class="btn btn-outline btn-sm"
    disabled={cards.length >= 5}
    onclick={add}
    data-testid="rule-form-callback-add-button"
  >
    {t('+ Callback')}
  </button>
</div>

<style>
  .card {
    min-width: 0;
    margin: 0 0 var(--space-3);
    padding: var(--space-3);
    border: var(--line-thin) solid var(--color-border);
    border-radius: var(--radius-m);
  }
  .method {
    flex: 0 1 9rem;
  }
  textarea,
  input[type='text'] {
    font-family: var(--font-code);
  }
</style>
