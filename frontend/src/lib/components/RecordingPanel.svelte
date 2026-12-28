<script>
  // Record and replay (src/server/recording.rs, decision 5): while the user records a service in proxy mode, the server
  // copies each exchange it relays, in memory; saving turns the copies into rules, one per distinct request, and may
  // switch the service to mock mode, which then answers the same requests without its backend.
  //
  // The panel shows what the recording would become before it is saved: the rules, the calls left out and why, and the
  // requests that got several answers. It refreshes on a click, never by itself, like the suggestions beside it.
  import { chooseRecordedField, discardRecording, getRecording, saveRecording, startRecording } from '../api.js';
  import { conditionLabel } from '../condition-labels.js';
  import { reasonOf, sayCount, t, tCount, textOf } from '../i18n.svelte.js';
  import { fieldLabel } from '../replaced-fields.js';

  let {
    serviceName,
    groupName = null,
    // A service in mock mode has nothing to record; one switched to it during a recording still has that recording to
    // save or to discard.
    isMocked = false,
    // The list of services changed: the rules saved, the mode switched.
    onServicesChanged = () => {},
    onNotify = () => {},
  } = $props();

  // Rules listed on screen; the server may hold more.
  const SHOWN = 20;

  // What GET …/recording says, null before the first answer.
  let view = $state(null);
  let busy = $state(false);
  let error = $state('');
  let replace = $state(false);
  // The field the user adds to those replaced, and what its values are.
  let addedField = $state('');
  let addedKind = $state('last_name');
  const uid = $props.id();

  // `name` and `group` are read by the caller before anything is awaited: the user may open another service meanwhile.
  async function load(name, group) {
    const read = await getRecording(name, group);
    if (name === serviceName && group === groupName) view = read;
  }

  $effect(() => {
    const [name, group] = [serviceName, groupName];
    // Another service was opened: nothing of the one before may be shown, nor chosen, for it.
    view = null;
    error = '';
    replace = false;
    addedField = '';
    // Not critical: without an answer, the panel offers to record, and the server says what is wrong then.
    load(name, group).catch(() => {});
  });

  async function run(action) {
    const name = serviceName;
    const group = groupName;
    busy = true;
    error = '';
    try {
      await action(name, group);
      await load(name, group);
    } catch (e) {
      if (name === serviceName && group === groupName) error = reasonOf(e);
    } finally {
      busy = false;
    }
  }

  function save(mock) {
    const instead = replace;
    return run(async (name, group) => {
      const saved = await saveRecording(name, group, { replace: instead, mock });
      onNotify(
        mock
          ? sayCount(
              saved.rules_added,
              '{0} rule recorded: {1} now answers without its backend.',
              '{0} rules recorded: {1} now answers without its backend.',
              name,
            )
          : sayCount(saved.rules_added, '{0} rule recorded in {1}.', '{0} rules recorded in {1}.', name),
        'success',
      );
      if (saved.calls_missed) {
        onNotify(
          sayCount(
            saved.calls_missed,
            '{0} call came while the recording was being saved: no rule stands for it.',
            '{0} calls came while the recording was being saved: no rule stands for them.',
          ),
          'warning',
        );
      }
      onServicesChanged();
    });
  }

  function choose(field, becomes) {
    return run((name, group) => chooseRecordedField(name, group, field, becomes));
  }

  async function add(event) {
    event.preventDefault();
    const field = addedField.trim();
    if (!field) return;
    await choose(field, addedKind);
    if (!error && addedField.trim() === field) addedField = '';
  }

  // The kinds of src/server/recording/personal.rs, in the order they are offered.
  const KINDS = [
    'last_name',
    'first_name',
    'full_name',
    'email',
    'phone',
    'birth_date',
    'address',
    'street',
    'city',
    'postcode',
    'iban',
    'card',
    'national',
    'credential',
  ];

  function kindLabel(kind) {
    switch (kind) {
      case 'last_name':
        return t('last name');
      case 'first_name':
        return t('first name');
      case 'full_name':
        return t('full name');
      case 'email':
        return t('e-mail address');
      case 'phone':
        return t('phone number');
      case 'birth_date':
        return t('birth date');
      case 'address':
        return t('full address');
      case 'street':
        return t('street');
      case 'city':
        return t('city');
      case 'postcode':
        return t('postcode');
      case 'iban':
        return t('bank account');
      case 'card':
        return t('payment card');
      case 'national':
        return t('national identifier');
      default:
        return t('password or token');
    }
  }

  function leftOutReason(reason) {
    switch (reason) {
      case 'not_text':
        return t('the answer is not text');
      case 'encoded':
        return t('the backend compressed its answer');
      case 'partial':
        return t('the answer is a part of a document, or says that nothing changed');
      case 'too_large':
        return t('larger than a recording may hold');
      case 'full':
        return t('the recording is full');
      case 'interrupted':
        return t('cut before the end');
      case 'slash':
        return t('sent to the same address with or without its final slash, which rules do not tell apart');
      case 'saving':
        return t('it came while the recording was being saved');
      case 'method':
        return t('a method no rule answers');
      default:
        return t('no answer from the backend');
    }
  }

  function asks({ all_of, any_of }) {
    const parts = all_of.map(conditionLabel);
    if (any_of.length) parts.push(any_of.map(conditionLabel).join(t(' or ')));
    return parts.length ? t('if {0}', parts.join(t(' and '))) : t('no condition');
  }

  // What the server answered when it tried the save on a copy: said before the user asks for it.
  const refusal = $derived(replace ? view?.refusal_replacing : view?.refusal);
  const leftOut = $derived(Object.entries(view?.left_out ?? {}));
</script>

{#if !isMocked || view?.recording}
  <section class="recording-panel" aria-labelledby="{uid}-title" data-testid="recording-panel-{serviceName}">
    <div class="panel-header">
      <h4 id="{uid}-title">{t('Record and replay')}</h4>
      {#if view?.recording}
        <button
          type="button"
          class="btn btn-sm btn-outline"
          onclick={() => run(discardRecording)}
          disabled={busy}
          data-testid="recording-discard-button-{serviceName}"
        >
          {t('Discard the recording')}
        </button>
      {:else}
        <button
          type="button"
          class="btn btn-sm btn-primary"
          onclick={() => run(startRecording)}
          disabled={busy}
          data-testid="recording-start-button-{serviceName}"
        >
          {t('Record this service')}
        </button>
      {/if}
    </div>
    <p class="hint">
      {t(
        'Keeps every answer of the real service while your application calls it through Mimicway, then turns them into rules: this service then gives the same answers to the same requests, without its backend.',
      )}
    </p>

    {#if view?.recording}
      <div role="status" data-testid="recording-status-{serviceName}">
        <p>
          <strong>{t('Recording.')}</strong>
          {t(
            'Calls recorded: {0}. Distinct requests: {1}. Rules to save: {2}.',
            view.calls,
            view.requests,
            view.rule_count,
          )}
        </p>
        {#if view.changed}
          <p data-testid="recording-changed-{serviceName}">
            {tCount(
              view.changed,
              'One request got several answers: the last one is kept.',
              '{0} times, a request got another answer than before: the last one is kept.',
            )}
          </p>
        {/if}
        {#if view.ambiguous}
          <p data-testid="recording-ambiguous-{serviceName}">
            {tCount(
              view.ambiguous,
              'One request differs from another one only by what no rule can hold, a password for instance, and will get the same answer.',
              '{0} requests differ from others only by what no rule can hold, a password for instance, and will get the same answer.',
            )}
          </p>
        {/if}
        {#if view.partly_asked}
          <p data-testid="recording-partly-{serviceName}">
            {tCount(
              view.partly_asked,
              'The rule of one request asks for less than what it said (a list or a long text sent beside a password): a request that differs only there will get its answer.',
              'The rules of {0} requests ask for less than what they said (a list or a long text sent beside a password): a request that differs only there will get their answer.',
            )}
          </p>
        {/if}
        {#if leftOut.length}
          <p>{t('Relayed, but not recorded:')}</p>
          <ul data-testid="recording-left-out-{serviceName}">
            {#each leftOut as [reason, count] (reason)}
              <li>{tCount(count, '{0} call: {1}', '{0} calls: {1}', leftOutReason(reason))}</li>
            {/each}
          </ul>
        {/if}
      </div>
      <button
        type="button"
        class="btn btn-sm btn-outline"
        onclick={() => run(async () => {})}
        disabled={busy}
        data-testid="recording-refresh-button-{serviceName}"
      >
        {t('Refresh the recording')}
      </button>

      {#if view.rule_count === 0}
        <p class="hint" data-testid="recording-empty-{serviceName}">
          {t('Nothing recorded yet: use your application, then refresh.')}
        </p>
      {:else}
        <ul class="rules" data-testid="recording-rules-{serviceName}">
          {#each view.rules.slice(0, SHOWN) as rule, i (i)}
            <li>
              <code>{rule.method} {rule.sub_path}</code>
              <strong>{rule.status}</strong>
              {asks(rule.conditions)}
              {tCount(rule.calls, '({0} call)', '({0} calls)')}
              {#if rule.redirected_to.length}
                <span class="hint" data-testid="recording-redirect-{serviceName}-{i}">
                  {tCount(
                    rule.redirected_to.length,
                    'Sends the application to the service {1} in Mimicway, instead of the backend behind it.',
                    'Sends the application to the services {1} in Mimicway, instead of the backends behind them.',
                    rule.redirected_to.map((service) => service.name).join(', '),
                  )}
                </span>
              {/if}
            </li>
          {/each}
        </ul>
        {#if view.rule_count > SHOWN}
          <p class="hint">{t('And {0} more.', view.rule_count - SHOWN)}</p>
        {/if}
        <h5>{t('What is replaced')}</h5>
        <p class="hint">
          {t(
            "Mimicway writes fake data in place of a person's details and of the tokens it recognises in the requests and in the answers, the same everywhere for the same person. What this list does not show is written as it is: read the rules above, add the fields that are missing, and record with test data.",
          )}
        </p>
        {#if view.replaced.length}
          <ul class="replaced" data-testid="recording-replaced-{serviceName}">
            {#each view.replaced as { field, kind, values, chosen } (`${kind}:${field}`)}
              <li>
                <code>{fieldLabel(field)}</code>
                {#if kind}
                  {tCount(values, '{1} ({0} value)', '{1} ({0} values)', kindLabel(kind))}
                {:else}
                  {t('kept as it is')}
                {/if}
                <button
                  type="button"
                  class="btn btn-sm btn-outline"
                  onclick={() => choose(field, chosen ? 'detected' : 'kept')}
                  disabled={busy}
                  aria-label={chosen
                    ? t('Forget this choice: {0}', fieldLabel(field))
                    : t('Keep as it is: {0}', fieldLabel(field))}
                  data-testid="recording-field-{field}"
                >
                  {chosen ? t('Forget this choice') : t('Keep as it is')}
                </button>
              </li>
            {/each}
          </ul>
          {#if view.replaced_count > view.replaced.length}
            <p class="hint" data-testid="recording-replaced-more-{serviceName}">
              {t('And {0} more.', view.replaced_count - view.replaced.length)}
            </p>
          {/if}
        {/if}
        <form class="actions" onsubmit={add}>
          <label for="{uid}-field">{t('Field to replace')}</label>
          <input
            id="{uid}-field"
            type="text"
            bind:value={addedField}
            maxlength="200"
            autocomplete="off"
            data-testid="recording-add-field-{serviceName}"
          />
          <label for="{uid}-kind">{t('by a fake')}</label>
          <select id="{uid}-kind" bind:value={addedKind} data-testid="recording-add-kind-{serviceName}">
            {#each KINDS as kind (kind)}
              <option value={kind}>{kindLabel(kind)}</option>
            {/each}
          </select>
          <button
            type="submit"
            class="btn btn-sm btn-outline"
            disabled={busy || !addedField.trim()}
            data-testid="recording-add-button-{serviceName}"
          >
            {t('Replace this field')}
          </button>
        </form>
        {#if view.existing_rules > 0}
          <fieldset>
            <legend>{t('This service already has rules')}</legend>
            <label>
              <input type="radio" name="{uid}-existing" value={false} bind:group={replace} />
              {tCount(
                view.covered_rules,
                'Keep them first: {0} recorded rule would never answer after them, and is left out',
                'Keep them first: {0} recorded rules would never answer after them, and are left out',
              )}
            </label>
            <label>
              <input
                type="radio"
                name="{uid}-existing"
                value={true}
                bind:group={replace}
                data-testid="recording-replace-{serviceName}"
              />
              {t('Replace them with the recording (the backups keep them)')}
            </label>
          </fieldset>
        {/if}
        {#if refusal}
          <p class="error" role="status" data-testid="recording-refusal-{serviceName}">
            {t('Saving would be refused:')}
            {refusal}
          </p>
        {/if}
        <div class="actions">
          <button
            type="button"
            class="btn btn-sm btn-primary"
            onclick={() => save(true)}
            disabled={busy}
            data-testid="recording-mock-button-{serviceName}"
          >
            {t('Save and answer with the recording')}
          </button>
          <button
            type="button"
            class="btn btn-sm btn-outline"
            onclick={() => save(false)}
            disabled={busy}
            data-testid="recording-save-button-{serviceName}"
          >
            {t('Save the rules only')}
          </button>
        </div>
      {/if}
    {/if}

    {#if error}
      <p class="error" role="alert" data-testid="recording-error-{serviceName}">{textOf(error)}</p>
    {/if}
  </section>
{/if}

<style>
  .recording-panel {
    background: var(--color-surface);
    border: var(--line-thin) solid var(--color-border);
    border-radius: var(--radius-m);
    padding: var(--space-4) var(--space-5);
    margin-top: var(--space-4);
    font-size: var(--text-s);
    overflow-wrap: anywhere;
  }

  .panel-header,
  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-3);
  }

  form.actions {
    margin: var(--space-2) 0 var(--space-4);
  }

  .panel-header {
    justify-content: space-between;
  }

  h4 {
    margin: 0;
    font-size: var(--text-l);
  }

  h5 {
    margin: var(--space-4) 0 0;
    font-size: var(--text-m);
  }

  .replaced li {
    margin: var(--space-1) 0;
  }

  p,
  ul,
  fieldset {
    margin: var(--space-2) 0;
  }

  ul {
    padding-left: var(--space-5);
  }

  fieldset {
    border: var(--line-thin) solid var(--color-border);
    border-radius: var(--radius-m);
  }

  label {
    display: block;
    margin: var(--space-1) 0;
  }

  .hint {
    color: var(--color-text-muted);
  }

  .error {
    color: var(--color-danger);
  }
</style>
