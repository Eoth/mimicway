<script>
  // The file a rule answers with (BodyFile in src/models/mod.rs), sent to the server as soon as it is chosen: the rule
  // then names it by its SHA-256. Loaded when the format is chosen.
  import { isFileHere, readFile, sendFile } from '../api.js';
  import { save } from '../save-file.js';
  import { reasonOf, say, SaidError, t, textOf } from '../i18n.svelte.js';

  // `onChoose(file, contentType)`, once the server has the file.
  let { file, onChoose } = $props();

  // MAX_FILE_BYTES in src/store/files.rs.
  const MAX_MIB = 10;

  // The file on its way: the last one chosen is the one kept, and the form is not saved before it is there.
  let sending = $state.raw(null);
  let input = $state(null);
  // Another format chosen meanwhile: the response is no file any more.
  $effect(() => () => (sending = null));
  $effect(() => input?.setCustomValidity(sending ? t('Sending {0}…', sending.name) : ''));
  let refused = $state(null);
  // The name of a file the server does not have.
  let missing = $state(null);

  $effect(() => {
    const { sha256 } = file ?? {};
    if (!sha256) return;
    // A server that does not answer says so elsewhere: only a file known to be absent is said here.
    isFileHere(sha256).then(
      (here) => (missing = here ? null : sha256),
      () => {},
    );
  });

  async function choose(e) {
    const [chosen] = e.target.files;
    // The same file may be chosen again, after an error.
    e.target.value = '';
    if (!chosen) return;
    const tell = onChoose;
    refused = null;
    if (chosen.size > MAX_MIB * 1024 * 1024) {
      refused = say('The file is larger than {0} MiB.', MAX_MIB);
      return;
    }
    sending = chosen;
    try {
      const { sha256 } = await sendFile(chosen);
      if (sending !== chosen) return;
      tell({ sha256, name: chosen.name }, chosen.type || 'application/octet-stream');
    } catch (error) {
      if (sending !== chosen) return;
      refused = reasonOf(error);
    }
    sending = null;
  }

  async function saveAs() {
    const { sha256, name } = file;
    refused = null;
    try {
      const bytes = await readFile(sha256);
      if (!bytes) throw new SaidError(say('The file is not on this server.'));
      save(bytes, 'application/octet-stream', name);
    } catch (error) {
      refused = reasonOf(error);
    }
  }
</script>

<div class="sub-section">
  {#if file}
    <p data-testid="rule-form-file-name">
      <strong>{file.name}</strong>
      <button type="button" class="btn btn-sm btn-outline" onclick={saveAs} data-testid="rule-form-file-save-button">
        {t('Download')}
      </button>
    </p>
    {#if missing === file.sha256}
      <p class="form-error" role="alert" data-testid="rule-form-file-missing">
        {t('This file is not on this server: the rule answers with an error until you choose it again.')}
      </p>
    {/if}
  {/if}
  <div class="form-field">
    <label for="rule-file">{file ? t('Replace the file') : t('Choose a file')}</label>
    <input
      id="rule-file"
      type="file"
      bind:this={input}
      onchange={choose}
      aria-describedby="rule-file-hint"
      data-testid="rule-form-file-input"
    />
    <span class="field-hint" id="rule-file-hint">
      {t('Sent byte for byte: a PDF, an image, an archive. {0} MiB at most.', MAX_MIB)}
      {t('Its content type goes in the headers above.')}
    </span>
  </div>
  <p role="status">{sending ? t('Sending {0}…', sending.name) : ''}</p>
  {#if refused}
    <p class="form-error" role="alert" data-testid="rule-form-file-refused">{textOf(refused)}</p>
  {/if}
</div>
