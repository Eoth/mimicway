<script>
  // What a rule says of a request, check by check: its address, then each of its conditions, held, failed, or beyond
  // what the log kept (src/engine/explanation.rs). Shared by the panel of a log line and by a report read back in the
  // rule tester.
  import { conditionLabel } from '../condition-labels.js';
  import { START } from '../rule-state.js';
  import { t } from '../i18n.svelte.js';

  // `path`: the path the rule answers. `request`: what was asked.
  let { explanation, path, request } = $props();

  const SIGNS = { matched: '✓', failed: '✗', unknown: '⚠' };
  const said = (verdict) =>
    ({ matched: t('Holds'), failed: t('Does not hold'), unknown: t('Cannot be checked') })[verdict];

  function found({ verdict, missing, found_value }) {
    if (missing === 'header_value') return t('the log does not keep the value of this header');
    if (missing === 'body') return t('the log kept only a part of the body');
    if (missing === 'table') return t('no such table here');
    if (verdict === 'matched') return '';
    return found_value === null ? t('not found in the request') : t('value found: {0}', found_value);
  }

  let address = $derived([
    {
      verdict: explanation.method_matches ? 'matched' : 'failed',
      label: t('Method {0}', explanation.rule.method),
      detail: explanation.method_matches ? '' : t('the request is a {0}', request.method),
    },
    {
      verdict: explanation.sub_path_matches ? 'matched' : 'failed',
      label: t('Path {0}', path),
      detail: explanation.sub_path_matches ? '' : t('the request asks for {0}', request.path),
    },
    ...(explanation.rule.state?.only_in
      ? [
          {
            verdict: explanation.state_matches ? 'matched' : 'failed',
            label: t('State "{0}"', explanation.rule.state.only_in),
            detail: explanation.state_matches ? '' : t('the service was in the state "{0}"', request.state ?? START),
          },
        ]
      : []),
  ]);
  const check = (c) => ({ verdict: c.verdict, label: conditionLabel(c.condition), detail: found(c), hint: c.hint });
</script>

{#snippet checks(items)}
  <ul class="checks">
    {#each items as { verdict, label, detail, hint }}
      <li class="check check-{verdict}">
        <span aria-hidden="true">{SIGNS[verdict]}</span>
        <span class="sr-only">{said(verdict)}</span>
        <span class="check-text">
          {label}{#if detail}<br /><span class="check-detail">{detail}</span>{/if}
          {#if hint}<br /><span class="check-detail">{hint}</span>{/if}
        </span>
      </li>
    {/each}
  </ul>
{/snippet}

<div data-testid="rule-verdict">
  {@render checks([...address, ...explanation.all_of.map(check)])}
  {#if explanation.any_of.length > 0}
    <p class="checks-title">{t('One of these is enough:')}</p>
    {@render checks(explanation.any_of.map(check))}
  {/if}
</div>

<style>
  .checks {
    list-style: none;
    padding: 0;
    margin: var(--space-2) 0;
    font-size: var(--text-s);
  }
  .check {
    display: flex;
    gap: var(--space-2);
    padding: var(--space-1) 0;
  }
  .check-failed {
    color: var(--color-danger-text);
    font-weight: var(--weight-strong);
  }
  .check-text {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .check-detail {
    font-weight: var(--weight-regular);
  }
  .checks-title {
    margin: var(--space-2) 0 0;
    font-size: var(--text-s);
  }
</style>
