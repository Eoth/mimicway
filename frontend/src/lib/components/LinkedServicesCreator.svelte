<script>
  // Creation in one go of the proxy services in front of the backends an observed service's responses name (a
  // directory's addresses). Each line is one service, its name and target editable, created by the same request as the
  // service form (POST /api/services, through toServiceDraft): the server's checks (name, duplicates,
  // PROXY_ALLOWED_TARGETS) judge each line on its own, a refused line says why and stops none of the others. Lines are
  // created one after the other, in order, then observed when the box asks for it.
  //
  // For an origin with several addresses, the server offers one service per address (named after the last segment of
  // its path) or one for the origin; the choice is per origin, and each choice keeps its own lines and edits.
  //
  // The lines are taken from the backends when the panel opens, and kept while it is shown, with what became of each:
  // the suggestions refreshed after a creation change the list of backends, not the result just shown. The panel is
  // hidden rather than removed, so that closing it keeps what was typed until the next creation.
  import { createService, observeService } from '../api.js';
  import { t, tCount, say, textOf, reasonOf } from '../i18n.svelte.js';
  import { toServiceDraft } from '../service-draft.js';
  import { validateServiceName } from '../service-name.js';

  let { serviceName, backends = [], onCreated = () => {} } = $props();

  let open = $state(false);
  // One entry per origin with something to create: { origin, mode, byAddress: [line], forOrigin: [line] }.
  let origins = $state([]);
  let observe = $state(true);
  let creating = $state(false);
  let summary = $state('');
  // Whether the lines shown are finished with (taken again from the backends at the next opening), whether a creation
  // ran on them, and the list of backends they were taken from.
  let done = $state(true);
  let tried = false;
  let takenFrom = null;

  const offered = $derived(backends.some((b) => b.draft || b.address_drafts?.length));

  function line(draft, key) {
    return { key, name: draft.name, target: draft.real_target_url, group: draft.group_name ?? null, selected: true };
  }

  function takeLines() {
    origins = backends
      .filter((b) => b.draft || b.address_drafts?.length)
      .map((b, i) => ({
        origin: b.origin,
        mode: b.address_drafts?.length >= 2 ? 'address' : 'origin',
        more: !!b.more_addresses,
        byAddress: (b.address_drafts ?? []).map((d, j) => line(d, `${i}-a-${j}`)),
        forOrigin: b.draft ? [line(b.draft, `${i}-o`)] : [],
      }));
    summary = '';
    done = false;
    tried = false;
    takenFrom = backends;
  }

  // Lines that no creation touched are taken again when the backends were read again since: a service created
  // meanwhile is no longer offered. Lines with a refusal to correct are kept.
  function toggle() {
    if (!open && (done || (!tried && backends !== takenFrom))) takeLines();
    open = !open;
  }

  const linesOf = (o) => (o.mode === 'address' ? o.byAddress : o.forOrigin);
  const pending = $derived(origins.flatMap(linesOf).filter((l) => l.selected && l.status !== 'created'));

  async function createAll() {
    // Everything the creation reads is taken before its first request.
    const todo = pending;
    const thenObserve = observe;
    const notify = onCreated;
    creating = true;
    tried = true;
    summary = '';
    const created = [];
    const names = new Set();
    let refused = 0;
    let unobserved = 0;
    for (const l of todo) {
      l.status = null;
      l.message = '';
      const name = l.name.trim();
      const local = validateServiceName(name);
      const key = JSON.stringify([l.group, name]);
      if (local || names.has(key)) {
        l.status = 'refused';
        l.message = local ?? say('Another line already has this name.');
        refused += 1;
        continue;
      }
      names.add(key);
      try {
        const service = await createService(
          toServiceDraft({ name, real_target_url: l.target.trim(), group_name: l.group }),
        );
        created.push(service);
        l.status = 'created';
        l.name = service.name;
        if (thenObserve) {
          try {
            await observeService(service.name, service.group_name ?? null);
            l.message = say('Created and observed.');
          } catch (e) {
            unobserved += 1;
            l.message = say('Created, but not observed: {0}', reasonOf(e));
          }
        } else {
          l.message = say('Created.');
        }
      } catch (e) {
        l.status = 'refused';
        l.message = reasonOf(e);
        refused += 1;
      }
    }
    creating = false;
    done = refused === 0;
    summary = [
      tCount(created.length, '{0} service created.', '{0} services created.'),
      refused ? tCount(refused, '{0} line refused.', '{0} lines refused.') : '',
      unobserved ? tCount(unobserved, '{0} service not observed.', '{0} services not observed.') : '',
    ]
      .filter(Boolean)
      .join(' ');
    if (created.length) notify(created);
  }
</script>

<!-- Shown while open even once nothing is left to offer: the results of the last creation stay readable. -->
{#if offered || open}
  <!-- data-a11y-state: the open panel, then its results, are screens of their own for the accessibility judge. -->
  <div
    class="creator"
    data-a11y-state={open ? (summary ? 'services-created-in-one-go' : 'create-services-in-one-go') : undefined}
  >
    <button
      type="button"
      class="btn btn-sm btn-outline"
      aria-expanded={open}
      onclick={toggle}
      data-testid="observation-create-all-toggle-{serviceName}"
    >
      {t('Create the services in one go')}
    </button>

    <div class="creator-panel" hidden={!open} data-testid="observation-create-all-panel-{serviceName}">
      <p class="creator-hint">
        {t(
          'One proxy service per line, checked like the service form; a refused line says why and stops none of the others.',
        )}
      </p>
      {#each origins as o, i (o.origin)}
        <fieldset class="creator-origin" data-testid="observation-create-all-origin-{serviceName}-{i}">
          <legend><code>{o.origin}</code></legend>
          {#if o.byAddress.length >= 2 && o.forOrigin.length}
            <label class="creator-mode">
              <span>{t('Services to create')}</span>
              <select
                bind:value={o.mode}
                disabled={creating}
                data-testid="observation-create-all-mode-{serviceName}-{i}"
              >
                <option value="address">{t('One service per address ({0})', o.byAddress.length)}</option>
                <option value="origin">{t('One service for the origin')}</option>
              </select>
            </label>
          {/if}
          {#if o.mode === 'address' && o.more}
            <p class="creator-hint">{t('Only the first addresses are listed.')}</p>
          {/if}
          <ul class="creator-lines">
            {#each linesOf(o) as l (l.key)}
              {@const id = `creator-${serviceName}-${l.key}`}
              <li class="creator-line" data-testid="observation-create-all-line-{serviceName}-{l.key}">
                <label class="creator-check">
                  <input
                    type="checkbox"
                    bind:checked={l.selected}
                    disabled={l.status === 'created' || creating}
                    data-testid="observation-create-all-select-{serviceName}-{l.key}"
                  />
                  <span class="sr-only">{t('Create a service in front of {0}', l.target)}</span>
                </label>
                <!-- Each field says which line it is on and what became of it: the labels repeat from line to line. -->
                <span class="sr-only" id="{id}-line">{t('In front of {0}', l.target)}</span>
                <label class="creator-field">
                  <span>{t('Service name')}</span>
                  <input
                    type="text"
                    bind:value={l.name}
                    disabled={l.status === 'created' || creating}
                    aria-invalid={l.status === 'refused' ? 'true' : undefined}
                    aria-describedby={l.message ? `${id}-line ${id}-result` : `${id}-line`}
                    data-testid="observation-create-all-name-{serviceName}-{l.key}"
                  />
                </label>
                <label class="creator-field creator-target">
                  <span>{t('Target URL')}</span>
                  <input
                    type="text"
                    bind:value={l.target}
                    disabled={l.status === 'created' || creating}
                    aria-invalid={l.status === 'refused' ? 'true' : undefined}
                    aria-describedby={l.message ? `${id}-result` : undefined}
                    data-testid="observation-create-all-target-{serviceName}-{l.key}"
                  />
                </label>
                {#if l.message}
                  <p
                    class="creator-result"
                    class:refused={l.status === 'refused'}
                    id="{id}-result"
                    data-testid="observation-create-all-result-{serviceName}-{l.key}"
                  >
                    {textOf(l.message)}
                  </p>
                {/if}
              </li>
            {/each}
          </ul>
        </fieldset>
      {/each}
      <label class="creator-observe">
        <input
          type="checkbox"
          bind:checked={observe}
          disabled={creating}
          data-testid="observation-create-all-observe-{serviceName}"
        />
        <span>{t('Observe them as soon as they exist')}</span>
      </label>
      <div class="creator-actions">
        <button
          type="button"
          class="btn btn-sm btn-primary"
          disabled={creating || pending.length === 0}
          onclick={createAll}
          data-testid="observation-create-all-submit-{serviceName}"
        >
          {creating ? t('Creating…') : tCount(pending.length, 'Create {0} service', 'Create {0} services')}
        </button>
      </div>
      <p class="creator-summary" role="status" data-testid="observation-create-all-summary-{serviceName}">{summary}</p>
    </div>
  </div>
{/if}

<style>
  .creator {
    margin-top: var(--space-3);
  }
  .creator-panel {
    margin-top: var(--space-3);
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  .creator-panel[hidden] {
    display: none;
  }
  .creator-hint {
    margin: 0;
    font-size: var(--text-s);
    color: var(--color-text-muted);
  }
  .creator-origin {
    margin: 0;
    min-width: 0;
    border: var(--line-thin) solid var(--color-border);
    border-radius: var(--radius-m);
    padding: var(--space-2) var(--space-3) var(--space-3);
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  .creator-origin legend {
    padding: 0 var(--space-1);
    overflow-wrap: anywhere;
  }
  .creator-mode,
  .creator-field {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    min-width: 0;
    font-size: var(--text-s);
  }
  .creator-mode select {
    max-width: 100%;
  }
  .creator-lines {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  .creator-line {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-end;
    gap: var(--space-2);
  }
  .creator-check {
    display: flex;
    align-items: center;
    min-height: 2.25rem;
  }
  .creator-field {
    flex: 1 1 10rem;
  }
  .creator-target {
    flex: 3 1 14rem;
  }
  .creator-field input {
    width: 100%;
    min-width: 0;
    box-sizing: border-box;
  }
  .creator-result {
    flex: 1 1 100%;
    margin: 0;
    font-size: var(--text-s);
    color: var(--color-success);
    overflow-wrap: anywhere;
  }
  .creator-result.refused {
    color: var(--color-danger);
  }
  .creator-observe {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--text-s);
  }
  .creator-actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
  .creator-summary {
    margin: 0;
    font-size: var(--text-s);
  }
  code {
    font-size: var(--text-s);
  }
</style>
