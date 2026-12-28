<script>
  // Observation of the traffic of a pure proxy service (is_mocked=false, src/server/observation.rs), and rule
  // suggestions computed from what it captured. The user turns observation on and off and refreshes the suggestions and
  // the status (no background polling), so the cost follows actual use, as for UrlHealthBadge.svelte.
  //
  // Two modes, chosen when observation is turned on and switched while it runs (decision 4). Manual: nothing is created
  // without a click. Automatic: the server sends the application through Mimicway, creates a proxy service in front of
  // each address the responses name, observes it in turn, and saves the suggested rules (src/server/automatic.rs); the
  // panel says what it created and saved, its bounds and what it left out, from GET /api/observation/status. On the
  // service automatic mode was turned on for, two buttons act on the whole chain: switch every service of it to mock
  // (the toggle of each), and undo, which removes what automatic mode wrote and nobody changed.
  //
  // "Use this suggestion" does not create the rule: it fills the rule form (RuleForm.svelte, through onUseSuggestion
  // in ServiceDetail.svelte), so that the user reviews it and saves it through the usual checks (validation on the
  // server, conflict check), rather than through a one-click endpoint that would skip them.
  //
  // A suggestion stands for a route: the server groups the observed paths under a pattern (`/orders/{id}`), listed with
  // a few of the paths it covers, so the user sees what the pattern was inferred from. A route whose calls each name a
  // SOAP operation gets one suggestion per operation, whose rules all carry that operation as a condition.
  //
  // A rule may carry several conditions (`conditions`, all_of and any_of): the operation, then the value that leads to
  // its response, or the values when several lead to it. The summary names the operation once, beside the route, and
  // says the rest in words; the draft passed to the rule form carries every condition.
  //
  // The backends named in the responses (a directory's addresses, links, redirects) come with them: the application
  // calls those directly, past Mimicway. "Create a proxy service in front of it" opens the usual service form filled
  // (onCreateService, App.svelte); "Create the services in one go" lists one service per line, each sent like the
  // form's and judged by the same checks (LinkedServicesCreator.svelte). Once a service exists, the server writes the
  // suggested rules with its address in Mimicway instead of the backend's.
  //
  // The calls kept, failed relays included, are read one by one below the suggestions (ObservedCalls.svelte).
  import {
    observeService,
    unobserveService,
    undoAutomaticObservation,
    toggleService,
    getObservationStatus,
    getServiceSuggestions,
    getLinkedBackends,
  } from '../api.js';
  import { conditionLabel, sourceLabel } from '../condition-labels.js';
  import { t, tCount, say, sayCount, textOf, reasonOf } from '../i18n.svelte.js';
  import { fieldLabel } from '../replaced-fields.js';
  import ObservedCalls from './ObservedCalls.svelte';
  import LinkedServicesCreator from './LinkedServicesCreator.svelte';
  import { toServiceDraft } from '../service-draft.js';

  let {
    serviceName,
    groupName = null,
    isMocked = true,
    onUseSuggestion = () => {},
    onCreateService = () => {},
    onServicesCreated = () => {},
    onServicesChanged = () => {},
    onNotify = () => {},
    // From the configuration (ServiceDetail.svelte): the services of the group whose mark names this service's
    // observation, whether this service holds rules that observation wrote, and the observation that created this
    // service, if one did. The buttons of the chain show whenever there is something to undo, in any mode, mocked
    // included, and a service created by an observation offers the undo of that observation, even once its first
    // service is renamed or deleted.
    chain = [],
    ownMarked = false,
    createdBy = null,
  } = $props();

  let observing = $state(false);
  // The mode of the running observation, and the one chosen before turning it on.
  let mode = $state('manual');
  let automaticChosen = $state(false);
  // What the server says of automatic mode for this service (`automatic` in the status), null in manual mode.
  let automatic = $state(null);
  // The observation whose undo awaits a confirmation, null when none does.
  let confirmUndo = $state(null);
  let chainBusy = $state(false);
  // What undoing removed and kept: one message each, or none.
  let chainMessage = $state([]);
  let statusLoaded = $state(false);
  let toggling = $state(false);
  let suggestions = $state([]);
  let linkedBackends = $state([]);
  let loadingSuggestions = $state(false);
  let error = $state('');

  async function refreshStatus() {
    if (isMocked) return;
    const name = serviceName;
    const group = groupName ?? null;
    try {
      const active = await getObservationStatus();
      const entry = active.find((e) => e.service_name === name && (e.group_name ?? null) === group);
      observing = !!entry;
      mode = entry?.mode ?? 'manual';
      automatic = entry?.automatic ?? null;
    } catch {
      // Not critical: keep the last known status rather than block the panel on a passing network error.
    } finally {
      statusLoaded = true;
    }
  }
  $effect(() => {
    refreshStatus();
  });

  async function handleToggleObserve() {
    const name = serviceName;
    const group = groupName;
    const chosen = automaticChosen ? 'automatic' : 'manual';
    toggling = true;
    error = '';
    try {
      if (observing) {
        await unobserveService(name, group);
        observing = false;
        automatic = null;
        suggestions = [];
        linkedBackends = [];
      } else {
        await observeService(name, group, chosen);
        observing = true;
        mode = chosen;
        // What automatic mode belongs to and its bounds come from the status.
        if (chosen === 'automatic') await refreshStatus();
      }
    } catch (e) {
      error = reasonOf(e);
    } finally {
      toggling = false;
    }
  }

  async function handleSwitchMode() {
    const name = serviceName;
    const group = groupName;
    const next = mode === 'automatic' ? 'manual' : 'automatic';
    toggling = true;
    error = '';
    try {
      await observeService(name, group, next);
      mode = next;
      await refreshStatus();
    } catch (e) {
      error = reasonOf(e);
    } finally {
      toggling = false;
    }
  }

  // The service automatic mode was turned on for, the first of its chain: the buttons that act on the chain are here.
  function isRoot() {
    return (
      !!automatic &&
      automatic.root?.name === serviceName &&
      (automatic.root?.group_name ?? null) === (groupName ?? null)
    );
  }

  // Something this service's observation wrote is there to mock or undo.
  function hasChain() {
    return isRoot() || chain.length > 0 || ownMarked;
  }

  function own() {
    return { name: serviceName, group_name: groupName ?? null };
  }

  // The observation that created this service, when it is not this service's own.
  function creator() {
    if (!createdBy) return null;
    const same = createdBy.name === serviceName && (createdBy.group_name ?? null) === (groupName ?? null);
    return same ? null : createdBy;
  }

  async function handleMockChain() {
    const name = serviceName;
    const group = groupName;
    const members = [name, ...new Set([...chain, ...(automatic?.services ?? [])])];
    chainBusy = true;
    error = '';
    chainMessage = [];
    try {
      for (const member of members) {
        await toggleService(member, group, true);
      }
      // Said by the application: once the service is mocked, this panel shows the undo only.
      onNotify(
        sayCount(members.length, 'The service is mocked.', 'The {0} services of the chain are mocked.'),
        'success',
      );
      onServicesChanged();
    } catch (e) {
      error = reasonOf(e);
    } finally {
      chainBusy = false;
    }
  }

  async function handleUndo(observation) {
    const name = observation.name;
    const group = observation.group_name ?? null;
    confirmUndo = null;
    chainBusy = true;
    error = '';
    chainMessage = [];
    try {
      const undone = await undoAutomaticObservation(name, group);
      const removed = undone.services_removed ?? [];
      const kept = undone.services_kept ?? [];
      chainMessage = [
        say('Removed: {0} services ({1}), {2} rules.', removed.length, removed.join(', ') || '-', undone.rules_removed),
        kept.length || undone.rules_kept
          ? say(
              'Kept, changed by a user: {0} services ({1}), {2} rules.',
              kept.length,
              kept.join(', ') || '-',
              undone.rules_kept,
            )
          : null,
      ].filter(Boolean);
      await refreshStatus();
      onServicesChanged();
    } catch (e) {
      error = reasonOf(e);
    } finally {
      chainBusy = false;
    }
  }

  function notCreatedReason(reason) {
    switch (reason) {
      case 'target':
        return t('outside the targets allowed (PROXY_ALLOWED_TARGETS)');
      case 'invalid':
        return t('the service form would refuse it');
      case 'local':
        return t('Mimicway itself, or an address of the machine it runs on');
      case 'unresolved':
        return t('a name Mimicway cannot resolve');
      default:
        return t('a limit of the configuration');
    }
  }

  async function refreshSuggestions() {
    const name = serviceName;
    const group = groupName;
    loadingSuggestions = true;
    error = '';
    try {
      [suggestions, linkedBackends] = await Promise.all([
        getServiceSuggestions(name, group),
        getLinkedBackends(name, group),
      ]);
      // In automatic mode the server creates services and saves rules meanwhile: the list and the status follow.
      if (mode === 'automatic') {
        await refreshStatus();
        onServicesChanged();
      }
    } catch (e) {
      error = reasonOf(e);
    } finally {
      loadingSuggestions = false;
    }
  }

  // Services created in one go: the list of services learns them, and the suggestions, read again, send the
  // application to them.
  function handleCreated(created) {
    onServicesCreated(created);
    refreshSuggestions();
  }

  function serviceNames(refs) {
    return (refs ?? []).map((r) => r.name).join(', ');
  }

  // Every condition of a rule; a server that only sends `condition` still gives its one condition.
  function ruleConditions(rule) {
    return rule.conditions ?? { all_of: rule.condition ? [rule.condition] : [], any_of: [] };
  }

  // The condition that names the suggestion's SOAP operation, said once beside the route rather than on each rule.
  function isOperation(suggestion, condition) {
    return (
      !!suggestion.operation &&
      condition.source?.type === 'XPath' &&
      condition.operator?.type === 'Exists' &&
      condition.source?.key === `Envelope/Body/${suggestion.operation}`
    );
  }

  // A rule that repeats a list carries the script that writes its blocks: the form opens on the advanced template,
  // where the body reads the script's result, with the script switched on.
  function toRuleDraft(rule) {
    const conditions = ruleConditions(rule);
    return {
      name: '',
      method: rule.method,
      sub_path: rule.sub_path,
      action: 'mock',
      script: rule.script ?? null,
      response_mode: rule.script ? 'advanced' : null,
      conditions: {
        all_of: conditions.all_of.map((c) => $state.snapshot(c)),
        any_of: conditions.any_of.map((c) => $state.snapshot(c)),
      },
      response: rule.response,
    };
  }

  // The values a rule accepts for one field, said as one condition: `"orders" or "ordersV2"`.
  function anyOfSummary(conditions) {
    const first = conditions[0];
    return t(
      '{0} "{1}" is {2}',
      sourceLabel(first.source?.type),
      first.source?.key,
      conditions.map((c) => t('"{0}"', c.operator?.value)).join(t(' or ')),
    );
  }

  function leftOutStatuses(suggestion) {
    return suggestion.left_out.map((l) => l.status).join(', ');
  }

  function leftOutCount(suggestion) {
    return suggestion.left_out.reduce((sum, l) => sum + l.count, 0);
  }

  // An echo rule's body alternates literal text and the expression that repeats the request value: both are shown,
  // so that the preview reads as the template it is.
  function bodyPreview(rule) {
    const text = (rule.response?.body ?? [])
      .map((f) => (f.type === 'Literal' ? f.value : f.type === 'Template' ? f.template : ''))
      .join('');
    return text.length > 120 ? `${text.slice(0, 120)}…` : text;
  }

  // A field of the request in plain words: its kind, and its name; for a field of the body, the last name of its path
  // (`ref` for `Envelope/Body/GetStatus/ref`), what the request calls it.
  function fieldName(source) {
    const key = source?.key ?? '';
    const name = source?.type === 'XPath' || source?.type === 'JsonPointer' ? key.split('/').pop() : key;
    return t('{0} "{1}"', sourceLabel(source?.type), name.replaceAll('~1', '/').replaceAll('~0', '~'));
  }

  // What the response of a rule without condition takes from each request: the fields it repeats, and the list of the
  // request it writes one block per item of. A server that only sends `echo` still names its one field.
  function repeatSummary(rule) {
    const repeats = rule.repeats ?? (rule.echo ? [rule.echo] : []);
    const parts = [];
    if (repeats.length) parts.push(t('the response repeats {0}', repeats.map(fieldName).join(t(' and '))));
    if (rule.list) {
      const items = (rule.list.items?.key ?? '').split('/').pop();
      parts.push(
        t(
          'the response writes one block per "{0}" of the request, with its {1}',
          items,
          rule.list.fields.map((f) => t('"{0}"', f)).join(t(' and ')),
        ),
      );
    }
    return t('no condition: {0} ({1} calls)', parts.join(t('; ')), rule.sample_count);
  }

  // `Rules` carries what the three outcomes of 0.5.0 could not say; its rules read like the others.
  function rulesOf(suggestion) {
    return suggestion.rules ?? [suggestion.rule];
  }

  function ruleSummary(suggestion, rule) {
    const { all_of, any_of } = ruleConditions(rule);
    const parts = all_of.filter((c) => !isOperation(suggestion, c)).map(conditionLabel);
    if (any_of.length) parts.push(anyOfSummary(any_of));
    if (parts.length) return t('if {0}', parts.join(t(' and ')));
    if (rule.repeats?.length || rule.list || rule.echo) return repeatSummary(rule);
    return t('no condition ({0} identical calls)', rule.sample_count);
  }
</script>

{#snippet undoButton(observation, label, testid)}
  {#if confirmUndo && confirmUndo.name === observation.name}
    <span>{t('Remove what automatic mode created and nobody changed?')}</span>
    <button
      type="button"
      class="btn btn-sm btn-danger"
      onclick={() => handleUndo(observation)}
      disabled={chainBusy}
      data-testid="{testid}-confirm-{serviceName}"
    >
      {t('Remove')}
    </button>
    <button type="button" class="btn btn-sm btn-outline" onclick={() => (confirmUndo = null)}>
      {t('Cancel')}
    </button>
  {:else}
    <button
      type="button"
      class="btn btn-sm btn-outline"
      onclick={() => (confirmUndo = observation)}
      disabled={chainBusy}
      data-testid="{testid}-{serviceName}"
    >
      {label}
    </button>
  {/if}
{/snippet}

{#snippet chainActions(withMock)}
  {#if hasChain()}
    <div class="panel-actions">
      {#if withMock}
        <button
          type="button"
          class="btn btn-sm btn-outline"
          onclick={handleMockChain}
          disabled={chainBusy}
          data-testid="observation-mock-chain-button-{serviceName}"
        >
          {t('Switch the whole chain to mock')}
        </button>
      {/if}
      {@render undoButton(own(), t('Undo automatic mode'), 'observation-undo-button')}
    </div>
  {/if}
  {#if creator()}
    <div class="panel-actions" data-testid="observation-created-by-{serviceName}">
      <span>{t('Created by the automatic observation of {0}.', creator().name)}</span>
      {@render undoButton(creator(), t('Undo that observation'), 'observation-undo-creator-button')}
    </div>
  {/if}
{/snippet}

{#if !isMocked}
  <section
    class="observation-panel"
    aria-label={t('Observation of the proxied traffic')}
    data-testid="observation-panel-{serviceName}"
  >
    <div class="panel-header">
      <h4>{t('Rule suggestions from real traffic')}</h4>
      <button
        type="button"
        class="btn btn-sm {observing ? 'btn-outline' : 'btn-primary'}"
        onclick={handleToggleObserve}
        disabled={toggling || !statusLoaded}
        data-testid="observation-toggle-button-{serviceName}"
      >
        {observing ? t('Stop observing') : t('Observe this service')}
      </button>
    </div>
    <p class="panel-hint">
      {t(
        'Captures bounded copies of requests and responses while this service is a pure proxy, to suggest mock rules from calls actually observed. Switched on by you only, or by the automatic mode of an observation for the services it creates.',
      )}
    </p>
    {#if !observing}
      <label class="mode-choice">
        <input
          type="checkbox"
          bind:checked={automaticChosen}
          disabled={toggling || !statusLoaded}
          data-testid="observation-automatic-choice-{serviceName}"
        />
        {t('Automatic mode')}
      </label>
      <p class="panel-hint">
        {t(
          'In automatic mode, Mimicway sends the application through itself for the next step, creates a proxy service in front of each address the responses name, observes it in turn and saves the suggested rules, without a click. It never changes a rule you wrote or changed. Needs the right to create a service in this group.',
        )}
      </p>
    {:else}
      <div class="mode-line" data-testid="observation-mode-{serviceName}">
        <span>{mode === 'automatic' ? t('Mode: automatic') : t('Mode: manual')}</span>
        <button
          type="button"
          class="btn btn-sm btn-outline"
          onclick={handleSwitchMode}
          disabled={toggling}
          data-testid="observation-switch-mode-button-{serviceName}"
        >
          {mode === 'automatic' ? t('Switch to manual mode') : t('Switch to automatic mode')}
        </button>
      </div>
    {/if}
    {#if automatic}
      <div class="automatic-status" role="status" data-testid="observation-automatic-status-{serviceName}">
        {#if !isRoot()}
          <p>{t('Part of the automatic observation of {0}.', automatic.root?.name)}</p>
        {/if}
        <p>
          {t('{0} of {1} services created by this observation.', automatic.services_created, automatic.max_services)}
          {#if automatic.services_bound_reached}
            {t('The limit is reached: no more services are created.')}
          {/if}
        </p>
        <p>
          {t('{0} of {1} rules written in this service.', automatic.rules_written, automatic.max_rules)}
          {#if automatic.rules_bound_reached}
            {t('The limit is reached: suggested rules were left out.')}
          {/if}
        </p>
        {#each automatic.per_value_routes ?? [] as route (route)}
          <p data-testid="observation-per-value-{serviceName}">
            {t('{0} answers any name: only the names seen are mocked.', route)}
          </p>
        {/each}
        {#if automatic.unreached_rules > 0}
          <p>
            {tCount(
              automatic.unreached_rules,
              'A suggested rule was not saved: it would send the application to an address no service reaches.',
              '{0} suggested rules were not saved: they would send the application to an address no service reaches.',
            )}
          </p>
        {/if}
        {#if automatic.rules_refused}
          <p>{t('The last save of the rules was refused by a limit of the configuration.')}</p>
        {/if}
        {#if automatic.not_created?.length}
          <ul class="not-created">
            {#each automatic.not_created as refused (refused.target)}
              <li>{t('No service for {0}: {1}.', refused.target, notCreatedReason(refused.reason))}</li>
            {/each}
          </ul>
        {/if}
      </div>
    {/if}
    {@render chainActions(true)}
    {#if chainMessage.length}
      <p class="panel-hint" role="status" data-testid="observation-chain-message-{serviceName}">
        {chainMessage.map(textOf).join(' ')}
      </p>
    {/if}

    {#if observing}
      <div class="panel-actions">
        <button
          type="button"
          class="btn btn-sm btn-outline"
          onclick={refreshSuggestions}
          disabled={loadingSuggestions}
          data-testid="observation-refresh-suggestions-button-{serviceName}"
        >
          {loadingSuggestions ? t('Loading...') : t('Refresh the suggestions')}
        </button>
      </div>

      {#if suggestions.length === 0 && !loadingSuggestions}
        <p class="panel-empty" data-testid="observation-suggestions-empty-{serviceName}">
          {t('No suggestion yet: call this service through the proxy several times, then refresh.')}
        </p>
      {/if}

      {#each suggestions as suggestion, i (i)}
        {#if suggestion.sub_path !== '/' && (suggestion.path_count > 1 || suggestion.paths[0] !== suggestion.sub_path)}
          <p class="suggestion-paths" data-testid="observation-suggestion-paths-{serviceName}-{i}">
            {tCount(
              suggestion.path_count,
              '{1} {2} stands for the observed path {3}',
              '{1} {2} groups {0} observed paths, such as {3}',
              suggestion.method,
              suggestion.sub_path,
              suggestion.paths.slice(0, 3).join(', '),
            )}
          </p>
        {/if}
        {#if suggestion.operation}
          <p class="suggestion-paths" data-testid="observation-suggestion-operation-{serviceName}-{i}">
            {t('SOAP operation {0}: its rules answer only the calls that name it.', suggestion.operation)}
          </p>
        {/if}
        {#if suggestion.left_out?.length}
          <p class="suggestion-paths" data-testid="observation-suggestion-left-out-{serviceName}-{i}">
            {tCount(
              leftOutCount(suggestion),
              '{0} call was left out: it got a server error ({1}) that nothing in the request explains.',
              '{0} calls were left out: they got server errors ({1}) that nothing in the request explains.',
              leftOutStatuses(suggestion),
            )}
          </p>
        {/if}
        {#if suggestion.truncated_request_bodies}
          <p class="suggestion-paths" data-testid="observation-suggestion-truncated-{serviceName}-{i}">
            {tCount(
              suggestion.truncated_request_bodies,
              '{0} request body was cut at the size limit of observation: its fields could not be read.',
              '{0} request bodies were cut at the size limit of observation: their fields could not be read.',
            )}
          </p>
        {/if}
        {#if suggestion.non_utf8_request_bodies}
          <p class="suggestion-paths" data-testid="observation-suggestion-non-utf8-{serviceName}-{i}">
            {tCount(
              suggestion.non_utf8_request_bodies,
              '{0} request body is in another encoding than UTF-8: its fields could not be read, and no rule can read them.',
              '{0} request bodies are in another encoding than UTF-8: their fields could not be read, and no rule can read them.',
            )}
          </p>
        {/if}
        {#if suggestion.replaced?.length}
          <p class="suggestion-paths" data-testid="observation-suggestion-replaced-{serviceName}-{i}">
            {t(
              "Fake data takes the place of a person's details and of the tokens in these rules: {0}.",
              suggestion.replaced.map(fieldLabel).join(', '),
            )}
          </p>
        {/if}
        {#if suggestion.merged}
          <p class="suggestion-paths" data-testid="observation-suggestion-merged-{serviceName}-{i}">
            {tCount(
              suggestion.merged,
              "{0} other answer depended only on a person's details: no rule gives it.",
              "{0} other answers depended only on a person's details: no rule gives them.",
            )}
          </p>
        {/if}
        {#if suggestion.outcome === 'VarianceUnexplained'}
          <p class="panel-unexplained" role="status" data-testid="observation-suggestion-unexplained-{serviceName}-{i}">
            <code>
              {`${suggestion.method ?? ''} ${suggestion.sub_path ?? ''}${suggestion.operation ? ` ${suggestion.operation}` : ''}`}
            </code>
            {t(
              'Varying responses observed ({0} calls, {1} distinct responses) but no field of the request tells them apart reliably: no rule suggested.',
              suggestion.sample_count,
              suggestion.response_class_count,
            )}
          </p>
        {:else}
          {#each rulesOf(suggestion) as rule, j (j)}
            <div class="suggestion-card" data-testid="observation-suggestion-{serviceName}-{i}-{j}">
              <div class="suggestion-summary">
                <code>{rule.method} {rule.sub_path}</code>
                <span class="suggestion-condition">{ruleSummary(suggestion, rule)}</span>
              </div>
              <div class="suggestion-response">
                <span class="suggestion-status">{rule.response.status}</span>
                <code class="suggestion-body">{bodyPreview(rule)}</code>
              </div>
              {#if rule.list?.max_items != null}
                <p class="suggestion-redirect" data-testid="observation-suggestion-max-items-{serviceName}-{i}-{j}">
                  {t(
                    'Its script writes {0} items at most: a longer list gets the response without its blocks.',
                    rule.list.max_items,
                  )}
                </p>
              {/if}
              {#if rule.redirected_to?.length}
                <p class="suggestion-redirect" data-testid="observation-suggestion-redirect-{serviceName}-{i}-{j}">
                  {tCount(
                    rule.redirected_to.length,
                    'Sends the application to the service {1} in Mimicway, instead of the backend behind it.',
                    'Sends the application to the services {1} in Mimicway, instead of the backends behind them.',
                    serviceNames(rule.redirected_to),
                  )}
                </p>
              {/if}
              <button
                type="button"
                class="btn btn-sm btn-primary"
                onclick={() => onUseSuggestion(toRuleDraft(rule))}
                data-testid="observation-use-suggestion-{serviceName}-{i}-{j}"
              >
                {t('Use this suggestion')}
              </button>
            </div>
          {/each}
        {/if}
      {/each}

      {#if linkedBackends.length > 0}
        <div class="linked-backends" data-testid="observation-linked-backends-{serviceName}">
          <h5>{t('Backends named in the responses')}</h5>
          <p class="panel-hint">
            {t(
              'The application calls these addresses directly, past Mimicway. Put a proxy service in front of one, then refresh: the suggested rules send the application to it.',
            )}
          </p>
          <ul>
            {#each linkedBackends as backend, k (backend.origin)}
              <li class="linked-backend" data-testid="observation-linked-backend-{serviceName}-{k}">
                <code>{backend.origin}</code>
                <span class="linked-backend-detail">
                  {t('named by {0}, such as {1}', backend.routes.join(', '), backend.addresses[0])}
                </span>
                {#if backend.served_by.length}
                  <span class="linked-backend-detail">
                    {tCount(
                      backend.served_by.length,
                      'Served by the service {1}.',
                      'Served by the services {1}.',
                      serviceNames(backend.served_by),
                    )}
                  </span>
                {/if}
                {#if backend.draft}
                  <button
                    type="button"
                    class="btn btn-sm btn-outline"
                    onclick={() => onCreateService(toServiceDraft(backend.draft))}
                    data-testid="observation-create-service-{serviceName}-{k}"
                  >
                    {t('Create a proxy service in front of it')}
                  </button>
                {/if}
              </li>
            {/each}
          </ul>
          <LinkedServicesCreator {serviceName} backends={linkedBackends} onCreated={handleCreated} />
        </div>
      {/if}

      <ObservedCalls {serviceName} {groupName} />
    {/if}

    {#if error}
      <p class="panel-error" role="alert" data-testid="observation-error-{serviceName}">{textOf(error)}</p>
    {/if}
  </section>
{:else if hasChain() || creator()}
  <section
    class="observation-panel"
    aria-label={t('Automatic mode')}
    data-testid="observation-automatic-mocked-{serviceName}"
  >
    {@render chainActions(false)}
    {#if chainMessage.length}
      <p class="panel-hint" role="status" data-testid="observation-chain-message-{serviceName}">
        {chainMessage.map(textOf).join(' ')}
      </p>
    {/if}
    {#if error}
      <p class="panel-error" role="alert" data-testid="observation-error-{serviceName}">{textOf(error)}</p>
    {/if}
  </section>
{/if}

<style>
  .observation-panel {
    background: var(--color-surface);
    border: var(--line-thin) solid var(--color-border);
    border-radius: var(--radius-m);
    padding: var(--space-4) var(--space-5);
    margin-top: var(--space-4);
  }

  .panel-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--space-3);
  }

  .panel-header h4 {
    margin: 0;
    font-size: var(--text-l);
  }

  .panel-hint {
    margin: var(--space-2) 0 0;
    font-size: var(--text-s);
    color: var(--color-text-muted);
  }

  .panel-actions {
    margin-top: var(--space-3);
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
  }

  .mode-choice {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin-top: var(--space-3);
  }

  .mode-line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-3);
    margin-top: var(--space-3);
  }

  .automatic-status {
    margin-top: var(--space-3);
    font-size: var(--text-s);
    overflow-wrap: anywhere;
  }

  .automatic-status p,
  .automatic-status ul {
    margin: var(--space-1) 0 0;
  }

  .suggestion-paths {
    margin: var(--space-4) 0 0;
    font-size: var(--text-s);
    color: var(--color-text-muted);
    overflow-wrap: anywhere;
  }

  .panel-empty,
  .panel-unexplained {
    margin: var(--space-3) 0 0;
    font-size: var(--text-m);
    color: var(--color-text-muted);
  }

  .suggestion-card {
    margin-top: var(--space-3);
    padding: var(--space-3);
    border: var(--line-thin) solid var(--color-border);
    border-radius: var(--radius-m);
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: var(--space-1-5);
  }

  .suggestion-summary {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    flex-wrap: wrap;
  }

  .suggestion-condition {
    font-size: var(--text-s);
    color: var(--color-text-muted);
  }

  .suggestion-response {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }

  .suggestion-status {
    font-weight: var(--weight-heavy);
    font-size: var(--text-s);
    padding: var(--space-0-5) var(--space-2);
    border-radius: var(--radius-m);
    background: var(--color-bg);
  }

  .suggestion-body {
    font-size: var(--text-s);
    background: var(--color-bg);
    padding: var(--space-0-5) var(--space-1-5);
    border-radius: var(--radius-s);
    overflow-wrap: anywhere;
  }

  .suggestion-redirect {
    margin: 0;
    font-size: var(--text-s);
    color: var(--color-text-muted);
  }

  .linked-backends {
    margin-top: var(--space-5);
  }

  .linked-backends h5 {
    margin: 0;
    font-size: var(--text-m);
  }

  .linked-backends ul {
    list-style: none;
    margin: var(--space-3) 0 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

  .linked-backend {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: var(--space-1);
    overflow-wrap: anywhere;
  }

  .linked-backend-detail {
    font-size: var(--text-s);
    color: var(--color-text-muted);
  }

  code {
    font-size: var(--text-s);
  }

  .panel-error {
    margin: var(--space-3) 0 0;
    font-size: var(--text-s);
    color: var(--color-danger);
  }
</style>
