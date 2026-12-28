<script>
  // The state a service is in, for one whose rules ask for one or change it (src/server/states.rs): shown, read again on
  // request, and set by hand, which is also how it goes back to its start.
  import { getState, setState } from '../api.js';
  import { START } from '../rule-state.js';
  import { say, reasonOf, t, textOf } from '../i18n.svelte.js';

  // `service`: read again when it changes, since any change puts it back to its start.
  let { service } = $props();

  let current = $state(null);
  let error = $state('');

  async function ask(call) {
    const { name, group_name } = service;
    try {
      const read = await call(name, group_name);
      if (service?.name !== name || service.group_name !== group_name) return;
      [current, error] = [read, ''];
    } catch (e) {
      error = say('Error: {0}', reasonOf(e));
    }
  }
  $effect(() => {
    if (service) ask(getState);
  });
  const go = (to) => ask((name, group) => setState(name, group, to));

  let choices = $derived(current ? [...new Set([...current.known, current.state])] : []);
</script>

<div class="dl-row">
  <dt><label for="service-state">{t('State')}</label></dt>
  <dd class="state">
    {#if current}
      <select
        id="service-state"
        value={current.state}
        onchange={(e) => go(e.currentTarget.value)}
        data-testid="service-state-select"
      >
        {#each choices as state (state)}<option value={state}>{state}</option>{/each}
      </select>
      <button
        type="button"
        class="btn btn-outline btn-sm"
        onclick={() => ask(getState)}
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
    {#if error}<span class="form-error" role="alert">{textOf(error)}</span>{/if}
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
