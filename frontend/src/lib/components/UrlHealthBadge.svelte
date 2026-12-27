<script>
  import { pingService } from '../api.js';
  import { t, textOf, reasonOf } from '../i18n.svelte.js';

  // PING_TTL_MS of src/server/ping.rs, repeated here rather than read from the server: a display constant is not worth
  // a request of its own. UrlHealthBadge.test.js fails when the two differ.
  const PING_TTL_MS = 120_000;

  let { serviceName, groupName = null } = $props();

  let status = $state(null);
  let loading = $state(false);
  let error = $state('');
  let isExpired = $state(false);

  // A cached result may already be partway through its lifetime. Only its expiry changes the display.
  $effect(() => {
    if (!status) return;
    const deadline = status.checked_at + PING_TTL_MS;
    let timer;
    function schedule() {
      clearTimeout(timer);
      const remaining = deadline - Date.now();
      isExpired = remaining <= 0;
      if (remaining <= 0) document.removeEventListener('visibilitychange', schedule);
      else if (!document.hidden) timer = setTimeout(schedule, remaining);
    }
    document.addEventListener('visibilitychange', schedule);
    schedule();
    return () => {
      clearTimeout(timer);
      document.removeEventListener('visibilitychange', schedule);
    };
  });

  async function handleTest() {
    loading = true;
    error = '';
    try {
      status = await pingService(serviceName, groupName);
    } catch (e) {
      error = reasonOf(e);
    } finally {
      loading = false;
    }
  }

  let state = $derived(() => {
    if (loading) return 'testing';
    if (!status) return 'unknown';
    if (isExpired) return 'expired';
    if (status.refused) return 'refused';
    return status.reachable ? 'reachable' : 'unreachable';
  });

  function label(current) {
    switch (current) {
      case 'testing':
        return t('Testing...');
      case 'expired':
        return t('Expired');
      case 'reachable':
        return t('Reachable');
      case 'unreachable':
        return t('Unreachable');
      case 'refused':
        return t('Refused');
      default:
        return t('Not tested');
    }
  }
</script>

<div class="url-health">
  <span
    class="badge badge-pill badge-{state()}"
    role="status"
    aria-live="polite"
    data-testid="url-health-badge-status-{serviceName}"
  >
    {label(state())}
  </span>
  <button
    type="button"
    class="btn btn-sm btn-outline"
    onclick={handleTest}
    disabled={loading}
    data-testid="url-health-badge-test-button-{serviceName}"
  >
    {t('Test the target (network only)')}
  </button>
  {#if error}
    <span class="ping-error" role="alert" data-testid="url-health-badge-error-{serviceName}">{textOf(error)}</span>
  {/if}
  {#if status && !isExpired && status.refused}
    <p class="ping-warning" role="alert" data-testid="url-health-badge-refused-{serviceName}">
      {t('Mimicway relays nothing to this target, and did not try to reach it.')}
      {status.error}
    </p>
  {:else if status && !isExpired && !status.reachable}
    <p class="ping-warning" role="alert" data-testid="url-health-badge-warning-{serviceName}">
      {t(
        'Only the mock mode can be used for this service while its target is unreachable (network test only: a TCP connection, no application call).',
      )}
    </p>
  {/if}
</div>

<style>
  .url-health {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    flex-wrap: wrap;
  }

  .ping-error {
    font-size: var(--text-s);
    color: var(--color-danger);
  }

  .ping-warning {
    flex-basis: 100%;
    margin: 0;
    font-size: var(--text-s);
    color: var(--color-danger);
  }
</style>
