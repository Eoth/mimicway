<script>
  // Are the rules still right? (src/server/api/drift.rs) The server sends the last requests the rules answered again to
  // the real service, and says what the two answers do not have in common: status, fields, types. It gives no value of
  // the real answers, and this panel says so. On a click only: requests leave for the real service.
  import { compareWithReal } from '../api.js';
  import { reasonOf, t, tCount, textOf } from '../i18n.svelte.js';

  let { serviceName, groupName = null } = $props();

  let result = $state(null);
  let busy = $state(false);
  let error = $state('');
  // The methods the user accepts to send besides those that change nothing.
  let methods = $state([]);
  let authorization = $state('');
  const uid = $props.id();

  $effect(() => {
    void [serviceName, groupName];
    // Another service was opened: nothing of the one before may be shown, nor sent, for it.
    result = null;
    error = '';
    methods = [];
    authorization = '';
  });

  async function compare(event) {
    event.preventDefault();
    const [name, group] = [serviceName, groupName];
    const isShown = () => name === serviceName && group === groupName;
    busy = true;
    error = '';
    try {
      const compared = await compareWithReal(name, group, { methods: [...methods], authorization });
      if (isShown()) result = compared;
    } catch (e) {
      if (isShown()) error = reasonOf(e);
    } finally {
      busy = false;
    }
  }

  // Kept once accepted: a method that was sent is no longer among those left.
  const offered = $derived.by(() => {
    const left = (result?.not_sent ?? []).filter((l) => l.reason === 'method').map((l) => l.method);
    return [...new Set([...methods, ...left])].sort();
  });
  const others = $derived((result?.not_sent ?? []).filter((l) => l.reason !== 'method'));
  const countOf = (verdict) => (result?.compared ?? []).filter((c) => c.verdict === verdict).length;
  const differing = $derived(countOf('different'));

  function kindLabel(kind) {
    switch (kind) {
      case 'object':
        return t('an object');
      case 'list':
        return t('a list');
      case 'number':
        return t('a number');
      case 'boolean':
        return t('true or false');
      default:
        return t('a text');
    }
  }

  function formatLabel(format) {
    switch (format) {
      case 'empty':
        return t('empty');
      case 'other':
        return t('another format');
      default:
        return format.toUpperCase();
    }
  }

  const kinds = (list) => list.map(kindLabel).join(t(' or '));

  function sayDifference(d) {
    switch (d.what) {
      case 'status':
        return t('Status: {0} in the mock, {1} in the real service', d.mock, d.real);
      case 'content_type':
        return t('Content type: {0} in the mock, {1} in the real service', d.mock ?? t('none'), d.real ?? t('none'));
      case 'format':
        return t('Body: {0} in the mock, {1} in the real service', formatLabel(d.mock), formatLabel(d.real));
      case 'missing':
        return t('Only in the real service: {0}', d.path);
      case 'extra':
        return t('Only in the mock: {0}', d.path);
      default:
        return d.path
          ? t('{0}: {1} in the mock, {2} in the real service', d.path, kinds(d.mock), kinds(d.real))
          : t('Body: {0} in the mock, {1} in the real service', kinds(d.mock), kinds(d.real));
    }
  }

  function sayVerdict(c) {
    switch (c.verdict) {
      case 'same':
        return c.unread ? t('Same status and content type.') : t('Same status, same fields, same types.');
      case 'different':
        return tCount(c.difference_count, '{0} difference:', '{0} differences:');
      case 'credentials':
        return t('The real service refused the request ({0}): give the authorization it expects.', c.real_status);
      case 'timeout':
        return t('The real service did not answer in time.');
      case 'refused_target':
        return t('This server may not connect to this target (PROXY_ALLOWED_TARGETS).');
      default:
        return t('The real service could not be reached.');
    }
  }

  function sayUnread(reason) {
    switch (reason) {
      case 'not_a_document':
        return t('The bodies are not compared: the mock answers with a file or a stream of events.');
      case 'too_large':
        return t('The bodies are not compared: the real one is larger than 1 MiB.');
      case 'encoded':
        return t('The bodies are not compared: the real service compressed its own.');
      case 'entries':
        return t(
          'Some fields are named by an identifier or a date: they were compared together, whatever their names.',
        );
      case 'too_varied':
        return t('The bodies are not compared: one of them has too many different fields.');
      default:
        return t('The bodies are not compared: they are neither JSON nor XML.');
    }
  }

  function sayLeft({ reason, method, count }) {
    switch (reason) {
      case 'body':
        return tCount(
          count,
          '{0} request {1} not sent: the log does not hold its whole body.',
          '{0} requests {1} not sent: the log does not hold their whole body.',
          method,
        );
      case 'no_rule':
        return tCount(
          count,
          '{0} request {1} not sent: no rule answers it any more.',
          '{0} requests {1} not sent: no rule answers them any more.',
          method,
        );
      default:
        return tCount(
          count,
          '{0} request {1} not sent: a comparison sends 3 requests for each rule and 20 in all, within 30 seconds.',
          '{0} requests {1} not sent: a comparison sends 3 requests for each rule and 20 in all, within 30 seconds.',
          method,
        );
    }
  }
</script>

<section class="drift-panel" aria-labelledby="{uid}-title" data-testid="drift-panel-{serviceName}">
  <h4 id="{uid}-title">{t('Are the rules still right?')}</h4>
  <p class="hint">
    {t(
      'Sends the last requests your application made to this service again, to the real service this time, and compares its answers with those of the rules: status, fields and types. The values it answers are not shown.',
    )}
  </p>
  <form onsubmit={compare}>
    <label for="{uid}-authorization">{t('Authorization to send (optional, not kept)')}</label>
    <input
      id="{uid}-authorization"
      type="password"
      bind:value={authorization}
      autocomplete="off"
      placeholder="Bearer …"
      data-testid="drift-authorization-{serviceName}"
    />
    {#if offered.length}
      <fieldset>
        <legend>{t('Also send, although the real service may then change something')}</legend>
        {#each offered as method (method)}
          <label>
            <input type="checkbox" value={method} bind:group={methods} data-testid="drift-method-{method}" />
            {method}
          </label>
        {/each}
      </fieldset>
    {/if}
    <button type="submit" class="btn btn-sm btn-primary" disabled={busy} data-testid="drift-compare-{serviceName}">
      {busy ? t('Comparing…') : t('Compare with the real service')}
    </button>
  </form>

  <div role="status" data-testid="drift-status-{serviceName}">
    {#if result}
      {#if result.compared.length}
        <p>
          <strong>
            {tCount(result.compared.length, '{0} request compared.', '{0} requests compared.')}
            {differing
              ? tCount(
                  differing,
                  '{0} got an answer that differs from the mock.',
                  '{0} got an answer that differs from the mock.',
                )
              : countOf('same')
                ? t('No difference found.')
                : t('None got an answer to compare.')}
          </strong>
        </p>
      {:else}
        <p>{t('No request to compare: use your application, then compare.')}</p>
      {/if}
    {/if}
  </div>

  {#if result}
    <ul class="compared" data-testid="drift-results-{serviceName}">
      {#each result.compared as c, i (i)}
        <li data-verdict={c.verdict}>
          <strong>{c.rule}</strong>
          <code>{c.method} {c.path}</code>
          <p>{sayVerdict(c)}</p>
          {#if c.differences.length}
            <ul>
              {#each c.differences as difference, j (j)}
                <li>{sayDifference(difference)}</li>
              {/each}
            </ul>
            {#if c.difference_count > c.differences.length}
              <p class="hint">{t('And {0} more.', c.difference_count - c.differences.length)}</p>
            {/if}
          {/if}
          {#if c.unread}
            <p class="hint">{sayUnread(c.unread)}</p>
          {/if}
        </li>
      {/each}
    </ul>
    {#each others as left (`${left.reason} ${left.method}`)}
      <p class="hint">{sayLeft(left)}</p>
    {/each}
  {/if}

  {#if error}
    <p class="error" role="alert" data-testid="drift-error-{serviceName}">{textOf(error)}</p>
  {/if}
</section>

<style>
  .drift-panel {
    background: var(--color-surface);
    border: var(--line-thin) solid var(--color-border);
    border-radius: var(--radius-m);
    padding: var(--space-4) var(--space-5);
    margin-top: var(--space-4);
    font-size: var(--text-s);
    overflow-wrap: anywhere;
  }

  h4 {
    margin: 0;
    font-size: var(--text-l);
  }

  p,
  ul,
  fieldset {
    margin: var(--space-2) 0;
  }

  ul {
    padding-left: var(--space-5);
  }

  .compared {
    list-style: none;
    padding: 0;
  }

  .compared > li {
    border-top: var(--line-thin) solid var(--color-border);
    padding: var(--space-2) 0;
  }

  fieldset {
    border: var(--line-thin) solid var(--color-border);
    border-radius: var(--radius-m);
  }

  label {
    display: block;
    margin: var(--space-1) 0;
  }

  form button {
    margin-top: var(--space-2);
  }

  .hint {
    color: var(--color-text-muted);
  }

  .error {
    color: var(--color-danger);
  }
</style>
