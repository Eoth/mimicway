<script>
  // One service of the list. Detailed, a full card: address, target, availability, rules, actions. Compact, one line:
  // the name on a button that unfolds the card (a disclosure), the state, the mock switch with its label and
  // "Configure". A folded card holds no availability badge, so that nothing is asked of its target. Unfolding checks
  // nothing either: the check is a click on the badge in both views, a decision kept from the detailed card, where no
  // check ever starts by itself; folding forgets its last result, as leaving the list does.
  import ToggleSwitch from './ToggleSwitch.svelte';
  import StatusBadge from './StatusBadge.svelte';
  import UrlHealthBadge from './UrlHealthBadge.svelte';
  import { buildServiceTestUrl } from '../service-url.js';
  import { t } from '../i18n.svelte.js';
  import { isServiceUnfolded, setServiceUnfolded } from '../service-view.svelte.js';

  let {
    service,
    groupCode = '',
    groupId = 'ungrouped',
    compact = false,
    onToggle = () => {},
    onSelect = () => {},
    onClone = () => {},
  } = $props();

  // Unique on the page: a service is named by its group and its name, and groupId is already reduced to safe
  // characters, as service names are.
  let panelId = $derived(`service-panel-${groupId}-${service.name}`);
  let unfolded = $derived(!compact || isServiceUnfolded(service.group_name, service.name));

  let testUrl = $derived(buildServiceTestUrl({ name: service.name, listenPath: service.listen_path, groupCode }));
</script>

<article
  class="service-card"
  class:compact
  class:mocked={service.is_mocked}
  aria-label={t('Service {0}', service.name)}
  data-testid="service-card-{service.name}"
>
  <div class="card-header">
    <div class="card-info">
      {#if compact}
        <h3 class="card-title">
          <button
            type="button"
            class="fold-button"
            aria-expanded={unfolded}
            aria-controls={panelId}
            onclick={() => setServiceUnfolded(service.group_name, service.name, !unfolded)}
            data-testid="service-card-fold-button-{service.name}"
          >
            <span class="fold-chevron" class:unfolded aria-hidden="true">&#9654;</span>
            {service.name}
          </button>
        </h3>
      {:else}
        <h3 class="card-title">{service.name}</h3>
      {/if}
      <StatusBadge active={service.is_mocked} />
    </div>
    <div class="card-controls">
      <ToggleSwitch
        label={t('Mock {0}', service.name)}
        name="mock-{service.name}"
        checked={service.is_mocked}
        onchange={(val) => onToggle(service.name, val, service.group_name)}
      />
      {#if compact}
        {@render configureButton()}
      {/if}
    </div>
  </div>
  {#if unfolded}
    <div class="card-body" id={panelId}>
      {@render details()}
    </div>
  {/if}
</article>

{#snippet configureButton()}
  <button
    type="button"
    class="btn btn-sm btn-primary"
    onclick={() => onSelect(service.name, service.group_name)}
    aria-label={t('Configure the service {0}', service.name)}
    data-testid="service-card-configure-button-{service.name}"
  >
    {t('Configure')}
  </button>
{/snippet}

{#snippet details()}
  <div class="card-details">
    <dl>
      <div class="detail-row">
        <dt>{t('Test URL')}</dt>
        <dd><code>{testUrl}</code></dd>
      </div>
      {#if service.real_target_url?.trim()}
        <div class="detail-row">
          <dt>{t('Target')}</dt>
          <dd><code>{service.real_target_url}</code></dd>
        </div>
        <div class="detail-row">
          <dt>{t('Availability')}</dt>
          <dd><UrlHealthBadge serviceName={service.name} groupName={service.group_name} /></dd>
        </div>
      {:else}
        <div class="detail-row">
          <dt>{t('Target')}</dt>
          <dd>{t('Purely mocked service (no target)')}</dd>
        </div>
      {/if}
      <div class="detail-row">
        <dt>{t('Rules')}</dt>
        <dd>{service.rules?.length ?? 0}</dd>
      </div>
    </dl>
  </div>
  <div class="card-actions">
    {#if !compact}
      {@render configureButton()}
    {/if}
    <button
      type="button"
      class="btn btn-sm btn-outline"
      onclick={() => onClone(service)}
      aria-label={t('Duplicate the service {0}', service.name)}
      title={t('Duplicate')}
      data-testid="service-card-clone-button-{service.name}"
    >
      &#10697;
    </button>
  </div>
{/snippet}

<style>
  .service-card {
    background: var(--color-surface);
    border: var(--line-thin) solid var(--color-border);
    border-left: var(--line-stem) solid var(--color-proxy);
    border-radius: var(--radius-m);
    padding: var(--space-4) var(--space-5);
  }

  /* The stem tells the mode down a long list: dashed for a mocked service, solid for one relayed to its target. */
  .service-card.mocked {
    border-left-style: dashed;
    border-left-color: var(--color-mock);
  }

  .card-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--space-3);
  }

  .card-info,
  .card-controls {
    display: flex;
    align-items: center;
    gap: var(--space-3);
  }

  .card-info {
    min-width: 0;
  }

  /* At narrow widths "Configure" goes under the switch rather than past the card. */
  .card-controls {
    flex-wrap: wrap;
  }

  /* Compact: one line per service, so that a group of fifteen holds in one screen. */
  .service-card.compact {
    padding: var(--space-0-5) var(--space-3);
  }

  .service-card.compact .card-header {
    gap: var(--space-1) var(--space-3);
  }

  .service-card.compact .card-title {
    font-size: var(--text-m);
    min-width: 0;
  }

  .fold-button {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    max-width: 100%;
    padding: var(--space-1) var(--space-1);
    background: none;
    border: none;
    border-radius: var(--radius-s);
    font: inherit;
    font-weight: var(--weight-strong);
    color: var(--color-text);
    cursor: pointer;
    text-align: left;
    overflow-wrap: anywhere;
  }

  .fold-button:hover {
    background: var(--color-hover);
  }

  .fold-chevron {
    font-size: var(--text-xs);
    color: var(--color-text-muted);
    flex-shrink: 0;
    transition: transform var(--duration-move) ease;
  }

  .fold-chevron.unfolded {
    transform: rotate(90deg);
  }

  .service-card.compact .card-body {
    padding-bottom: var(--space-2);
  }

  .card-title {
    margin: 0;
    font-size: var(--text-xl);
    font-weight: var(--weight-strong);
  }

  .card-details {
    margin-top: var(--space-3);
    padding-top: var(--space-3);
    border-top: var(--line-thin) solid var(--color-border);
  }

  dl {
    margin: 0;
  }

  .detail-row {
    display: flex;
    gap: var(--space-2);
    margin-bottom: var(--space-0-5);
    font-size: var(--text-m);
  }

  dt {
    font-weight: var(--weight-medium);
    color: var(--color-text-muted);
    /* Never narrower than its text, which the value beside it would cover. */
    flex: none;
    min-width: 6rem;
  }
  dd {
    overflow-wrap: anywhere;
    margin: 0;
    min-width: 0;
  }

  @media (max-width: 30rem) {
    .detail-row {
      flex-direction: column;
      gap: var(--space-0-5);
      margin-bottom: var(--space-2);
    }
  }

  code {
    font-size: var(--text-s);
    background: var(--color-bg);
    padding: var(--space-0-5) var(--space-1-5);
    border-radius: var(--radius-s);
  }

  .card-actions {
    margin-top: var(--space-3);
    padding-top: var(--space-3);
    border-top: var(--line-thin) solid var(--color-border);
  }
</style>
