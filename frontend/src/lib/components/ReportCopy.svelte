<script>
  // "Copy a report" of a line of the log: the button, and what it says once pressed. The report holds what the panel
  // already `explained`, or else the rule `ruleName` alone, judged when the user asks.
  import { copyReport, explainLine } from '../copy-report.js';
  import { t } from '../i18n.svelte.js';

  let { log, explained = null, ruleName = null } = $props();

  let copied = $state(null);
  let error = $state('');

  async function copy() {
    const line = log;
    error = '';
    try {
      copied = await copyReport(line, await (explained ?? explainLine(line, ruleName)));
    } catch (e) {
      copied = null;
      error = e.message;
    }
  }
</script>

<button type="button" class="btn btn-sm btn-outline" onclick={copy} data-testid="report-copy-button">
  {t('Copy a report')}
</button>
{#if copied !== null}
  <p class="field-hint" role="status">
    {copied
      ? t('Report copied: paste it in a ticket. It is sent nowhere else.')
      : t('Copying is not available in this browser.')}
  </p>
{/if}
{#if error}<p class="form-error" role="alert">{t('Error: {0}', error)}</p>{/if}
