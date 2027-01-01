<script>
  // The request log: the latest calls the server handled (src/server/request_log.rs), most recent first, filtered on
  // the page, and one call's details in a dialog. Each call is a line that wraps at narrow widths, laid out like the
  // observed calls (ObservedCalls.svelte): long values cut, whole in the details, and the details button always in
  // view, down to 320 CSS pixels. The filters live in lib/log-filters.svelte.js, kept while the page stays open.
  import { clearLogs, getLogs } from '../api.js';
  import ConfirmDialog from './ConfirmDialog.svelte';
  import { whatWasDone } from '../collections.js';
  import { faultText } from '../faults.js';
  import { HTTP_METHODS } from '../http-methods.js';
  import { formatDateTimePrecise } from '../format-date.js';
  import { reasonOf, say, t, tCount } from '../i18n.svelte.js';
  import { requestLogFilters as filters, activeFilterCount, clearFilters } from '../log-filters.svelte.js';

  let {
    // Opens the rule form of a service, filled from a request that no rule took.
    onCreateRule = () => {},
    onNotify = () => {},
  } = $props();

  let logs = $state([]);
  let clearing = $state(false);
  let loading = $state(true);
  let detailLog = $state(null);
  // The drawing of the calls of one action, loaded when it is asked for.
  let sequence = $state(null);
  let drawn = $state({ pause: 1000, chosen: '' });

  async function refresh() {
    loading = true;
    try {
      logs = await getLogs(200);
    } catch (e) {
      logs = [];
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    refresh();
  });

  async function clear() {
    clearing = false;
    try {
      await clearLogs();
    } catch (e) {
      onNotify(say('Error: {0}', reasonOf(e)), 'error');
    }
    await refresh();
  }

  const isFine = ({ status, fault, callback }) => status < 400 && !fault && !callback?.failure;

  // A service is named by its group and its name: two groups may hold services of the same name. The filter keeps
  // the pair as a key; a service kept in the filter stays offered after its calls left the log, so that the filter can
  // be seen and changed.
  function serviceKey(group, name) {
    return JSON.stringify([group ?? null, name]);
  }
  function serviceLabel(group, name) {
    return group ? t('{0} ({1})', name, group) : name;
  }
  let serviceOptions = $derived.by(() => {
    const byKey = new Map();
    for (const l of logs) byKey.set(serviceKey(l.group_name, l.service_name), [l.group_name ?? null, l.service_name]);
    if (filters.service && !byKey.has(filters.service)) byKey.set(filters.service, JSON.parse(filters.service));
    return [...byKey]
      .map(([key, [group, name]]) => ({ key, label: serviceLabel(group, name) }))
      .sort((a, b) => a.label.localeCompare(b.label));
  });

  let filteredLogs = $derived(() => {
    const now = Date.now();
    return logs.filter((l) => {
      if (filters.service && serviceKey(l.group_name, l.service_name) !== filters.service) return false;
      if (filters.mode && l.mode !== filters.mode) return false;

      if (filters.status) {
        const s = l.status;
        if (filters.status === '2xx' && (s < 200 || s >= 300)) return false;
        if (filters.status === '3xx' && (s < 300 || s >= 400)) return false;
        if (filters.status === '4xx' && (s < 400 || s >= 500)) return false;
        if (filters.status === '5xx' && s < 500) return false;
        if (filters.status === 'cut' && !l.fault) return false;
      }

      if (filters.text && !l.path.toLowerCase().includes(filters.text.toLowerCase())) return false;

      if (filters.time) {
        const age = now - l.timestamp;
        if (filters.time === '1m' && age > 60_000) return false;
        if (filters.time === '5m' && age > 300_000) return false;
        if (filters.time === '1h' && age > 3_600_000) return false;
      }

      return true;
    });
  });

  let activeFilters = $derived(activeFilterCount(filters));

  function modeBadge(mode) {
    if (mode === 'mock' || mode === 'collection') return 'badge-mock';
    if (mode === 'proxy' || mode === 'callback') return 'badge-proxy';
    return 'badge-error';
  }

  // A stream of events is logged once, when it opens, and its entry fills as it sends (StreamProgress in
  // src/server/request_log.rs): the panel shows how far it got when the log was read.
  function streamOutcome(outcome) {
    if (outcome === 'ended') return t('ended after its last event');
    if (outcome === 'cut') return t('cut by its rule');
    if (outcome === 'client-gone') return t('left by the client before the end');
    return t('still open');
  }

  // The panel that says why this answer, loaded and computed when it is asked for.
  let explaining = $state(null);

  function openDetail(log) {
    detailLog = log;
    explaining = null;
  }
  function closeDetail() {
    detailLog = null;
    explaining = null;
  }
  function handleKeydown(e) {
    if (e.key === 'Escape') closeDetail();
  }
  function handleBackdrop(e) {
    if (e.target === e.currentTarget) closeDetail();
  }
</script>

<section class="log-section" aria-label={t('Request log')}>
  <div class="log-header">
    <h2>{t('Request log')}</h2>
    <div class="log-controls">
      <button
        type="button"
        class="btn btn-sm btn-outline"
        aria-expanded={!!sequence}
        onclick={() => (sequence = sequence ? null : import('./CallSequence.svelte'))}
        data-testid="request-log-sequence-button"
      >
        {t('Draw the calls')}
      </button>
      <button type="button" class="btn btn-sm btn-outline" onclick={refresh} data-testid="request-log-refresh-button">
        {t('Refresh')}
      </button>
      <button
        type="button"
        class="btn btn-sm btn-outline"
        onclick={() => (clearing = true)}
        data-testid="request-log-clear-button"
      >
        {t('Clear the log')}
      </button>
    </div>
  </div>

  <div class="filters-bar">
    {#if serviceOptions.length > 1 || filters.service}
      <select
        class="filter-select"
        bind:value={filters.service}
        aria-label={t('Filter by service')}
        data-testid="request-log-filter-service"
      >
        <option value="">{t('All services')}</option>
        {#each serviceOptions as option (option.key)}
          <option value={option.key}>{option.label}</option>
        {/each}
      </select>
    {/if}

    <select
      class="filter-select"
      bind:value={filters.mode}
      aria-label={t('Filter by mode')}
      data-testid="request-log-filter-mode"
    >
      <option value="">{t('All modes')}</option>
      <option value="mock">{t('Mock')}</option>
      <option value="proxy">{t('Proxy')}</option>
      <option value="collection">{t('Collection')}</option>
      <option value="callback">{t('Callback')}</option>
      <option value="no-rule">{t('No rule')}</option>
      <option value="refused">{t('Refused before the rules')}</option>
      <option value="abandoned">{t('Left without an answer')}</option>
    </select>

    <select
      class="filter-select"
      bind:value={filters.status}
      aria-label={t('Filter by HTTP status')}
      data-testid="request-log-filter-status"
    >
      <option value="">{t('All statuses')}</option>
      <option value="2xx">{t('2xx (success)')}</option>
      <option value="3xx">{t('3xx (redirection)')}</option>
      <option value="4xx">{t('4xx (client error)')}</option>
      <option value="5xx">{t('5xx (server error)')}</option>
      <option value="cut">{t('Connection closed by a rule')}</option>
    </select>

    <select
      class="filter-select"
      bind:value={filters.time}
      aria-label={t('Filter by period')}
      data-testid="request-log-filter-time"
    >
      <option value="">{t('Any time')}</option>
      <option value="1m">{t('Last minute')}</option>
      <option value="5m">{t('Last 5 minutes')}</option>
      <option value="1h">{t('Last hour')}</option>
    </select>

    <input
      type="text"
      class="filter-search"
      bind:value={filters.text}
      placeholder={t('Search a path...')}
      aria-label={t('Text search in the path')}
      data-testid="request-log-filter-search"
    />

    {#if activeFilters > 0}
      <button
        type="button"
        class="btn btn-sm btn-outline btn-clear"
        onclick={() => clearFilters(filters)}
        title={t('Clear every filter')}
        data-testid="request-log-clear-filters-button"
      >
        {t('Clear ({0})', activeFilters)}
      </button>
    {/if}
  </div>

  {#if loading}
    <p class="loading">{t('Loading...')}</p>
  {:else if filteredLogs().length === 0}
    <p class="empty">
      {#if activeFilters > 0}
        {t('No request matches the filters.')}
      {:else}
        {t('No request intercepted yet.')}
      {/if}
    </p>
  {:else}
    <p class="result-count">
      {activeFilters > 0
        ? tCount(filteredLogs().length, '{0} request (filtered)', '{0} requests (filtered)')
        : tCount(filteredLogs().length, '{0} request', '{0} requests')}
    </p>
    {#if sequence}
      {#await sequence then { default: CallSequence }}
        <CallSequence
          logs={filteredLogs()}
          nameOf={(log) => serviceLabel(log.group_name, log.service_name)}
          bind:pause={drawn.pause}
          bind:chosen={drawn.chosen}
        />
      {:catch e}
        <p class="form-error" role="alert">{t('Error: {0}', e.message)}</p>
      {/await}
    {/if}
    <ul class="log-list" aria-label={t('Latest requests')}>
      {#each filteredLogs() as log, idx}
        <li class="log-entry" data-testid="request-log-row-{idx}">
          <!-- Each value is named for screen readers, as a column header named it. -->
          <span class="sr-only">{t('Date/time')}</span>
          <span class="entry-time">{formatDateTimePrecise(log.timestamp)}</span>
          <span class="sr-only">{t('Service')}</span>
          <strong class="entry-service cut" title={serviceLabel(log.group_name, log.service_name)}>
            {serviceLabel(log.group_name, log.service_name)}
          </strong>
          <span class="sr-only">{t('Method')}</span>
          <span class="entry-method"><span class="method-badge" data-method={log.method}>{log.method}</span></span>
          <span class="sr-only">{t('Path')}</span>
          <code class="entry-path cut" title={log.path}>{log.path}</code>
          <span class="sr-only">{t('Mode')}</span>
          <span class="entry-mode"><span class="badge {modeBadge(log.mode)}">{log.mode}</span></span>
          {#if log.mode === 'no-rule' && HTTP_METHODS.includes(log.method)}
            <span class="entry-detail">
              <button
                type="button"
                class="btn btn-sm btn-outline"
                onclick={() => onCreateRule(log)}
                aria-label={t('Create a rule for {0}', `${log.method} ${log.path}`)}
                data-testid="request-log-create-rule-button-{idx}"
              >
                {t('Create a rule')}
              </button>
            </span>
          {:else}
            {const did = $derived(
              log.collection
                ? whatWasDone(log.collection)
                : (!log.callback && log.rule_matched) || log.target_url || '-',
            )}
            <span class="entry-detail cut" translate={log.collection ? undefined : 'no'} title={did}>
              <span class="sr-only">{t('Rule / target')}</span>
              <span>{did}{log.captured?.state ? ` [${log.captured.state}]` : ''}</span>
            </span>
          {/if}
          <span class={['status', { 'status-ok': isFine(log), 'status-err': !isFine(log) }]}>
            <span class="sr-only">{t('Status')}</span> <span>{log.status || '—'}</span>
          </span>
          <button
            type="button"
            class="btn-detail"
            onclick={() => openDetail(log)}
            aria-label={t('Show the details of the request {0}', log.path)}
            title={t('Details')}
            data-testid="request-log-detail-button-{idx}"
          >
            &#8942;
          </button>
        </li>
      {/each}
    </ul>
  {/if}
</section>

<ConfirmDialog
  open={clearing}
  title={t('Clear the log')}
  message={t(
    'Forget the requests of all your services, whatever the filters, and how many each rule took? The other users of these services lose them too.',
  )}
  confirmLabel={t('Yes, clear')}
  onConfirm={clear}
  onCancel={() => (clearing = false)}
/>

{#if detailLog}
  <!-- The dialog itself only listens for Escape and for a click on its backdrop; its buttons are the controls. -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div
    class="modal-overlay"
    role="dialog"
    aria-modal="true"
    aria-label={t('Request details')}
    tabindex="-1"
    onkeydown={handleKeydown}
    onclick={handleBackdrop}
    data-testid="request-log-detail-modal"
  >
    <div class="modal-content" role="document">
      <div class="modal-header">
        <h3>{t('Request details')}</h3>
        <button
          type="button"
          class="btn-close"
          onclick={closeDetail}
          aria-label={t('Close')}
          data-testid="request-log-detail-modal-close-button"
        >
          &#10005;
        </button>
      </div>
      <dl class="detail-list">
        <div class="detail-row">
          <dt>{t('Date/time')}</dt>
          <dd>{formatDateTimePrecise(detailLog.timestamp)}</dd>
        </div>
        <div class="detail-row">
          <dt>{t('Service')}</dt>
          <dd>{serviceLabel(detailLog.group_name, detailLog.service_name)}</dd>
        </div>
        <div class="detail-row">
          <dt>{t('Method')}</dt>
          <dd><span class="method-badge" data-method={detailLog.method}>{detailLog.method}</span></dd>
        </div>
        <div class="detail-row">
          <dt>{t('Path')}</dt>
          <dd class="dd-mono">{detailLog.path}</dd>
        </div>
        <div class="detail-row">
          <dt>{t('Mode')}</dt>
          <dd><span class="badge {modeBadge(detailLog.mode)}">{detailLog.mode}</span></dd>
        </div>
        {#if detailLog.rule_matched}
          <div class="detail-row">
            <dt>{t('Matched rule')}</dt>
            <dd class="dd-mono">{detailLog.rule_matched}</dd>
          </div>
        {/if}
        {#if detailLog.fault}
          <div class="detail-row">
            <dt>{t('Chaos mode')}</dt>
            <dd data-testid="request-log-fault">{faultText(detailLog.fault)}</dd>
          </div>
        {/if}
        {#if detailLog.scenario}
          <div class="detail-row">
            <dt>{t('Scenario')}</dt>
            <dd class="dd-mono" data-testid="request-log-scenario">
              {detailLog.situation
                ? t('{0}, of the situation {1}', detailLog.scenario, detailLog.situation)
                : detailLog.scenario}
            </dd>
          </div>
        {/if}
        {#if detailLog.collection}
          <div class="detail-row">
            <dt>{t('Collection')}</dt>
            <dd class="dd-mono">{whatWasDone(detailLog.collection)}</dd>
          </div>
        {/if}
        {#if detailLog.captured?.state}
          <div class="detail-row">
            <dt>{t('State of the service')}</dt>
            <dd class="dd-mono" data-testid="request-log-state">{detailLog.captured.state}</dd>
          </div>
        {/if}
        {#if detailLog.target_url}
          <div class="detail-row">
            <dt>{t('Target URL')}</dt>
            <dd class="dd-mono dd-break">{detailLog.target_url}</dd>
          </div>
        {/if}
        <div class="detail-row">
          <dt>{t('Status')}</dt>
          <dd>
            <span class={['status', { 'status-ok': isFine(detailLog), 'status-err': !isFine(detailLog) }]}>
              {detailLog.status || '—'}
            </span>
          </dd>
        </div>
        {#if detailLog.stream}
          <div class="detail-row">
            <dt>{t('Event stream')}</dt>
            <dd data-testid="request-log-detail-stream">
              {t(
                '{0} of {1} events sent, {2}',
                detailLog.stream.sent_count,
                detailLog.stream.planned,
                streamOutcome(detailLog.stream.outcome),
              )}
            </dd>
          </div>
        {/if}
      </dl>
      {#if detailLog.stream?.sent?.length > 0}
        <!-- A list taller than its box scrolls: focusable, so that the keyboard can scroll it too (WCAG 2.1.1). -->
        <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
        <ol
          class="sent-events"
          tabindex="0"
          aria-label={t('Events sent')}
          data-testid="request-log-detail-stream-events"
        >
          {#each detailLog.stream.sent as sent}
            <li>
              {#if sent.event}<code class="dd-mono">{sent.event}</code>{/if}
              <pre class="dd-mono dd-break">{sent.data}</pre>
            </li>
          {/each}
        </ol>
        {#if detailLog.stream.sent_truncated}
          <p class="field-hint">{t('The next events are counted but not kept: their data would fill the log.')}</p>
        {/if}
      {/if}
      {#if detailLog.callback}
        {#await import('./CallbackSent.svelte') then { default: CallbackSent }}
          <CallbackSent callback={detailLog.callback} />
        {/await}
      {/if}
      {#if explaining}
        {#await explaining then { default: AnswerExplanation }}
          <AnswerExplanation log={detailLog} />
        {:catch e}
          <p class="form-error" role="alert">{t('Error: {0}', e.message)}</p>
        {/await}
      {/if}
      <div class="modal-footer">
        {#if !explaining && !detailLog.callback}
          <button
            type="button"
            class="btn btn-sm btn-primary"
            onclick={() => (explaining = import('./AnswerExplanation.svelte'))}
            data-testid="request-log-why-button"
          >
            {t('Why this answer')}
          </button>
        {/if}
        <button type="button" class="btn btn-sm btn-secondary" onclick={closeDetail}>{t('Close')}</button>
      </div>
    </div>
  </div>
{/if}

<style>
  .log-section {
    margin-top: var(--space-4);
  }
  .log-header {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: center;
    gap: var(--space-2);
    margin-bottom: var(--space-3);
  }
  .log-header h2 {
    margin: 0;
    font-size: var(--text-2xl);
  }
  .log-controls {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    align-items: center;
  }

  .filters-bar {
    display: flex;
    gap: var(--space-2);
    align-items: center;
    flex-wrap: wrap;
    margin-bottom: var(--space-3);
    padding: var(--space-3) var(--space-3);
    background: var(--color-surface);
    border: var(--line-thin) solid var(--color-border);
    border-radius: var(--radius-m);
  }
  .filter-select {
    padding: var(--space-1) var(--space-2);
    border: var(--line-thin) solid var(--color-control);
    border-radius: var(--radius-m);
    font-size: var(--text-s);
    background: var(--color-bg);
    color: var(--color-text);
  }
  .filter-search {
    padding: var(--space-1) var(--space-2);
    border: var(--line-thin) solid var(--color-control);
    border-radius: var(--radius-m);
    font-size: var(--text-s);
    background: var(--color-bg);
    color: var(--color-text);
    min-width: 10rem;
    flex: 1;
  }
  .filter-search::placeholder {
    color: var(--color-text-muted);
  }
  .btn-clear {
    color: var(--color-danger);
    border-color: var(--color-danger);
  }
  .btn-clear:hover {
    background: var(--color-danger);
    color: var(--color-on-danger);
  }

  .result-count {
    font-size: var(--text-s);
    color: var(--color-text-muted);
    margin: 0 0 var(--space-2);
  }

  .loading,
  .empty {
    color: var(--color-text-muted);
    text-align: center;
    padding: var(--space-8);
  }

  /* One line per call when it fits, aligned like columns by the fixed widths of the short values; at narrow widths the
     line wraps, the path keeps the room left, cut, and the details button stays in view at its end. */
  .log-list {
    list-style: none;
    margin: 0;
    padding: 0;
    font-size: var(--text-s);
    border-top: var(--line-thick) solid var(--color-border);
  }
  .log-entry {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-1) var(--space-2);
    padding: var(--space-1-5) var(--space-2);
    border-bottom: var(--line-thin) solid var(--color-border);
    min-width: 0;
  }
  .cut {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .entry-time {
    white-space: nowrap;
    color: var(--color-text-muted);
    font-family: var(--font-code);
  }
  .entry-service {
    flex: 0 1 8rem;
  }
  .entry-method {
    flex: 0 0 4rem;
  }
  .entry-path {
    flex: 1 1 6rem;
    background: none;
    padding: 0;
    font-size: var(--text-s);
  }
  .entry-mode {
    flex: 0 0 4rem;
  }
  .entry-detail {
    flex: 0 1 10rem;
    color: var(--color-text-muted);
  }
  .log-entry .status {
    flex: 0 0 3ch;
  }

  .status {
    font-weight: var(--weight-strong);
    font-family: var(--font-code);
  }
  .status-ok {
    color: var(--color-success);
  }
  .status-err {
    color: var(--color-danger);
  }

  .btn-detail {
    flex-shrink: 0;
    margin-left: auto;
    background: none;
    border: var(--line-thin) solid var(--color-control);
    border-radius: var(--radius-m);
    padding: var(--space-0-5) var(--space-1-5);
    font-size: var(--text-m);
    cursor: pointer;
    color: var(--color-text-muted);
    line-height: var(--leading-none);
    letter-spacing: 0.05em;
  }
  .btn-detail:hover {
    background: var(--color-bg);
    color: var(--color-text);
  }

  .detail-list {
    margin: 0;
    padding: 0;
  }
  .detail-row {
    display: flex;
    gap: var(--space-4);
    padding: var(--space-2) 0;
    border-bottom: var(--line-thin) solid var(--color-border);
  }
  .detail-row:last-child {
    border-bottom: none;
  }
  .detail-row dt {
    font-weight: var(--weight-strong);
    font-size: var(--text-s);
    min-width: 7rem;
    flex-shrink: 0;
    color: var(--color-text-muted);
  }
  .detail-row dd {
    margin: 0;
    font-size: var(--text-m);
    word-break: break-word;
  }
  .dd-mono {
    font-family: var(--font-code);
    font-size: var(--text-s);
  }
  .dd-break {
    word-break: break-all;
  }
  .sent-events {
    margin: var(--space-2) 0 0;
    padding-left: var(--space-5);
    max-height: 16rem;
    overflow-y: auto;
  }
  .sent-events pre {
    margin: var(--space-0-5) 0 var(--space-1-5);
    white-space: pre-wrap;
  }
</style>
