<script>
  // Which situation of each group is on (src/server/situations.rs), switched in one click. On the home screen, every
  // group that has some; on the others, those with one on, so that nobody works in a situation without knowing it.
  import { getSituationsOn, turnSituationOn } from '../api.js';
  import { t, say, reasonOf } from '../i18n.svelte.js';

  // `screen`: the one shown. Somebody else may turn a situation on: it is asked again on each of them.
  let { groups = [], screen = 'list', onNotify = () => {} } = $props();

  let on = $state.raw({});
  let asked = 0;
  const having = $derived(groups.filter((group) => group.situations?.length));
  const shown = $derived(having.filter((group) => screen === 'list' || on[group.name]));

  async function read() {
    const mine = ++asked;
    const answer = await getSituationsOn().catch(() => null);
    if (answer && mine === asked) on = answer;
  }
  $effect(() => {
    if (screen && having.length) read();
  });

  async function turn(group, situation) {
    try {
      await turnSituationOn(group, situation);
      asked += 1;
      on = { ...on, [group]: situation };
    } catch (e) {
      onNotify(say('Error: {0}', reasonOf(e)), 'error');
      read();
    }
  }
</script>

<svelte:window onfocus={() => having.length && read()} />

{#each shown as group (group.name)}
  {@const now = on[group.name] ?? null}
  <div
    class="situation"
    class:on={now}
    role="group"
    aria-label={t('Situation of the group {0}', group.name)}
    data-testid="situation-bar-{group.name}"
  >
    <span>{t('Situation of the group {0}', group.name)}</span>
    {#each [null, ...group.situations.map(({ name }) => name)] as name (name)}
      <button
        type="button"
        class="btn btn-sm btn-outline"
        aria-pressed={now === name}
        onclick={() => turn(group.name, name)}
        data-testid="situation-button-{group.name}-{name ?? ''}"
      >
        {name ?? t('Usual responses')}
      </button>
    {/each}
  </div>
{/each}

<style>
  .situation {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-2) var(--space-3);
    margin-bottom: var(--space-3);
    border: var(--line-thin) solid var(--color-border);
    border-radius: var(--radius-m);
    background: var(--color-surface);
    font-size: var(--text-m);
  }
  .on {
    border-color: var(--color-warning);
    background: var(--color-warning-bg);
    color: var(--color-warning-text);
  }
  span,
  button {
    overflow-wrap: anywhere;
  }
  /* Pressed: not by its color alone. */
  [aria-pressed='true'] {
    border-color: var(--color-primary);
    background: var(--color-selected);
    color: var(--color-text);
  }
  [aria-pressed='true']::before {
    /* The second line, with an empty text for screen readers, wins where it is understood. */
    content: '✓ ';
    content: '✓ ' / '';
  }
</style>
