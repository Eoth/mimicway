<script>
  // The audit log (src/store/audit.rs): who changed what, and when, the latest first, with the lines that differ. For
  // super-admins, like the two routes it reads. The whole log is saved as the server keeps it, one JSON object per line.
  import { getAudit, exportAudit } from '../api.js';
  import { formatDateTimePrecise } from '../format-date.js';
  import { t, say, reasonOf } from '../i18n.svelte.js';
  import { save } from '../save-file.js';

  let { onNotify = () => {}, onBack = () => {} } = $props();

  let entries = $state([]);
  // The number to ask the older entries before, none when they are all here.
  let before = $state(null);
  let kept = $state(true);
  let loading = $state(true);
  let failed = $state(false);

  async function load(from) {
    loading = true;
    failed = false;
    try {
      const page = await getAudit(from);
      entries = from === null ? page.entries : [...entries, ...page.entries];
      before = page.before;
      kept = page.kept;
    } catch (e) {
      failed = true;
      onNotify(say('Error: {0}', reasonOf(e)), 'error');
    } finally {
      loading = false;
    }
  }

  async function exportAll() {
    try {
      save(await exportAudit(), 'application/x-ndjson', 'mimicway-audit.jsonl');
    } catch (e) {
      onNotify(say('Error: {0}', reasonOf(e)), 'error');
    }
  }

  const author = (who) =>
    who.kind === 'user'
      ? who.name
      : who.kind === 'token'
        ? t('API token {0}', who.name)
        : who.kind === 'server'
          ? t('Mimicway itself')
          : t('Someone (authentication is off)');

  const DONE = {
    created: {
      service: (name) => t('Service {0} created', name),
      group: (name) => t('Group {0} created', name),
      token: (name) => t('API token {0} created', name),
      tcp_service: (name) => t('TCP service {0} created', name),
    },
    changed: {
      service: (name) => t('Service {0} changed', name),
      group: (name) => t('Group {0} changed', name),
      token: (name) => t('API token {0} changed', name),
      tcp_service: (name) => t('TCP service {0} changed', name),
    },
    removed: {
      service: (name) => t('Service {0} removed', name),
      group: (name) => t('Group {0} removed', name),
      token: (name) => t('API token {0} revoked', name),
      tcp_service: (name) => t('TCP service {0} removed', name),
    },
  };
  const place = (one) => (one.group ? `${one.group} / ${one.name}` : one.name);
  const told = (change) => DONE[change.did][change.kind](place(change));

  const mark = (line) =>
    line.startsWith('+') ? 'put' : line.startsWith('-') ? 'gone' : line.startsWith('@') && 'place';

  $effect(() => {
    load(null);
  });
</script>

<div class="audit-log">
  <div class="list-header">
    <h2>{t('Changes')}</h2>
    <div class="actions">
      <button
        type="button"
        class="btn btn-outline btn-sm"
        disabled={entries.length === 0}
        onclick={exportAll}
        data-testid="audit-log-export-button"
      >
        {t('Export the log')}
      </button>
      <button type="button" class="btn btn-outline btn-sm" onclick={onBack} data-testid="audit-log-back-button">
        {t('Back')}
      </button>
    </div>
  </div>
  <p>{t('Who changed the mocks, the groups and the API tokens, and when. The latest change is first.')}</p>

  {#if !kept}
    <p class="muted" data-testid="audit-log-off-message">
      {t('This server keeps no log of the changes (AUDIT_MAX_BYTES is 0).')}
    </p>
  {:else if !loading && !failed && entries.length === 0}
    <p class="muted" data-testid="audit-log-empty-message">{t('No change yet.')}</p>
  {/if}

  <ol class="audit-list">
    <!-- By place, not by number: a log retouched by hand may hold one twice. -->
    {#each entries as entry, row (row)}
      <li class="audit-card" data-testid="audit-log-entry-{entry.seq}">
        {#if entry.unreadable}
          <p class="muted">{t('Entry {0} cannot be read.', entry.seq)}</p>
        {:else}
          <p class="audit-head">
            <strong translate="no">{author(entry.who)}</strong>
            <time datetime={entry.at}>{formatDateTimePrecise(entry.at)}</time>
            <code translate="no">{entry.via}</code>
          </p>
          {#if entry.missed}
            <p class="form-error">{t('Changes made just before that are not in the log: {0}', entry.missed)}</p>
          {/if}
          <ul>
            {#each entry.changes as change, at (at)}
              <li>
                <details>
                  <summary data-testid="audit-log-change">
                    {told(change)}
                    {#if change.was}
                      <span class="muted">{t('(before: {0})', place(change.was))}</span>
                    {/if}
                  </summary>
                  {#if change.diff}
                    <!-- svelte-ignore a11y_no_noninteractive_tabindex: it scrolls, and the keyboard has to reach it -->
                    <pre translate="no" tabindex="0" role="region" aria-label={told(change)}>{#each change.diff
                        .trimEnd()
                        .split('\n') as line, n (n)}<span class={mark(line)}>{line}{'\n'}</span>{/each}</pre>
                  {/if}
                  {#if change.cut}
                    <p class="muted">{t('The rest of the lines is not in the log.')}</p>
                  {/if}
                </details>
              </li>
            {/each}
            {#if entry.more}
              <li>{t('And others, too many for one entry: {0}', entry.more)}</li>
            {/if}
            {#if entry.reordered}
              <li>{t('The order of the services or of the groups changed.')}</li>
            {/if}
          </ul>
        {/if}
      </li>
    {/each}
  </ol>

  {#if loading}
    <p class="muted">{t('Loading...')}</p>
  {:else if before !== null}
    <button type="button" class="btn btn-outline" onclick={() => load(before)} data-testid="audit-log-older-button">
      {t('Show older changes')}
    </button>
  {/if}
</div>

<style>
  .audit-log {
    max-width: 60rem;
  }
  .list-header {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-3);
    justify-content: space-between;
    align-items: center;
    margin-bottom: var(--space-4);
  }
  .list-header h2 {
    margin: 0;
  }
  .actions {
    display: flex;
    gap: var(--space-2);
  }
  .audit-list {
    list-style: none;
    padding: 0;
    margin: 0;
  }
  .audit-card {
    background: var(--color-surface);
    border: var(--line-thin) solid var(--color-border);
    border-radius: var(--radius-m);
    padding: var(--space-3) var(--space-5);
    margin-bottom: var(--space-3);
    overflow-wrap: anywhere;
  }
  .audit-card ul {
    list-style: none;
    padding: 0;
    margin: 0;
  }
  .audit-head {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1) var(--space-4);
    margin: 0 0 var(--space-2);
  }
  .audit-head time,
  .audit-head code,
  .muted {
    color: var(--color-text-muted);
    font-size: var(--text-s);
  }
  summary {
    cursor: pointer;
  }
  pre {
    margin: var(--space-2) 0;
    padding: var(--space-3);
    max-height: 24rem;
    overflow: auto;
    background: var(--color-sunken);
    font-family: var(--font-code);
    font-size: var(--text-s);
    overflow-wrap: normal;
  }
  .put {
    color: var(--color-success-text);
  }
  .gone {
    color: var(--color-danger-text);
  }
  .place {
    color: var(--color-text-muted);
  }
</style>
