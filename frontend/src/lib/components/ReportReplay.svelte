<script>
  // A problem report pasted from a ticket (lib/problem-report.js), replayed: the rule it holds judged again on the
  // request it holds, by the server, as the panel that wrote it did. Nothing of this instance is read nor changed.
  import { explainAnswer } from '../api.js';
  import { t } from '../i18n.svelte.js';
  import { readReport } from '../problem-report.js';
  import { ruleSentence } from '../rule-sentence.js';
  import FormField from './FormField.svelte';
  import RuleVerdict from './RuleVerdict.svelte';

  let text = $state('');
  let report = $derived(text.trim() ? readReport(text) : null);

  async function replay({ rule, request }) {
    const { explanation } = await explainAnswer({ rules: [rule], answered: rule.name, request });
    return explanation;
  }

  function verdict(outcome) {
    if (outcome === 'matched') return t('✓ This rule would match this request');
    if (outcome === 'failed') return t('✗ This rule would not match this request');
    return t('⚠ The log did not keep all this rule reads: nobody can tell from this report');
  }
</script>

<div data-testid="report-replay" data-a11y-state="report">
  <FormField
    id="report-replay-text"
    label={t('Report')}
    hint={t('Paste the whole text copied from "Why this answer", in the request log')}
  >
    {#snippet children({ id, describedBy })}
      <textarea {id} rows="4" bind:value={text} aria-describedby={describedBy} data-testid="report-replay-input"
      ></textarea>
    {/snippet}
  </FormField>

  <div aria-live="polite">
    {#if text.trim() && !report}
      <p class="form-error" data-testid="report-replay-error">
        {t('This text holds no report: paste it whole, its last line included.')}
      </p>
    {:else if report && !report.rule}
      <p>{t('This report holds no rule: {0} {1} found none.', report.request.method, report.request.path ?? '')}</p>
    {:else if report}
      {#await replay(report) then explanation}
        <p class="replay-verdict" data-testid="report-replay-verdict">{verdict(explanation.outcome)}</p>
        <p>
          {t('Request: {0} {1}', report.request.method, report.request.path ?? '')}<br />
          {t('Rule: {0}', explanation.rule.name)}<br />
          {ruleSentence(explanation.rule, explanation.rule.sub_path ?? '*')}
        </p>
        <RuleVerdict {explanation} path={explanation.rule.sub_path ?? '*'} request={report.request} />
      {:catch e}
        <p class="form-error" role="alert">{t('Error: {0}', e.message)}</p>
      {/await}
    {/if}
  </div>
</div>

<style>
  .replay-verdict {
    font-weight: var(--weight-strong);
  }
</style>
