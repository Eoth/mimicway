<script>
  // Creates a service from the description of an API: the server reads the document into a draft, the user leaves out
  // the rules they do not want, and the form of any new service gives it its name, its group and its target. Nothing
  // exists until that form is sent.
  import { tick, untrack } from 'svelte';
  import { readDescription, readText } from '../api-description.js';
  import { t, tCount, say, textOf, reasonOf, getLocale } from '../i18n.svelte.js';
  import FormField from './FormField.svelte';
  import ServiceForm from './ServiceForm.svelte';

  let { existingNames = [], availableGroups = [], onSave = () => {}, onCancel = () => {} } = $props();

  let text = $state('');
  // The files chosen together, when there are several: the text of one is shown instead, for the user to correct.
  let chosen = $state.raw([]);
  let reading = $state(false);
  let error = $state('');
  // What the server read, never changed here: the rules left out are the indexes in `leftOut`.
  let draft = $state.raw(null);
  let leftOut = $state.raw(new Set());
  // What could not be taken, in the words of the server: asked again when the interface changes language.
  let remarks = $state.raw({ skipped: [], skipped_more: 0, locale: '' });
  let source = [];
  let draftTitle = $state(null);
  // The answer to an older document must not replace the one asked last.
  let asked = 0;

  let rules = $derived(draft?.service.rules ?? []);
  // Without the rules that give the WSDL, a request for it goes to the real service again.
  const givesWsdl = ({ conditions }) => conditions.any_of.some(({ source }) => source.key === 'wsdl');
  let service = $derived.by(() => {
    if (!draft) return null;
    const kept = rules.filter((_, i) => !leftOut.has(i));
    const wsdl_mode = kept.some(givesWsdl) ? draft.service.wsdl_mode : 'auto';
    return { ...draft.service, wsdl_mode, rules: kept };
  });
  let notTaken = $derived(remarks.skipped.length + remarks.skipped_more);

  async function read(files) {
    const turn = ++asked;
    const locale = getLocale();
    error = '';
    draft = null;
    reading = true;
    try {
      const answer = await readDescription(files);
      if (turn !== asked) return;
      leftOut = new Set();
      remarks = { ...answer, locale };
      source = files;
      draft = answer;
      await tick();
      draftTitle?.focus();
    } catch (e) {
      if (turn === asked) error = reasonOf(e);
    } finally {
      if (turn === asked) reading = false;
    }
  }

  async function translateRemarks(locale) {
    const turn = asked;
    try {
      const answer = await readDescription(source);
      if (turn === asked && locale === getLocale()) remarks = { ...answer, locale };
    } catch {
      // The remarks stay in the language they were written in.
    }
  }
  $effect(() => {
    const locale = getLocale();
    untrack(() => {
      if (draft && remarks.locale !== locale) translateRemarks(locale);
    });
  });

  async function handleFile(e) {
    const picked = [...(e.target.files ?? [])];
    if (picked.length === 0) return;
    const turn = ++asked;
    const files = await Promise.all(picked.map(async (file) => ({ name: file.name, text: await readText(file) })));
    if (turn !== asked) return;
    chosen = files.length > 1 ? files : [];
    text = files.length > 1 ? '' : files[0].text;
    await read(files);
  }

  function handleSubmit(e) {
    e.preventDefault();
    if (text.trim()) {
      chosen = [];
      read([{ name: '', text }]);
    } else if (chosen.length) {
      read(chosen);
    } else {
      error = say('Choose a file or paste the text of a document.');
    }
  }

  function keep(index, kept) {
    const next = new Set(leftOut);
    if (kept) next.delete(index);
    else next.add(index);
    leftOut = next;
  }
</script>

<section class="importer">
  <h2>{t('Create a service from an API description')}</h2>
  <form
    class="importer-source"
    onsubmit={handleSubmit}
    aria-label={t('API description')}
    data-testid="api-importer-source"
  >
    <p class="field-hint">
      {t(
        'An OpenAPI 3 or Swagger 2 document, in JSON or YAML, or a WSDL 1.1 with the files it imports, chosen together. Reading them creates nothing and follows no link: a file that is missing is named.',
      )}
    </p>
    {#if error}
      <div class="form-error" role="alert" data-testid="api-importer-error">{textOf(error)}</div>
    {/if}
    <FormField id="importer-file" label={t('File, or files')}>
      {#snippet children({ id })}
        <input
          {id}
          type="file"
          multiple
          accept=".json,.yaml,.yml,.wsdl,.xsd,.xml,application/json,text/xml,application/xml"
          onchange={handleFile}
          data-testid="api-importer-file"
        />
      {/snippet}
    </FormField>
    {#if chosen.length}
      <p class="importer-files" data-testid="api-importer-files">
        {t('Read together: {0}', chosen.map((file) => file.name).join(', '))}
      </p>
    {/if}
    <FormField id="importer-text" label={t('Or its text')}>
      {#snippet children({ id })}
        <textarea
          {id}
          class="importer-text"
          rows="8"
          spellcheck="false"
          bind:value={text}
          data-testid="api-importer-text"></textarea>
      {/snippet}
    </FormField>
    <div class="form-actions">
      <button type="submit" class="btn btn-primary" disabled={reading} data-testid="api-importer-read-button">
        {reading ? t('Reading...') : t('Read the document')}
      </button>
      {#if !draft}
        <button type="button" class="btn btn-secondary" onclick={onCancel} data-testid="api-importer-cancel-button">
          {t('Cancel')}
        </button>
      {/if}
    </div>
  </form>

  {#if draft}
    <div class="importer-draft" data-a11y-state="draft" data-testid="api-importer-draft">
      <h3 tabindex="-1" bind:this={draftTitle}>
        {tCount(rules.length, '{0} rule read in the document', '{0} rules read in the document')}
      </h3>
      <fieldset class="importer-rules">
        <legend>{t('Rules to create')}</legend>
        <p class="importer-count" role="status" data-testid="api-importer-count">
          {t('{0} of {1} chosen', rules.length - leftOut.size, rules.length)}
        </p>
        <div class="importer-choice">
          <button
            type="button"
            class="btn btn-sm btn-outline"
            onclick={() => (leftOut = new Set())}
            data-testid="api-importer-all-button"
          >
            {t('Choose all')}
          </button>
          <button
            type="button"
            class="btn btn-sm btn-outline"
            onclick={() => (leftOut = new Set(rules.keys()))}
            data-testid="api-importer-none-button"
          >
            {t('Choose none')}
          </button>
        </div>
        <ul class="importer-list">
          {#each rules as rule, i (i)}
            <li>
              <label>
                <input
                  type="checkbox"
                  checked={!leftOut.has(i)}
                  onchange={(e) => keep(i, e.currentTarget.checked)}
                  data-testid="api-importer-rule-{i}"
                />
                <code>{rule.name}</code>
              </label>
            </li>
          {/each}
        </ul>
      </fieldset>
      {#if notTaken}
        <details class="callout callout-warning importer-remarks" data-testid="api-importer-skipped">
          <summary>
            {tCount(notTaken, '{0} remark on what could not be taken', '{0} remarks on what could not be taken')}
          </summary>
          <ul class="callout-list importer-places">
            {#each remarks.skipped as skipped, i (i)}
              <li><code>{skipped.place}</code> {skipped.reason}</li>
            {/each}
          </ul>
          {#if remarks.skipped_more}
            <p>{t('And {0} more.', remarks.skipped_more)}</p>
          {/if}
        </details>
      {/if}
      {#key draft}
        <ServiceForm {service} {existingNames} {availableGroups} {onSave} {onCancel} />
      {/key}
    </div>
  {/if}
</section>

<style>
  .importer,
  .importer-draft {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
  }
  .importer h2,
  .importer h3 {
    margin: 0;
  }
  .importer-source {
    background: var(--color-surface);
    border: var(--line-thin) solid var(--color-border);
    border-radius: var(--radius-m);
    padding: var(--space-6);
  }
  .importer-files {
    margin: 0;
    font-size: var(--text-s);
    overflow-wrap: anywhere;
  }
  .importer-text {
    font-family: var(--font-code);
    resize: vertical;
  }
  .importer-rules {
    margin: 0;
    min-width: 0;
    border: var(--line-thin) solid var(--color-border);
    border-radius: var(--radius-m);
    background: var(--color-surface);
    padding: var(--space-2) var(--space-4) var(--space-4);
  }
  .importer-rules legend {
    padding: 0 var(--space-1);
    font-weight: var(--weight-strong);
  }
  .importer-count {
    margin: 0 0 var(--space-2);
    font-size: var(--text-s);
  }
  .importer-choice {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    margin-bottom: var(--space-3);
  }
  .importer-list {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .importer-list label {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-height: 1.75rem;
  }
  .importer-list code {
    overflow-wrap: anywhere;
  }
  .importer-remarks {
    margin: 0;
  }
  .importer-remarks summary {
    cursor: pointer;
  }
  .importer-places {
    margin-top: var(--space-2);
  }
</style>
