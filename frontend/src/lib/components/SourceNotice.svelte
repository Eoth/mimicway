<script>
  // The mocks of this server come from files (src/server/mock_files.rs): said on every screen, since each would let
  // someone type a change the server refuses. When the files are wrong, or their changes are not seen, it says so to
  // whoever may act on it.
  import { getConfigSource, reloadConfig } from '../api.js';
  import { t, say, reasonOf } from '../i18n.svelte.js';

  // `source`: the answer of GET /api/config/source; `onReload`: the files were read again.
  let { source, onNotify = () => {}, onReload = () => {} } = $props();

  let newer = $state.raw(null);
  const now = $derived(newer ?? source);
  const problems = $derived(now.problems ?? []);
  let reading = $state(false);

  const ask = async () => (newer = await getConfigSource().catch(() => newer));

  async function readAgain() {
    reading = true;
    try {
      await reloadConfig();
      onReload();
      onNotify(say('The files were read again'), 'success');
    } catch (e) {
      onNotify(say('Error: {0}', reasonOf(e)), 'error');
    } finally {
      reading = false;
      await ask();
    }
  }
</script>

<svelte:window onfocus={ask} />

<div class={['callout', { 'callout-danger': problems.length }]} role="note" data-testid="source-notice">
  <p>
    <strong>{t('These mocks come from files: they are changed there, not here.')}</strong>
    {#if now.directory}{t('Directory: {0}', now.directory)}{/if}
  </p>
  {#if problems.length}
    <p>{t('The files as they are now cannot be used. The mocks are those of the last good reading.')}</p>
    <ul class="callout-list">
      {#each problems as { file, message }, index (index)}
        <li><code>{file}</code> {message}</li>
      {/each}
    </ul>
  {/if}
  {#if now.followed === false}
    <p>{t('This computer does not tell when a file changes: read them again after a change.')}</p>
  {/if}
  {#if problems.length || now.followed === false}
    <div class="callout-actions">
      <button type="button" class="btn btn-sm btn-outline" disabled={reading} onclick={readAgain}>
        {t('Read the files again')}
      </button>
    </div>
  {/if}
</div>
