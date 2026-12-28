<script>
  // The state a service is in, for one whose rules ask for one or change it (src/server/states.rs): shown, read again on
  // request, and set by hand, which is also how it goes back to its start.
  import { getState, setState } from '../api.js';
  import { START } from '../rule-state.js';
  import { Asked } from '../asked.svelte.js';
  import { t, textOf } from '../i18n.svelte.js';

  // `service`: read again when it changes, since any change puts it back to its start.
  let { service } = $props();

  const asked = new Asked();
  let current = $derived(asked.answer);
  $effect(() => asked.show(service, getState));
  const go = (to) => asked.ask((name, group) => setState(name, group, to));

  async function choose(select) {
    await go(select.value);
    // A change refused leaves the list on the state the service is in.
    if (current) select.value = current.state;
  }

  let choices = $derived(current ? [...new Set([...current.known, current.state])] : []);
</script>

<div class="dl-row">
  <dt><label for="service-state">{t('State')}</label></dt>
  <dd class="state">
    {#if current}
      <select
        id="service-state"
        value={current.state}
        onchange={(e) => choose(e.currentTarget)}
        data-testid="service-state-select"
      >
        {#each choices as state (state)}<option value={state}>{state}</option>{/each}
      </select>
      <button
        type="button"
        class="btn btn-outline btn-sm"
        onclick={() => asked.ask(getState)}
        data-testid="service-state-refresh-button"
      >
        {t('Refresh the state')}
      </button>
      <button
        type="button"
        class="btn btn-outline btn-sm"
        onclick={() => go(START)}
        disabled={current.state === START}
        data-testid="service-state-reset-button"
      >
        {t('Back to the start')}
      </button>
    {/if}
    {#if asked.error}<span class="form-error" role="alert">{textOf(asked.error)}</span>{/if}
  </dd>
</div>

<style>
  .dl-row {
    display: flex;
    flex-wrap: wrap;
    column-gap: var(--space-2);
    margin-bottom: var(--space-1-5);
  }
  dt {
    font-weight: var(--weight-medium);
    color: var(--color-text-muted);
    min-width: 10rem;
  }
  dd {
    margin: 0;
  }
  .state {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    align-items: center;
  }
  select {
    padding: var(--space-1-5) var(--space-2);
  }
</style>
