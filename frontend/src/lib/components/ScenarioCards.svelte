<script>
  // The scenarios of a rule, once their section is open: a card for each, beside the card of the usual response.
  import { tick, untrack } from 'svelte';
  import { t } from '../i18n.svelte.js';
  import {
    areWhole,
    callsBack,
    chaosText,
    fromCard,
    linesOfHeaders,
    refusalOf,
    textOfBody,
    toCard,
  } from '../scenarios.js';

  let { init = [], usual, disabled = false } = $props();

  let cards = $state(untrack(() => init.map((scenario) => ({ ...toCard(scenario), key: {} }))));
  const response = $derived(usual());
  let block;

  export const getPayload = () => $state.snapshot(cards).map(fromCard);
  export const validate = () => refusalOf(cards);
  export const isWhole = () => areWhole(cards);

  async function add() {
    // A copy: what is written in a card never changes the usual response. Without its failures and its delay: a test
    // that asks for a scenario gets it each time. Nor a callback whose address is still to write: its card has no field
    // for it.
    const { callbacks = [], ...rest } = $state.snapshot(response);
    const written = callbacks.filter(({ url }) => url.trim());
    const copy = { ...rest, chaos: null, ...(written.length && { callbacks: written }) };
    cards.push({ ...toCard({ response: copy }), key: {} });
    await tick();
    block?.querySelector(`#scenario-name-${cards.length - 1}`)?.focus();
  }
  async function remove(at) {
    cards.splice(at, 1);
    await tick();
    block?.querySelector('[data-testid="rule-form-scenario-add-button"]')?.focus();
  }
</script>

<div bind:this={block}>
  <p class="section-help">
    {t('A request asks for a scenario with one of these. Any other request gets the usual response.')}
    <code>X-Mimicway-Scenario: {cards[0]?.name || 'timeout'}</code>
    <code>?mimicway-scenario={cards[0]?.name || 'timeout'}</code>
    <code>Cookie: mimicway-scenario={cards[0]?.name || 'timeout'}</code>
  </p>
  <div class="cards">
    <section class="card" aria-label={t('Usual response')} data-testid="rule-form-scenario-usual">
      <h4>{t('Usual response')}</h4>
      <dl>
        <dt>{t('HTTP status')}</dt>
        <dd>{response.status}</dd>
        <dt>{t('Delay (ms)')}</dt>
        <dd>{response.chaos?.delay_ms ?? 0}</dd>
        {#if chaosText(response.chaos)}
          <dt>{t('Chaos mode')}</dt>
          <dd>{chaosText(response.chaos)}</dd>
        {/if}
        {#if callsBack(response)}
          <dt>{t('Callbacks')}</dt>
          <dd class="text">{callsBack(response)}</dd>
        {/if}
        <dt>{t('Headers')}</dt>
        <dd class="text">{linesOfHeaders(response.headers) || '-'}</dd>
        <dt>{t('Body')}</dt>
        <dd class="text">{textOfBody(response) ?? t('In several parts, or a stream of events.')}</dd>
      </dl>
    </section>
    {#each cards as card, at (card.key)}
      <fieldset class="card" {disabled} data-testid="rule-form-scenario-{at}">
        <legend>{t('Scenario {0}', at + 1)}</legend>
        <div class="form-field">
          <label for="scenario-name-{at}">{t('Name of the scenario')}</label>
          <input
            id="scenario-name-{at}"
            type="text"
            required
            maxlength="64"
            pattern="\s*[A-Za-z0-9._\-]+\s*"
            title={t('Letters, digits, dots, hyphens and underscores')}
            placeholder="timeout"
            bind:value={card.name}
            data-testid="rule-form-scenario-name-{at}"
          />
        </div>
        <div class="form-row">
          <div class="form-field">
            <label for="scenario-status-{at}">{t('HTTP status')}</label>
            <input
              id="scenario-status-{at}"
              type="number"
              required
              min="100"
              max="599"
              bind:value={card.status}
              data-testid="rule-form-scenario-status-{at}"
            />
          </div>
          <div class="form-field">
            <label for="scenario-delay-{at}">{t('Delay (ms)')}</label>
            <input
              id="scenario-delay-{at}"
              type="number"
              min="0"
              bind:value={card.delay}
              data-testid="rule-form-scenario-delay-{at}"
            />
          </div>
        </div>
        {#if chaosText(card.kept.chaos)}
          <p>{t('Chaos mode: {0}', chaosText(card.kept.chaos))}</p>
          <button
            type="button"
            class="btn btn-outline btn-sm"
            onclick={() => (card.kept.chaos = null)}
            data-testid="rule-form-scenario-chaos-{at}"
          >
            {t('Remove the chaos of the scenario {0}', at + 1)}
          </button>
        {/if}
        {#if callsBack(card.kept)}
          <p class="text">{t('Then calls: {0}', callsBack(card.kept))}</p>
          <button
            type="button"
            class="btn btn-outline btn-sm"
            onclick={() => (card.kept.callbacks = undefined)}
            data-testid="rule-form-scenario-callbacks-{at}"
          >
            {t('Remove the callbacks of the scenario {0}', at + 1)}
          </button>
        {/if}
        <div class="form-field">
          <label for="scenario-headers-{at}">{t('Headers, one per line')}</label>
          <textarea
            id="scenario-headers-{at}"
            rows="2"
            spellcheck="false"
            placeholder="Content-Type: application/json"
            bind:value={card.headers}
            data-testid="rule-form-scenario-headers-{at}"></textarea>
        </div>
        {#if card.body === null}
          <p>{t('Body: in several parts, a stream of events or a file, kept as it is.')}</p>
          <button type="button" class="btn btn-outline btn-sm" onclick={() => (card.body = '')}>
            {t('Replace with a text')}
          </button>
        {:else}
          <div class="form-field">
            <label for="scenario-body-{at}">{t('Body')}</label>
            <textarea
              id="scenario-body-{at}"
              rows="6"
              spellcheck="false"
              bind:value={card.body}
              data-testid="rule-form-scenario-body-{at}"></textarea>
          </div>
        {/if}
        <button
          type="button"
          class="btn btn-outline btn-sm"
          onclick={() => remove(at)}
          data-testid="rule-form-scenario-remove-{at}"
        >
          {t('Remove the scenario {0}', at + 1)}
        </button>
      </fieldset>
    {/each}
  </div>
  <button
    type="button"
    class="btn btn-outline btn-sm"
    disabled={cards.length >= 20}
    onclick={add}
    data-testid="rule-form-scenario-add-button"
  >
    {t('+ Scenario')}
  </button>
</div>

<style>
  .cards {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 15rem), 1fr));
    gap: var(--space-3);
    margin-bottom: var(--space-3);
  }
  .card {
    min-width: 0;
    margin: 0;
    padding: var(--space-3);
    border: var(--line-thin) solid var(--color-border);
    border-radius: var(--radius-m);
  }
  h4,
  dl,
  dd {
    margin: 0;
  }
  dt {
    margin-top: var(--space-2);
    font-weight: var(--weight-strong);
  }
  textarea,
  .text {
    font-family: var(--font-code);
  }
  .text {
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }
  code {
    display: block;
    overflow-wrap: anywhere;
  }
</style>
