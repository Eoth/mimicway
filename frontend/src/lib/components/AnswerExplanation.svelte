<script>
  // "Why this answer", in the details of a log line: the rule that answered and the conditions that decided, or, when
  // no rule did, the nearest one and what kept it from answering. The server computes the verdict from the request the
  // log kept and the rules of the service as they are now (src/engine/explanation.rs), when the user asks for it: this
  // component is loaded then. A report copies the same facts for a ticket (lib/copy-report.js).
  import { tick } from 'svelte';
  import { explainLine } from '../copy-report.js';
  import { t } from '../i18n.svelte.js';
  import { ruleSentence } from '../rule-sentence.js';
  import ReportCopy from './ReportCopy.svelte';
  import RuleVerdict from './RuleVerdict.svelte';

  let { log } = $props();

  let panel;

  // The dialog opens on another line with another component: the line does not change here.
  // svelte-ignore state_referenced_locally
  const explained = explainLine(log);
  // The window that holds the panel may end above it.
  const show = () => panel?.scrollIntoView?.({ block: 'nearest' });
  explained.then(tick).then(show, show);

  // The first thing that failed says why; the others are in the list.
  function verdict({ rule, outcome }) {
    if (log.collection) {
      return t(
        'No rule took this request: a collection of the service answered it. The nearest rule is "{0}".',
        rule.name,
      );
    }
    if (log.rule_matched) {
      if (outcome === 'failed') {
        return t('The rule "{0}" answered. It has changed since: it would not take this request now.', rule.name);
      }
      return t('The rule "{0}" answered: it is the first of the list that takes this request.', rule.name);
    }
    if (outcome === 'matched') {
      return t('No rule took this request. The rules have changed since: "{0}" would take it now.', rule.name);
    }
    if (outcome === 'unknown') {
      return t('No rule took this request. The nearest is "{0}"; the log does not keep all it reads.', rule.name);
    }
    return t('No rule took this request. The nearest is "{0}"; here is what kept it from answering.', rule.name);
  }
</script>

<section
  bind:this={panel}
  class="why"
  aria-label={t('Why this answer')}
  aria-live="polite"
  data-testid="answer-explanation"
  data-a11y-state="why"
>
  {#await explained}
    <p>{t('Loading...')}</p>
  {:then { request, explanation, path }}
    {#if !request}
      <p>{t('No rule was read: this call was relayed to the real service, whose answer this is.')}</p>
    {:else}
      {#if explanation}
        <p class="why-verdict" data-testid="answer-explanation-verdict">{verdict(explanation)}</p>
        <p class="why-rule">{ruleSentence(explanation.rule, path)}</p>
        <RuleVerdict {explanation} {path} {request} />
      {:else if log.rule_matched}
        <p>{t('The rule "{0}" answered. It was renamed or deleted since.', log.rule_matched)}</p>
      {:else}
        <p>
          {log.collection
            ? t('This service has no rule for this request: a collection of the service answered it.')
            : t('No rule took this request: this service has none.')}
        </p>
      {/if}
      <ReportCopy {log} {explained} />
    {/if}
  {:catch e}
    <p class="form-error" role="alert">{t('Error: {0}', e.message)}</p>
  {/await}
</section>

<style>
  .why {
    margin-top: var(--space-3);
    padding-top: var(--space-3);
    border-top: var(--line-thin) solid var(--color-border);
  }
  .why-verdict {
    font-weight: var(--weight-strong);
  }
  .why-rule {
    overflow-wrap: anywhere;
    font-size: var(--text-s);
  }
</style>
