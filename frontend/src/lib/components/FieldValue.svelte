<script>
  // The source, value and pipe of a response field, shared by the four builders. XML attributes
  // have the same sources but no pipe, and keep a plain input for their fixed text.
  import TemplateTextInput from './TemplateTextInput.svelte';
  import { fakeKinds, valueSources } from '../template-help.js';
  import { t } from '../i18n.svelte.js';

  let { field, update, testPath, xml = false, pasted = false, attribute = '' } = $props();
  const prefix = $derived((xml ? 'xml' : 'json') + (pasted ? '-paste' : '') + '-builder' + (attribute ? '-attr' : ''));
  const name = $derived(xml ? field.tag : field.key);
  const valueLabel = $derived(
    attribute
      ? t('Value for the attribute {0} ({1})', field.name, attribute)
      : pasted
        ? t('Value for {0}', name)
        : t('Value'),
  );

  function placeholder(source) {
    // A script result is read one flat key deep, never through a nested path.
    if (source === 'script')
      return t('e.g. name (empty = the whole {{script}}; one level only: test the rule to see the keys)');
    if (source === 'xpath') return t('e.g. Envelope/Body/search/Id');
    if (pasted) return source === 'fixed' ? t('fixed value') : t('parameter name');
    if (source === 'body') return t('e.g. /user/name');
    if (xml) return t('value');
    if (source === 'path') return t('e.g. id');
    if (source === 'query') return t('e.g. page');
    if (source === 'header') return t('e.g. x-request-id');
    return t('e.g. active');
  }
</script>

<select
  value={field.source}
  onchange={(e) => update('source', e.target.value)}
  aria-label={attribute
    ? t('Source for the attribute {0} ({1})', field.name, attribute)
    : pasted
      ? t('Source for {0}', name)
      : xml
        ? t('Source')
        : t('Source of the value')}
  data-testid="{prefix}-source-select-{testPath}"
>
  {#each valueSources(xml, pasted) as [value, label]}<option {value}>{label}</option>{/each}
</select>
{#if field.source === 'fake'}
  <select
    value={field.value}
    onchange={(e) => update('value', e.target.value)}
    aria-label={attribute
      ? t('Fake data kind for the attribute {0} ({1})', field.name, attribute)
      : xml && pasted
        ? t('Fake data kind for {0}', name)
        : xml || pasted
          ? t('Kind of fake data')
          : t('Fake data kind')}
    data-testid="{prefix}-fake-select-{testPath}"
  >
    {#each fakeKinds as kind}<option value={kind}>{kind}</option>{/each}
  </select>
{:else if field.source === 'fixed' && !attribute}
  <TemplateTextInput
    value={field.value}
    onInput={(v) => update('value', v)}
    placeholder={placeholder(field.source)}
    ariaLabel={valueLabel}
    testid="{prefix}-value-input-{testPath}"
  />
{:else if ['fixed', 'path', 'query', 'header', 'body', 'xpath', 'script'].includes(field.source)}
  <input
    type="text"
    class={pasted ? 'paste-value' : 'value-input'}
    value={field.value}
    oninput={(e) => update('value', e.target.value)}
    placeholder={placeholder(field.source)}
    aria-label={valueLabel}
    data-testid="{prefix}-value-input-{testPath}"
  />
{/if}
{#if !attribute}
  <TemplateTextInput
    kind="pipe"
    value={field.pipe || ''}
    onInput={(v) => update('pipe', v)}
    placeholder={t('e.g. {0}', xml ? 'lower | first(5)' : 'first(9) | upper')}
    ariaLabel={pasted ? t('Transformation pipe for {0}', name) : xml ? t('Pipe') : t('Transformation pipe')}
    fixedValue={field.source === 'fixed' ? (field.value ?? '') : undefined}
    testid="{prefix}-pipe-input-{testPath}"
  />
{/if}

<style>
  select,
  input {
    padding: var(--space-1) var(--space-2);
    border: var(--line-thin) solid var(--color-control);
    border-radius: var(--radius-m);
    font-size: var(--text-s);
    background: var(--color-surface);
    color: var(--color-text);
  }
  /* Leave room for an XPath or JSON pointer on a line of its own. */
  .value-input {
    flex: 1 1 16rem;
    min-width: min(16rem, 100%);
  }
  .paste-value {
    border-color: var(--color-border);
    min-width: 8rem;
    flex: 1;
  }
</style>
