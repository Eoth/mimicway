<script>
  // The situations of a group, once their section is open (GroupManager.svelte): a name, and the scenario of each rule
  // concerned.
  import { tick, untrack } from 'svelte';
  import { t, reasonOf, textOf } from '../i18n.svelte.js';
  import { choicesOf, fromField, refusalOf, toField } from '../situations.js';

  // `fields` belongs to the parent, null until it is made here, which `onRead` says. `onSave(situations)` may be refused.
  let { group, services = [], fields = $bindable(null), onRead = () => {}, onSave } = $props();

  untrack(() => {
    if (fields) return;
    fields = (group.situations ?? []).map(toField);
    onRead();
  });
  let refused = $state('');
  let block;

  async function focus(selector) {
    await tick();
    block?.querySelector(selector)?.focus();
  }
  function add() {
    fields.push(toField());
    focus(`#situation-name-${fields.length - 1}`);
  }
  function remove(at) {
    fields.splice(at, 1);
    focus('[data-testid="situation-add-button"]');
  }
  async function save(e) {
    e.preventDefault();
    refused = refusalOf(fields) ?? '';
    if (refused) return;
    try {
      await onSave($state.snapshot(fields).map(fromField));
    } catch (error) {
      refused = reasonOf(error);
    }
  }
</script>

<form
  bind:this={block}
  onsubmit={save}
  aria-label={t('Situations of the group {0}', group.name)}
  data-testid="situation-form"
>
  {#if refused}<div class="form-error" role="alert">{textOf(refused)}</div>{/if}
  {#each fields as field, at}
    {const choices = $derived(choicesOf(services, field))}
    <fieldset class="section">
      <legend>{t('Situation {0}', at + 1)}</legend>
      <div class="form-field">
        <label for="situation-name-{at}">{t('Name of the situation')}</label>
        <input
          id="situation-name-{at}"
          type="text"
          required
          maxlength="64"
          pattern="\s*[A-Za-z0-9._\-]+\s*"
          title={t('Letters, digits, dots, hyphens and underscores')}
          placeholder="bank-down"
          bind:value={field.name}
          data-testid="situation-name-{at}"
        />
      </div>
      {#each choices as { key, service, rule, names, lost }, k (key)}
        <div class="form-field">
          <label for="situation-{at}-rule-{k}">{service} / {rule}</label>
          <select
            id="situation-{at}-rule-{k}"
            value={field.chosen[key] ?? ''}
            onchange={(e) => (field.chosen[key] = e.currentTarget.value)}
            data-testid="situation-{at}-{service}-{rule}"
          >
            <option value="">{t('Usual response')}</option>
            {#each names as name}<option value={name}>{name}</option>{/each}
            {#if lost}<option value={lost}>{t('{0} (not there any more)', lost)}</option>{/if}
          </select>
        </div>
      {:else}
        <p class="field-hint">
          {t('No rule of this group has a scenario yet: write them in the form of the rules.')}
        </p>
      {/each}
      <button
        type="button"
        class="btn btn-outline btn-sm"
        onclick={() => remove(at)}
        data-testid="situation-remove-{at}"
      >
        {t('Remove the situation {0}', at + 1)}
      </button>
    </fieldset>
  {/each}
  <div class="actions">
    <button type="button" class="btn btn-outline btn-sm" onclick={add} data-testid="situation-add-button">
      {t('+ Situation')}
    </button>
    <button type="submit" class="btn btn-primary btn-sm" data-testid="situation-save-button">
      {t('Save the situations')}
    </button>
  </div>
</form>

<style>
  fieldset {
    margin-bottom: var(--space-3);
  }
  label {
    overflow-wrap: anywhere;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
</style>
