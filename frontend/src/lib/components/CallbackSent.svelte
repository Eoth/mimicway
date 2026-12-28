<script>
  // What a line of the request log says of a callback: why nothing answered it, and the body it carried.
  import { t } from '../i18n.svelte.js';

  let { callback } = $props();

  function reason(failure) {
    switch (failure) {
      case 'bad_address':
        return t('Not sent: once the values of the request are in it, its address is not one of HTTP or HTTPS.');
      case 'too_large':
        return t('Not sent: it is larger than 1 MiB.');
      case 'too_many':
        return t('Not sent: too many callbacks wait to be sent.');
      case 'chain':
        return t('Not sent: the request it answers is itself the callback of a callback, three times over.');
      case 'refused_target':
        return t('Not sent: this server may not call this address (PROXY_ALLOWED_TARGETS, or a reserved address).');
      case 'unreachable':
        return t('Nothing answers at this address.');
      case 'timeout':
        return t('No answer in time.');
      default:
        return t('The call failed.');
    }
  }
</script>

{#if callback.failure}
  <p class="form-error" data-testid="request-log-callback-failure">
    {reason(callback.failure)}
    {callback.detail ?? ''}
  </p>
{/if}
{#if callback.body}
  <h4>{t('Body sent')}</h4>
  <!-- A text taller than its box scrolls: focusable, so that the keyboard can scroll it too (WCAG 2.1.1). -->
  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <pre tabindex="0" aria-label={t('Body sent')} data-testid="request-log-callback-body">{callback.body}</pre>
  {#if callback.body_truncated}<p class="field-hint">{t('The log keeps its start only.')}</p>{/if}
{/if}

<style>
  pre {
    max-height: 16rem;
    margin: 0;
    overflow: auto;
    font-family: var(--font-code);
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }
</style>
