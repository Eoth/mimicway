<script>
  // The collections of a service in its form (src/server/collections.rs). The fields belong to the parent, which saves
  // them. Folded for the services that have none, most of them; the fields stay mounted, so that folding loses nothing.
  import { tick } from 'svelte';
  import { t } from '../i18n.svelte.js';

  // `fields`: `{ path, items }` for each collection, the items as text (lib/collections.js).
  let { fields = $bindable([]) } = $props();

  // svelte-ignore state_referenced_locally
  let open = $state(fields.length > 0);
  let block;

  const focus = async (selector) => {
    await tick();
    block?.querySelector(selector)?.focus();
  };
  function add() {
    fields.push({ path: '', items: '' });
    focus(`#collection-path-${fields.length - 1}`);
  }
  function remove(at) {
    fields.splice(at, 1);
    focus('[data-testid="service-form-collection-add-button"]');
  }
</script>

<!-- A field refused while folded: the browser can only say why on a field that is seen. -->
<details
  class="section"
  bind:this={block}
  bind:open
  oninvalidcapture={(e) => (e.currentTarget.open = true)}
  data-testid="service-form-collections"
>
  <summary>{t('Collections (optional)')}</summary>
  <p class="section-help">
    {t(
      'For an application that creates, reads, changes and deletes: the service keeps the items in memory and answers with no rule written. A rule of the service answers before them.',
    )}
  </p>
  {#each fields as field, at}
    <fieldset class="section collection">
      <legend>{t('Collection {0}', at + 1)}</legend>
      <div class="form-field">
        <label for="collection-path-{at}">{t('Path of an item')}</label>
        <input
          id="collection-path-{at}"
          type="text"
          required={field.items.trim() !== ''}
          bind:value={field.path}
          aria-describedby="collection-path-hint-{at}"
          data-testid="service-form-collection-path-{at}"
        />
        <span class="field-hint" id="collection-path-hint-{at}">
          {t('It ends with the name of the field that identifies an item, between braces: {0}', '/orders/{id}')}
        </span>
      </div>
      <div class="form-field">
        <label for="collection-items-{at}">{t('Items at the start (JSON list, optional)')}</label>
        <textarea
          id="collection-items-{at}"
          rows="6"
          spellcheck="false"
          bind:value={field.items}
          aria-describedby="collection-items-hint-{at}"
          data-testid="service-form-collection-items-{at}"></textarea>
        <span class="field-hint" id="collection-items-hint-{at}">
          {t('An item without identifier is given one. Any change of the service puts these items back.')}
        </span>
      </div>
      <button
        type="button"
        class="btn btn-outline btn-sm"
        onclick={() => remove(at)}
        data-testid="service-form-collection-remove-{at}"
      >
        {t('Remove the collection {0}', at + 1)}
      </button>
    </fieldset>
  {/each}
  <button type="button" class="btn btn-outline btn-sm" onclick={add} data-testid="service-form-collection-add-button">
    {t('+ Collection')}
  </button>
</details>

<style>
  summary {
    cursor: pointer;
    font-weight: var(--weight-strong);
  }
  .collection {
    margin-bottom: var(--space-3);
  }
  textarea {
    font-family: var(--font-code);
  }
</style>
