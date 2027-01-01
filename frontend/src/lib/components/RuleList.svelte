<script>
  import { t, tCount } from '../i18n.svelte.js';
  import { ruleSentence } from '../rule-sentence.js';
  let {
    rules = [],
    // The path a rule answers, from the root of Mimicway.
    pathOf = (rule) => rule.sub_path ?? '',
    onReorder = () => {},
    onEditRule = () => {},
    onDeleteRule = () => {},
    onCloneRule = () => {},
    onAddRule = () => {},
    // How many requests each rule took, by name, and how many none did (`getHits`); null until they are known.
    hits = null,
    onShowUnmatched = () => {},
    // Whether the service answers without a rule too (src/server/collections.rs).
    hasCollections = false,
  } = $props();

  let dragIdx = $state(null);
  let dragOverIdx = $state(null);

  function handleDragStart(e, idx) {
    dragIdx = idx;
    e.dataTransfer.effectAllowed = 'move';
    e.dataTransfer.setData('text/plain', String(idx));
  }

  function handleDragOver(e, idx) {
    e.preventDefault();
    e.dataTransfer.dropEffect = 'move';
    dragOverIdx = idx;
  }

  function handleDragLeave() {
    dragOverIdx = null;
  }

  function handleDrop(e, targetIdx) {
    e.preventDefault();
    dragOverIdx = null;
    if (dragIdx === null || dragIdx === targetIdx) return;
    reorder(dragIdx, targetIdx);
    dragIdx = null;
  }

  function handleDragEnd() {
    dragIdx = null;
    dragOverIdx = null;
  }

  function moveUp(idx) {
    if (idx <= 0) return;
    reorder(idx, idx - 1);
  }

  function moveDown(idx) {
    if (idx >= rules.length - 1) return;
    reorder(idx, idx + 1);
  }

  function reorder(fromIdx, toIdx) {
    const reordered = [...rules];
    const [item] = reordered.splice(fromIdx, 1);
    reordered.splice(toIdx, 0, item);
    onReorder(reordered.map((r) => r.name));
  }

  function clickEdit(e, idx) {
    e.stopPropagation();
    e.preventDefault();
    onEditRule(idx);
  }

  function clickDelete(e, idx) {
    e.stopPropagation();
    e.preventDefault();
    onDeleteRule(idx);
  }

  function clickAdd(e) {
    e.stopPropagation();
    e.preventDefault();
    onAddRule();
  }
</script>

<section class="rule-list-section" aria-label={t('Rule list')}>
  <div class="rule-list-header">
    <h3>{t('Matching rules')}</h3>
    <button type="button" class="btn btn-sm btn-primary" onclick={clickAdd} data-testid="rule-list-add-button">
      {t('+ Add a rule')}
    </button>
  </div>

  {#if hits?.unmatched}
    <p class="unmatched">
      <span>{tCount(hits.unmatched, '{0} request found no rule.', '{0} requests found no rule.')}</span>
      <button
        type="button"
        class="btn btn-sm btn-outline"
        onclick={onShowUnmatched}
        data-testid="rule-list-unmatched-button"
      >
        {t('See them in the log')}
      </button>
    </p>
  {/if}

  {#if rules.length === 0}
    <p class="empty-rules" role="status" data-testid="rule-list-empty-message">
      {hasCollections
        ? t('No rule defined: only the collections of the service answer.')
        : t('No rule defined. Requests will get 404.')}
    </p>
  {:else}
    <p class="rule-hint" id="rule-order-hint">
      {t('The first matching rule wins. Reorder by drag and drop or with the buttons.')}
    </p>
    {#if hits}
      <p class="rule-hint" data-testid="rule-list-hits-hint">
        {t('Requests are counted since Mimicway started, or since its log was cleared.')}
      </p>
    {/if}
    <ol class="rule-list" aria-describedby="rule-order-hint" role="list">
      {#each rules as rule, idx (rule.name)}
        <li
          class={[
            'rule-item',
            { proxied: rule.action === 'proxy', dragging: dragIdx === idx, 'drag-over': dragOverIdx === idx },
          ]}
          data-testid="rule-list-item-{rule.name}"
        >
          <div
            class="rule-grip"
            aria-hidden="true"
            draggable="true"
            ondragstart={(e) => handleDragStart(e, idx)}
            ondragover={(e) => handleDragOver(e, idx)}
            ondragleave={handleDragLeave}
            ondrop={(e) => handleDrop(e, idx)}
            ondragend={handleDragEnd}
            role="button"
            tabindex="-1"
            data-testid="rule-list-grip-{rule.name}"
          >
            &#9776;
          </div>

          <div class="rule-content">
            <span class="rule-index" aria-hidden="true">{idx + 1}</span>
            <span class="method-badge" data-method={rule.method}>{rule.method}</span>
            <span class="badge rule-action-badge {rule.action === 'proxy' ? 'badge-proxy' : 'badge-mock'}">
              {rule.action === 'proxy' ? t('PROXY') : t('MOCK')}
            </span>
            <span class="rule-name">{rule.name}</span>
            <span class="rule-meta">
              {#if rule.conditions?.all_of?.length || rule.conditions?.any_of?.length}
                {tCount(
                  (rule.conditions?.all_of?.length ?? 0) + (rule.conditions?.any_of?.length ?? 0),
                  '{0} condition',
                  '{0} conditions',
                )}
              {:else if !rule.state?.only_in}
                {t('Catch-all')}
              {/if}
            </span>
            {#if hits}
              <span class={['rule-hits', { unused: !hits.rules[rule.name] }]} data-testid="rule-list-hits-{rule.name}">
                {hits.rules[rule.name]
                  ? tCount(hits.rules[rule.name], '{0} request', '{0} requests')
                  : t('No request yet')}
              </span>
            {/if}
            <p class="rule-sentence" data-testid="rule-list-sentence-{rule.name}">{ruleSentence(rule, pathOf(rule))}</p>
            {#if rule.scenarios?.length}
              <p class="rule-sentence" data-testid="rule-list-scenarios-{rule.name}">
                {t('Scenarios: {0}', rule.scenarios.map((scenario) => scenario.name).join(', '))}
              </p>
            {/if}
          </div>

          <div class="rule-actions">
            <button
              type="button"
              class="btn-icon"
              onclick={() => moveUp(idx)}
              disabled={idx === 0}
              aria-label={t('Move the rule {0} up', rule.name)}
              title={t('Move up')}
              data-testid="rule-list-moveup-button-{rule.name}"
            >
              &#9650;
            </button>
            <button
              type="button"
              class="btn-icon"
              onclick={() => moveDown(idx)}
              disabled={idx === rules.length - 1}
              aria-label={t('Move the rule {0} down', rule.name)}
              title={t('Move down')}
              data-testid="rule-list-movedown-button-{rule.name}"
            >
              &#9660;
            </button>
            <button
              type="button"
              class="btn-icon btn-edit"
              onclick={(e) => clickEdit(e, idx)}
              aria-label={t('Edit the rule {0}', rule.name)}
              title={t('Edit')}
              data-testid="rule-list-edit-button-{rule.name}"
            >
              &#9998;
            </button>
            <button
              type="button"
              class="btn-icon"
              onclick={(e) => {
                e.stopPropagation();
                onCloneRule(idx);
              }}
              aria-label={t('Duplicate the rule {0}', rule.name)}
              title={t('Duplicate')}
              data-testid="rule-list-clone-button-{rule.name}"
            >
              &#10697;
            </button>
            <button
              type="button"
              class="btn-icon btn-delete"
              onclick={(e) => clickDelete(e, idx)}
              aria-label={t('Delete the rule {0}', rule.name)}
              title={t('Delete')}
              data-testid="rule-list-delete-button-{rule.name}"
            >
              &#10005;
            </button>
          </div>
        </li>
      {/each}
    </ol>
  {/if}
</section>

<style>
  .rule-list-section {
    margin-top: var(--space-5);
  }
  .rule-list-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    margin-bottom: var(--space-2);
  }
  .rule-list-header h3 {
    margin: 0;
    font-size: var(--text-l);
  }
  .rule-hint {
    font-size: var(--text-s);
    color: var(--color-text-muted);
    margin: 0 0 var(--space-2);
  }
  .empty-rules {
    color: var(--color-text-muted);
    font-style: italic;
    padding: var(--space-4);
    text-align: center;
    background: var(--color-bg);
    border-radius: var(--radius-m);
  }

  .rule-list {
    list-style: none;
    padding: 0;
    margin: 0;
    display: flex;
    flex-direction: column;
    gap: var(--space-1-5);
  }

  .rule-item {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-2) var(--space-3);
    background: var(--color-surface);
    border: var(--line-thin) solid var(--color-border);
    border-left: var(--line-stem) dashed var(--color-mock);
    border-radius: var(--radius-m);
    transition:
      box-shadow var(--duration-quick),
      border-color var(--duration-quick);
  }

  .rule-item.dragging {
    opacity: 0.4;
  }
  .rule-item.proxied {
    border-left-style: solid;
    border-left-color: var(--color-proxy);
  }
  .rule-item.drag-over {
    border-color: var(--color-primary);
    box-shadow: 0 0 0 var(--line-thin) var(--color-primary);
  }

  .rule-grip {
    color: var(--color-text-muted);
    font-size: var(--text-m);
    flex-shrink: 0;
    user-select: none;
    cursor: grab;
    padding: var(--space-1);
  }

  .rule-grip:active {
    cursor: grabbing;
  }

  .rule-content {
    flex: 1;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
  }
  .rule-index {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 1.5rem;
    height: 1.5rem;
    border-radius: var(--radius-round);
    background: var(--color-bg);
    font-size: var(--text-xs);
    font-weight: var(--weight-heavy);
    flex-shrink: 0;
  }
  .rule-action-badge {
    flex-shrink: 0;
  }
  .rule-name {
    font-weight: var(--weight-strong);
    max-width: 100%;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .rule-sentence {
    flex-basis: 100%;
    margin: 0;
    font-size: var(--text-s);
    overflow-wrap: anywhere;
  }
  .rule-meta {
    font-size: var(--text-s);
    color: var(--color-text-muted);
    white-space: nowrap;
  }

  .rule-hits {
    font-size: var(--text-s);
    white-space: nowrap;
  }
  .rule-hits.unused {
    color: var(--color-text-muted);
    font-style: italic;
  }
  .unmatched {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
    margin: 0 0 var(--space-2);
  }

  .rule-actions {
    display: flex;
    gap: var(--space-1);
    flex-shrink: 0;
  }
</style>
