<script>
  // The state of the service a rule asks for, and the one it leads to (src/server/states.rs): a build "in progress" for
  // two polls, then finished. The fields belong to the parent, which saves them. Folded for the rules that say nothing
  // of it, most of them; the fields stay mounted, so that folding loses nothing.
  import { START } from '../rule-state.js';
  import { t } from '../i18n.svelte.js';

  let { onlyIn = $bindable(''), goTo = $bindable(''), after = $bindable(1), known = [START] } = $props();

  // svelte-ignore state_referenced_locally
  let open = $state(!!(onlyIn || goTo));
</script>

<!-- A field refused while folded: the browser can only say why on a field that is seen. -->
<details
  class="section"
  bind:open
  oninvalidcapture={(e) => (e.currentTarget.open = true)}
  data-testid="rule-form-state"
>
  <summary>{t('State of the service (optional)')}</summary>
  <p class="section-help">
    {t(
      'For an answer that changes from one call to the next: a task in progress, then finished. A service starts in the state "{0}"; its rules move it, and any change of the service puts it back there.',
      START,
    )}
  </p>
  <datalist id="rule-state-known">
    {#each known as state (state)}<option value={state}></option>{/each}
  </datalist>
  <div class="form-row">
    <div class="form-field">
      <label for="rule-only-in">{t('Only in the state')}</label>
      <input
        id="rule-only-in"
        type="text"
        maxlength="64"
        list="rule-state-known"
        bind:value={onlyIn}
        aria-describedby="rule-only-in-hint"
        data-testid="rule-form-only-in-input"
      />
      <span class="field-hint" id="rule-only-in-hint">{t('Empty: the rule answers in every state')}</span>
    </div>
    <div class="form-field">
      <label for="rule-go-to">{t('Then go to the state')}</label>
      <input
        id="rule-go-to"
        type="text"
        maxlength="64"
        list="rule-state-known"
        bind:value={goTo}
        aria-describedby="rule-go-to-hint"
        data-testid="rule-form-go-to-input"
      />
      <span class="field-hint" id="rule-go-to-hint">{t('Empty: the service stays in its state')}</span>
    </div>
    <div class="form-field">
      <label for="rule-after">{t('After how many answers')}</label>
      <input
        id="rule-after"
        type="number"
        min="1"
        step="1"
        bind:value={after}
        disabled={!goTo.trim()}
        aria-describedby="rule-after-hint"
        data-testid="rule-form-after-input"
      />
      <span class="field-hint" id="rule-after-hint">
        {t('Answers of this rule since the service entered its state')}
      </span>
    </div>
  </div>
</details>

<style>
  summary {
    cursor: pointer;
    font-weight: var(--weight-strong);
  }
</style>
