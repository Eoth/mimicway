<script>
  import { tick } from 'svelte';
  import { MediaQuery } from 'svelte/reactivity';
  import { withoutMarks } from './lib/automatic-marks.js';
  import {
    getServices,
    putConfig,
    compareConfig,
    toggleService,
    createService,
    resetConfig,
    getAuthStatus,
    endSession,
    validateToken,
    getGroups,
    getMessagingStatus,
    getTcpStatus,
    getVersion,
    getConfigSource,
  } from './lib/api.js';
  import { auth, isLoggedIn, setAuth, logout } from './lib/auth.svelte.js';
  import { comeBack, takeReturn } from './lib/sign-in.js';
  import ServiceList from './lib/components/ServiceList.svelte';
  import SituationBar from './lib/components/SituationBar.svelte';
  import ServiceDetail from './lib/components/ServiceDetail.svelte';
  import ApiImporter from './lib/components/ApiImporter.svelte';
  import ServiceForm from './lib/components/ServiceForm.svelte';
  import Notification from './lib/components/Notification.svelte';
  import RequestLog from './lib/components/RequestLog.svelte';
  import LoginForm from './lib/components/LoginForm.svelte';
  import GroupManager from './lib/components/GroupManager.svelte';
  import BackupManager from './lib/components/BackupManager.svelte';
  import ConfirmDialog from './lib/components/ConfirmDialog.svelte';
  import { t, getLocale, setLocale, LOCALES, say, reasonOf, SaidError } from './lib/i18n.svelte.js';
  import { exportAs } from './lib/export-file.js';
  import { applyTheme, initialTheme, saveTheme } from './lib/theme.js';
  import { requestLogFilters, clearFilters } from './lib/log-filters.svelte.js';
  import { ruleFromRequest } from './lib/rule-from-request.js';
  import { parseExact } from './lib/exact-json.js';
  import { findRemovedScriptBlock } from './lib/removed-script-blocks.js';
  import { isTutorialOff } from './lib/tutorial-state.js';

  let services = $state([]);
  let resetPending = $state(false);
  let groups = $state([]);
  // False on a binary built without the "messaging-kafka" feature: the Kafka messages button stays hidden rather than
  // leading to a view that fails (404).
  let messagingAvailable = $state(false);
  // The same guard, for the "tcp-mock" feature.
  let tcpAvailable = $state(false);
  // These screens are loaded when they open: most instances have none of them.
  const messagingLog = () => import('./lib/components/MessagingLog.svelte');
  const apiTokenManager = () => import('./lib/components/ApiTokenManager.svelte');
  const auditLog = () => import('./lib/components/AuditLog.svelte');
  const tcpServiceManager = () => import('./lib/components/TcpServiceManager.svelte');
  let notification = $state({ message: '', type: 'info', visible: false });
  let selectedService = $state(null);
  // A name alone does not identify a service (two groups may each hold one of that name): the group is kept next to
  // the selected name, so that currentService, handleServiceUpdate and handleServiceDelete find the right service.
  let selectedServiceGroup = $state(null);
  let view = $state('list');

  // One page, no router: the browser keeps its scroll position when the screen changes. Each screen opens at its top,
  // and the list comes back where it was left. The position of the list is read before the DOM changes ($effect.pre),
  // while the page still has the height of the list; the new one is set once the new screen is in place ($effect).
  let shownView = 'list';
  let listScroll = 0;
  $effect.pre(() => {
    if (view !== shownView && shownView === 'list') listScroll = window.scrollY;
  });
  $effect(() => {
    if (view === shownView) return;
    shownView = view;
    window.scrollTo(0, view === 'list' ? listScroll : 0);
  });

  let loading = $state(true);
  let darkMode = $state(initialTheme() === 'dark');

  $effect(() => {
    applyTheme(darkMode ? 'dark' : 'light');
    saveTheme(darkMode ? 'dark' : 'light');
  });

  // Why the return from the provider signed nobody in, and whether someone just signed out: the login screen says so.
  let signInError = $state('');
  let signedOut = $state(false);

  async function init() {
    try {
      const status = await getAuthStatus();
      auth.enabled = status.enabled;
      auth.showResetButton = status.show_reset_button;
      auth.provider = status.provider ?? null;
    } catch {
      auth.enabled = false;
      auth.showResetButton = false;
    }

    const back = auth.provider && takeReturn();
    if (back) {
      try {
        setAuth(await comeBack(back));
      } catch (e) {
        signInError = reasonOf(e);
      }
    }

    const params = new URLSearchParams(window.location.search);
    const silentToken = params.get('token');
    if (silentToken && auth.enabled && !auth.provider) {
      window.history.replaceState({}, '', window.location.pathname);
      try {
        const result = await validateToken(silentToken);
        setAuth(result);
      } catch {
        showNotification(say('Invalid token'), 'error');
      }
    }

    if (isLoggedIn()) {
      await loadData();
    }
    loading = false;
  }

  // The version of the server, shown at the foot of the page: asked of the server, which may not be where the UI's
  // files come from, and only once signed in, since the server tells it to no one else. '' while unknown, and when
  // the server does not tell: the page then has no footer, and that is not an error to report.
  // Asked again each time the data is loaded (start, sign-in, import), never kept from a previous session: a server
  // replaced while the page stayed open is named as it is at the next sign-in.
  let version = $state('');

  // Which optional screens the user may open: asked again each time the data is loaded, like the version, since both
  // answers depend on the binary and on who is signed in. An answer that arrives once someone else has signed in is
  // dropped.
  async function loadOptionalScreens() {
    const session = auth.token;
    const [messaging, tcp] = await Promise.all([
      // 404 on a binary built without the "messaging-kafka" feature: the expected default, not an error to show. The
      // log and the simulation of a message are for super-admins only, where the status answers anyone signed in.
      Promise.resolve()
        .then(() => getMessagingStatus())
        .then((status) => !!status?.available && (!auth.enabled || auth.isSuperAdmin))
        .catch(() => false),
      // 200, with a list that may be empty, on a binary built with "tcp-mock"; 404 otherwise. With authentication, 403
      // for a user who is not a super-admin: the page would refuse them everything.
      Promise.resolve()
        .then(() => getTcpStatus())
        .then(() => true)
        .catch(() => false),
    ]);
    if (auth.token !== session) return;
    messagingAvailable = messaging;
    tcpAvailable = tcp;
  }

  async function loadVersion() {
    try {
      const answer = await getVersion();
      version = typeof answer?.version === 'string' ? answer.version : '';
    } catch {
      version = '';
    }
  }

  // Set when the mocks come from files, which nothing here changes.
  let source = $state.raw(null);
  const sourceNotice = () => import('./lib/components/SourceNotice.svelte');

  async function loadSource() {
    const session = auth.token;
    const answer = await Promise.resolve()
      .then(() => getConfigSource())
      .catch(() => null);
    if (auth.token === session) source = answer?.read_only === true ? answer : null;
  }

  async function loadData() {
    // Not awaited: the services do not wait for them.
    loadVersion();
    loadSource();
    loadOptionalScreens();
    try {
      services = await getServices();
      try {
        groups = await getGroups();
      } catch {
        groups = [];
      }
    } catch (e) {
      showNotification(say('Loading error: {0}', reasonOf(e)), 'error');
    }
  }

  async function handleLogin() {
    await loadData();
  }

  function handleLogout() {
    // Sent with the token that is forgotten next. Without an answer, the session ends by itself on the server.
    if (auth.provider) endSession().catch(() => {});
    signInError = '';
    signedOut = true;
    logout();
    services = [];
    groups = [];
    version = '';
    source = null;
    messagingAvailable = false;
    tcpAvailable = false;
    TutorialPanel = null;
    view = 'list';
    selectedService = null;
    selectedServiceGroup = null;
  }

  async function handleToggle(name, isMocked, groupName) {
    try {
      const updated = await toggleService(name, groupName, isMocked);
      services = services.map((s) => (s.name === name && s.group_name === groupName ? updated : s));
      showNotification(say('{0}: {1} mode on', name, isMocked ? 'mock' : 'proxy'), 'success');
    } catch (e) {
      showNotification(say('Error: {0}', reasonOf(e)), 'error');
    }
  }

  let clonedService = $state(null);
  // The service whose suggestions proposed the one being created (a proxy in front of a backend its responses name):
  // saving or cancelling goes back there, where refreshing the suggestions is the next step.
  let createdFrom = $state(null);

  // The draft the rule form of the service screen opens with, until that screen has taken it.
  let ruleDraft = $state(null);

  function handleSelect(name, groupName) {
    selectedService = name;
    selectedServiceGroup = groupName ?? null;
    view = 'detail';
  }
  // From the log to the rule form of the service, filled from a request that no rule took. The log is newer than the
  // services this page read: one created or changed since is read again.
  async function handleCreateRule(log) {
    await loadData();
    if (view !== 'logs') return;
    const group = log.group_name ?? null;
    const service = services.find((s) => s.name === log.service_name && (s.group_name ?? null) === group);
    if (!service) {
      showNotification(say('The service "{0}" is not there any more.', log.service_name), 'error');
      return;
    }
    handleSelect(service.name, group);
    ruleDraft = ruleFromRequest(
      log,
      service.rules.map((rule) => rule.name),
    );
  }
  // The requests of the open service that no rule took, in the log.
  function handleShowUnmatched() {
    clearFilters(requestLogFilters);
    requestLogFilters.service = JSON.stringify([selectedServiceGroup, selectedService]);
    requestLogFilters.mode = 'no-rule';
    view = 'logs';
  }
  function handleBack() {
    selectedService = null;
    selectedServiceGroup = null;
    clonedService = null;
    createdFrom = null;
    view = 'list';
  }
  function handleCloneService(svc) {
    createdFrom = null;
    clonedService = { ...withoutMarks(parseExact(JSON.stringify(svc))), name: t('{0}-copy', svc.name) };
    view = 'add';
  }
  function handleCreateFromSuggestions(draft, name, groupName) {
    clonedService = draft;
    createdFrom = { name, groupName: groupName ?? null };
    view = 'add';
  }
  function handleAddCancel() {
    if (!createdFrom) return handleBack();
    clonedService = null;
    selectedService = createdFrom.name;
    selectedServiceGroup = createdFrom.groupName;
    createdFrom = null;
    view = 'detail';
  }
  // `previousGroupName` is the group before the change (ServiceDetail and GroupManager read it before calling the
  // API): it finds the entry to replace even when `updated.group_name` changed (a move to another group), which
  // `updated.name` alone could not.
  function handleServiceUpdate(updated, previousGroupName = updated.group_name) {
    services = services.map((s) => (s.name === updated.name && s.group_name === previousGroupName ? updated : s));
    selectedService = updated.name;
    selectedServiceGroup = updated.group_name ?? null;
  }
  function handleServiceDelete(name, groupName) {
    view = 'list';
    selectedService = null;
    selectedServiceGroup = null;
    services = services.filter((s) => !(s.name === name && s.group_name === (groupName ?? null)));
  }

  async function handleAddService(svc) {
    try {
      const result = await createService(svc);
      services = [...services, result];
      view = 'detail';
      clonedService = null;
      if (createdFrom) {
        selectedService = createdFrom.name;
        selectedServiceGroup = createdFrom.groupName;
        createdFrom = null;
        showNotification(
          say('Service "{0}" created: refresh the suggestions to send the application to it', result.name),
          'success',
        );
        return;
      }
      selectedService = result.name;
      selectedServiceGroup = result.group_name ?? null;
      showNotification(say('Service "{0}" created', result.name), 'success');
    } catch (e) {
      showNotification(say('Error: {0}', reasonOf(e)), 'error');
      throw e;
    }
  }

  async function loadDemo() {
    try {
      const { default: example } = await import('./lib/example-service.json');
      const result = await createService(example);
      services = [...services, result];
      showNotification(say('Demo service loaded (users-api with a mock, a proxy and a Rhai script)'), 'success');
    } catch (e) {
      showNotification(say('Error: {0}', reasonOf(e)), 'error');
    }
  }

  // The tutorial is loaded when it opens: this page holds its two ways in and what it may ask of the screens.
  let TutorialPanel = $state.raw(null);
  let tutorial = $state(null);
  let tutorialOff = $state(isTutorialOff());
  let tutorialButton = $state(null);
  let titleButton = $state(null);

  async function openTutorial() {
    closeConfiguration();
    if (TutorialPanel) return tutorial?.focus();
    try {
      TutorialPanel = (await import('./lib/components/TutorialPanel.svelte')).default;
    } catch (e) {
      showNotification(say('Error: {0}', reasonOf(e)), 'error');
    }
  }
  // The focus was in the panel: it goes to what opens it again (in the folded menu of a narrow screen), or to the title
  // when nothing does.
  async function handleTutorialClose() {
    TutorialPanel = null;
    tutorialOff = isTutorialOff();
    await tick();
    const opener = narrow.current ? configuration?.querySelector('summary') : tutorialButton;
    (tutorialOff ? titleButton : opener)?.focus();
  }
  function handleTutorialShow(screen, service) {
    if (screen === 'service') return handleSelect(service.name, service.group_name);
    if (screen !== 'logs') return handleBack();
    clearFilters(requestLogFilters);
    requestLogFilters.service = JSON.stringify([service.group_name, service.name]);
    view = 'logs';
  }

  const narrow = new MediaQuery('(max-width: 48rem)');
  let configuration = $state(null);
  let configurationOpen = $state(false);

  // The browser changes details.open immediately and sends toggle in a later task. The next
  // keystroke or outside click can arrive first. Only the screen audit needs the toggle marker.
  function closeConfiguration() {
    if (!configuration?.open) return;
    configuration.open = false;
    configuration.querySelector('summary').focus();
  }

  // Tab and outside clicks leave focus on their destination.
  function leaveConfiguration(event) {
    if (configuration?.open && !configuration.contains(event.target)) configuration.open = false;
  }

  let fileInput = $state(null);
  // What the file holds, how it compares, and the dialog that shows it (ConfigImport.svelte).
  let importPending = $state.raw(null);
  async function importConfig() {
    fileInput?.click();
  }

  async function handleFileImport(e) {
    const file = e.target.files?.[0];
    if (!file) return;
    try {
      const text = await file.text();
      const { files, ...config } = parseExact(text);
      if (!config.services || !Array.isArray(config.services)) {
        throw new SaidError(say('Invalid format: "services" expected'));
      }
      if (!config.groups) config.groups = [];
      const removed = findRemovedScriptBlock(config);
      if (removed) {
        throw new SaidError(
          say(
            'the rule "{0}" of the service "{1}" has code in its {2} block, which Mimicway no longer runs: move that code into the rule\'s script, then import the file again',
            removed.rule,
            removed.service,
            removed.block,
          ),
        );
      }
      const [comparison, { default: ConfigImport }] = await Promise.all([
        compareConfig(config),
        import('./lib/components/ConfigImport.svelte'),
      ]);
      importPending = { config, files, comparison, ConfigImport };
    } catch (e) {
      showNotification(say('Import error: {0}', reasonOf(e)), 'error');
    }
    e.target.value = '';
  }

  async function doImportReplace(config) {
    importPending = null;
    try {
      await putConfig(config);
      await loadData();
      showNotification(say('Configuration replaced ({0} services)', config.services.length), 'success');
      view = 'list';
      selectedService = null;
      selectedServiceGroup = null;
    } catch (e) {
      showNotification(say('Import error: {0}', reasonOf(e)), 'error');
    }
  }

  async function handleImported(added, addedGroups, replaced) {
    importPending = null;
    await loadData();
    showNotification(
      replaced > 0
        ? say('{0} service(s) and {1} group(s) added, {2} service(s) replaced', added, addedGroups, replaced)
        : say('{0} service(s) and {1} group(s) added', added, addedGroups),
      'success',
    );
    view = 'list';
    selectedService = null;
    selectedServiceGroup = null;
  }
  // The requests before the one that failed did their work.
  async function handleImportError(e) {
    importPending = null;
    await loadData();
    showNotification(say('Import error: {0}', reasonOf(e)), 'error');
  }

  function showNotification(message, type) {
    notification = { message, type, visible: true };
    setTimeout(() => {
      notification = { ...notification, visible: false };
    }, 4000);
  }

  async function handleReset() {
    resetPending = false;
    try {
      await resetConfig();
      services = [];
      selectedService = null;
      selectedServiceGroup = null;
      view = 'list';
      showNotification(say('Configuration reset: every service removed'), 'success');
    } catch (e) {
      showNotification(say('Reset error: {0}', reasonOf(e)), 'error');
    }
  }

  let canShowReset = $derived(auth.enabled ? auth.isSuperAdmin : auth.showResetButton);
  // The server restores a backup for a super-admin only (anyone, as an anonymous super-admin, without authentication).
  let canRestoreBackups = $derived(!auth.enabled || auth.isSuperAdmin);

  $effect(() => {
    init();
  });

  let currentService = $derived(
    services.find((s) => s.name === selectedService && s.group_name === selectedServiceGroup) ?? null,
  );
  let availableGroupsList = $derived(groups.map(({ name, code, tables }) => ({ name, code, tables })));
</script>

{#snippet secondaryActions()}
  {#if !tutorialOff}
    <button
      type="button"
      class="btn btn-sm btn-outline"
      bind:this={tutorialButton}
      onclick={openTutorial}
      title={t('A first mock, step by step')}
      data-testid="app-tutorial-button"
    >
      {t('Tutorial')}
    </button>
  {/if}
  {#if messagingAvailable}
    <button
      type="button"
      class="btn btn-sm btn-outline"
      onclick={() => {
        closeConfiguration();
        view = 'messaging';
      }}
      title={t('Kafka message log')}
      data-testid="app-nav-messaging-button"
    >
      {t('Kafka messages')}
    </button>
  {/if}
  {#if tcpAvailable}
    <button
      type="button"
      class="btn btn-sm btn-outline"
      onclick={() => {
        closeConfiguration();
        view = 'tcp';
      }}
      title={t('Raw TCP mock')}
      data-testid="app-nav-tcp-button"
    >
      {t('TCP mock')}
    </button>
  {/if}
  <label class="sr-only" for="app-language-select">{t('Language')}</label>
  <select
    id="app-language-select"
    class="language-select"
    value={getLocale()}
    onchange={(e) => setLocale(e.currentTarget.value)}
    data-testid="app-language-select"
  >
    {#each LOCALES as locale (locale.code)}
      <option value={locale.code}>{locale.label}</option>
    {/each}
  </select>
  <button
    type="button"
    class="btn btn-sm btn-outline"
    onclick={() => (darkMode = !darkMode)}
    title={darkMode ? t('Light mode') : t('Dark mode')}
    aria-label={darkMode ? t('Switch to light mode') : t('Switch to dark mode')}
    data-testid="app-theme-toggle-button"
  >
    {darkMode ? t('Light') : t('Dark')}
  </button>
  {#if auth.enabled}
    <span class="user-badge" title={auth.isSuperAdmin ? t('Super-admin') : t('User')} data-testid="app-user-badge">
      {auth.username}
    </span>
    <button
      type="button"
      class="btn btn-sm btn-outline"
      onclick={() => {
        configurationOpen = false;
        handleLogout();
      }}
      data-testid="app-logout-button"
    >
      {t('Log out')}
    </button>
  {/if}
{/snippet}

{#snippet onDemand(load)}
  {#await load() then { default: Screen }}
    <Screen {groups} onNotify={showNotification} onBack={handleBack} />
  {:catch e}
    <p class="form-error" role="alert">{t('Error: {0}', e.message)}</p>
  {/await}
{/snippet}

<svelte:document
  onkeydown={(event) => {
    if (event.key === 'Escape') closeConfiguration();
  }}
  onfocusin={leaveConfiguration}
  onpointerdown={leaveConfiguration}
/>

<a href="#main-content" class="sr-only skip-link">{t('Skip to main content')}</a>

{#if loading}
  <div class="loading" role="status"><p>{t('Loading...')}</p></div>
{:else if auth.enabled && !isLoggedIn()}
  <LoginForm onLogin={handleLogin} reason={signInError} {signedOut} />
{:else}
  <header class="app-header">
    <div class="header-content">
      <button
        type="button"
        class="app-title-btn"
        bind:this={titleButton}
        onclick={handleBack}
        data-testid="app-title-button"
      >
        <h1 class="app-title">Mimicway</h1>
      </button>
      <div class="header-actions">
        <button
          type="button"
          class="btn btn-sm btn-outline"
          onclick={() => (view = 'logs')}
          title={t('Request log')}
          data-testid="app-nav-logs-button"
        >
          {t('Logs')}
        </button>
        <button
          type="button"
          class="btn btn-sm btn-outline"
          onclick={() => (view = 'groups')}
          title={t('Group management')}
          data-testid="app-nav-groups-button"
        >
          {t('Groups')}
        </button>
        {#if !narrow.current}{@render secondaryActions()}{/if}
        <details bind:this={configuration} ontoggle={(event) => (configurationOpen = event.currentTarget.open)}>
          <summary class="btn btn-sm btn-outline configuration-toggle" data-testid="app-configuration">
            {narrow.current ? t('Menu') : t('Configuration')}
          </summary>
          <div class="configuration-actions" data-a11y-state={configurationOpen ? 'configuration' : undefined}>
            <button
              type="button"
              class="btn btn-sm btn-outline"
              onclick={() => {
                closeConfiguration();
                exportAs({ services, groups }, 'config', showNotification);
              }}
              title={t('Download the configuration')}
              data-testid="app-export-button"
            >
              {t('Export')}
            </button>
            <button
              type="button"
              class="btn btn-sm btn-outline"
              onclick={() => {
                closeConfiguration();
                importConfig();
              }}
              title={t('Load a configuration')}
              data-testid="app-import-button"
            >
              {t('Import')}
            </button>
            {#if canRestoreBackups}
              <button
                type="button"
                class="btn btn-sm btn-outline"
                onclick={() => {
                  closeConfiguration();
                  view = 'backups';
                }}
                title={t('Restore a configuration backup')}
                data-testid="app-nav-backups-button"
              >
                {t('Backups')}
              </button>
              <button
                type="button"
                class="btn btn-sm btn-outline"
                onclick={() => {
                  closeConfiguration();
                  view = 'audit';
                }}
                title={t('Who changed what, and when')}
                data-testid="app-nav-audit-button"
              >
                {t('Changes')}
              </button>
            {/if}
            {#if auth.enabled && auth.isSuperAdmin}
              <button
                type="button"
                class="btn btn-sm btn-outline"
                onclick={() => {
                  closeConfiguration();
                  view = 'tokens';
                }}
                title={t('Access for scripts and CI jobs')}
                data-testid="app-nav-tokens-button"
              >
                {t('API tokens')}
              </button>
            {/if}
            {#if canShowReset}
              <button
                type="button"
                class="btn btn-sm btn-outline btn-danger-outline"
                onclick={() => {
                  closeConfiguration();
                  resetPending = true;
                }}
                title={t('Remove every service')}
                data-testid="app-reset-button"
              >
                {t('Reset')}
              </button>
            {/if}
            {#if narrow.current}{@render secondaryActions()}{/if}
          </div>
        </details>
        <input
          type="file"
          accept=".json"
          style="display:none"
          bind:this={fileInput}
          onchange={handleFileImport}
          data-testid="app-import-file-input"
        />
      </div>
    </div>
  </header>

  {#if TutorialPanel}
    <TutorialPanel
      bind:this={tutorial}
      groupName={auth.enabled && !auth.isSuperAdmin ? (groups[0]?.name ?? null) : null}
      codeOf={(group) => groups.find((g) => g.name === group)?.code ?? ''}
      onServicesChanged={loadData}
      onShow={handleTutorialShow}
      onClose={handleTutorialClose}
    />
  {/if}

  {#if view !== 'list'}
    <nav class="breadcrumb" aria-label={t('Breadcrumb')}>
      <ol>
        <li>
          <button type="button" class="breadcrumb-link" onclick={handleBack} data-testid="app-breadcrumb-services-link">
            {t('Services')}
          </button>
        </li>
        <li aria-current="page">
          {#if view === 'logs'}{t('Request log')}
          {:else if view === 'messaging'}{t('Kafka messages')}
          {:else if view === 'tcp'}{t('Raw TCP mock')}
          {:else if view === 'groups'}{t('Service groups')}
          {:else if view === 'backups'}{t('Configuration backups')}
          {:else if view === 'tokens'}{t('API tokens')}
          {:else if view === 'audit'}{t('Changes')}
          {:else if view === 'add'}{t('Add a service')}
          {:else if view === 'import'}{t('Import an API')}
          {:else if view === 'detail' && currentService}{t('Details: {0}', currentService.name)}
          {/if}
        </li>
      </ol>
    </nav>
  {/if}

  {#if importPending}
    {const { config, files, comparison, ConfigImport } = $derived(importPending)}
    <ConfigImport
      file={config}
      {files}
      {comparison}
      canReplaceAll={!auth.enabled || auth.isSuperAdmin}
      onReplaceAll={() => doImportReplace(config)}
      onImported={handleImported}
      onError={handleImportError}
      onClose={() => (importPending = null)}
    />
  {/if}

  <ConfirmDialog
    open={resetPending}
    title={t('Reset the configuration')}
    message={t(
      'Remove every service and start from scratch? A protected backup is kept for 30 days, but this action has heavy consequences.',
    )}
    confirmLabel={t('Reset everything')}
    confirmKeyword={t('RESET')}
    onConfirm={handleReset}
    onCancel={() => (resetPending = false)}
  />

  <main id="main-content" class="app-main" tabindex="-1" data-view={view}>
    <Notification message={notification.message} type={notification.type} visible={notification.visible} />
    {#if source}
      {#await sourceNotice() then { default: SourceNotice }}
        <SourceNotice {source} onNotify={showNotification} onReload={loadData} />
      {/await}
    {/if}
    <SituationBar {groups} screen={view} onNotify={showNotification} />

    {#if view === 'logs'}
      <RequestLog onCreateRule={handleCreateRule} onNotify={showNotification} />
    {:else if view === 'messaging'}
      {@render onDemand(messagingLog)}
    {:else if view === 'tcp'}
      {@render onDemand(tcpServiceManager)}
    {:else if view === 'groups'}
      <GroupManager
        {services}
        authEnabled={auth.enabled}
        onNotify={showNotification}
        onBack={handleBack}
        onServiceUpdate={handleServiceUpdate}
        onGroupsChange={(g) => (groups = g)}
      />
    {:else if view === 'backups'}
      <BackupManager onNotify={showNotification} onBack={handleBack} />
    {:else if view === 'tokens'}
      {@render onDemand(apiTokenManager)}
    {:else if view === 'audit'}
      {@render onDemand(auditLog)}
    {:else if view === 'add'}
      <ServiceForm
        service={clonedService}
        isCopy={clonedService !== null && createdFrom === null}
        existingNames={services.map((s) => s.name)}
        availableGroups={availableGroupsList}
        authEnabled={auth.enabled}
        onSave={handleAddService}
        onCancel={handleAddCancel}
      />
    {:else if view === 'import'}
      <ApiImporter
        existingNames={services.map((s) => s.name)}
        availableGroups={availableGroupsList}
        onSave={handleAddService}
        onCancel={handleBack}
      />
    {:else if view === 'detail' && currentService}
      <ServiceDetail
        service={currentService}
        availableGroups={availableGroupsList}
        onBack={handleBack}
        onUpdate={handleServiceUpdate}
        onDelete={handleServiceDelete}
        onNotify={showNotification}
        onCreateService={handleCreateFromSuggestions}
        onServicesCreated={(created) => (services = [...services, ...created])}
        onServicesChanged={loadData}
        {services}
        {ruleDraft}
        onRuleDraftTaken={() => (ruleDraft = null)}
        onShowUnmatched={handleShowUnmatched}
      />
    {:else}
      <div class="list-header">
        <h2>{t('Services')}</h2>
        <div class="list-actions">
          <button
            type="button"
            class="btn btn-outline"
            onclick={() => {
              createdFrom = null;
              view = 'import';
            }}
            data-testid="app-import-api-button"
          >
            {t('Import an API')}
          </button>
          <button
            type="button"
            class="btn btn-primary"
            onclick={() => {
              createdFrom = null;
              view = 'add';
            }}
            data-testid="app-add-service-button"
          >
            {t('+ Add a service')}
          </button>
        </div>
      </div>
      <ServiceList {services} {groups} onToggle={handleToggle} onSelect={handleSelect} onClone={handleCloneService} />
      {#if services.length === 0}
        {#if !tutorialOff && !TutorialPanel}
          <div class="demo-section">
            <button
              type="button"
              class="btn btn-primary btn-demo"
              onclick={openTutorial}
              data-testid="app-tutorial-offer-button"
            >
              {t('Start the tutorial')}
            </button>
            <span class="field-hint">
              {t('Create a first mock on a demo service, call it and change its answer, step by step.')}
            </span>
          </div>
        {/if}
        <div class="demo-section">
          <button type="button" class="btn btn-outline btn-demo" onclick={loadDemo} data-testid="app-load-demo-button">
            {t('Load an example')}
          </button>
          <span class="field-hint">
            {t('users-api service with a mock (fake data, a Rhai script with a 4 in 5 ratio) and a conditional proxy.')}
          </span>
        </div>
      {/if}
    {/if}
  </main>
  {#if version}
    <footer class="app-footer">
      <p data-testid="app-version">{t('Version {0}', version)}</p>
    </footer>
  {/if}
{/if}

<style>
  :global(.skip-link:focus) {
    position: fixed;
    top: 0;
    left: 0;
    z-index: var(--z-skip-link);
    width: auto;
    height: auto;
    clip: auto;
    padding: var(--space-3) var(--space-6);
    background: var(--color-primary);
    color: var(--color-on-primary);
    font-weight: var(--weight-strong);
    text-decoration: none;
  }

  .app-header {
    background: var(--color-surface);
    border-bottom: var(--line-thin) solid var(--color-border);
    padding: var(--space-3) var(--space-6);
  }
  .header-content {
    position: relative;
    max-width: 74rem;
    margin: 0 auto;
    display: flex;
    align-items: center;
    gap: var(--space-2);
    flex-wrap: wrap;
  }
  .header-actions {
    margin-left: auto;
    display: flex;
    gap: var(--space-2);
    align-items: center;
    flex-wrap: wrap;
  }
  .app-title-btn {
    background: none;
    border: none;
    padding: 0;
    cursor: pointer;
  }
  .app-title {
    font-size: var(--text-3xl);
    margin: 0;
    color: var(--color-text);
  }
  /* The mark of Phasme: a short dashed stem, the line an imitation is drawn with. */
  .app-title::before {
    content: '';
    display: inline-block;
    height: 0.8em;
    margin-right: var(--space-2);
    border-left: var(--line-stem) dashed var(--color-mock);
    vertical-align: -0.05em;
  }
  .configuration-toggle::after {
    content: '';
    border-right: var(--line-thick) solid currentColor;
    border-bottom: var(--line-thick) solid currentColor;
    width: var(--space-1-5);
    height: var(--space-1-5);
    transform: rotate(45deg);
  }
  details[open] .configuration-toggle::after {
    transform: rotate(225deg);
  }
  .configuration-actions {
    position: absolute;
    top: calc(100% + var(--space-2));
    right: 0;
    z-index: var(--z-popover);
    display: grid;
    gap: var(--space-2);
    padding: var(--space-3);
    width: min(15rem, 100%);
    border: var(--line-thin) solid var(--color-border);
    border-radius: var(--radius-m);
    background: var(--color-surface);
    box-shadow: var(--shadow-popover);
  }
  @media (max-width: 48rem) {
    .app-header {
      padding: var(--space-2) var(--space-3);
    }
    .header-actions {
      gap: var(--space-2);
    }
    .configuration-actions {
      grid-template-columns: repeat(2, minmax(0, 1fr));
      width: min(22rem, 100%);
      overflow-wrap: anywhere;
    }
  }
  .app-main {
    max-width: 60rem;
    margin: var(--space-6) auto;
    padding: 0 var(--space-6);
  }
  @media (max-width: 48rem) {
    .app-main {
      padding: 0 var(--space-3);
      margin-top: var(--space-4);
    }
  }
  /* The line of the header is for the actions: what would send them to a second line stands here. */
  .app-footer {
    max-width: 60rem;
    margin: var(--space-6) auto;
    padding: 0 var(--space-6);
    color: var(--color-text-muted);
    font-size: var(--text-s);
  }
  .app-footer p {
    margin: 0;
  }

  .breadcrumb {
    max-width: 60rem;
    margin: 0 auto;
    padding: var(--space-2) var(--space-6);
  }
  .breadcrumb ol {
    list-style: none;
    display: flex;
    align-items: center;
    gap: var(--space-1-5);
    margin: 0;
    padding: 0;
    font-size: var(--text-m);
  }
  .breadcrumb li {
    display: flex;
    align-items: center;
    gap: var(--space-1-5);
    color: var(--color-text-muted);
  }
  .breadcrumb li:not(:last-child)::after {
    content: '/';
    color: var(--color-text-muted);
  }
  .breadcrumb li[aria-current='page'] {
    color: var(--color-text);
    font-weight: var(--weight-strong);
  }
  .breadcrumb-link {
    background: none;
    border: none;
    padding: 0;
    color: var(--color-primary);
    cursor: pointer;
    font: inherit;
    text-decoration: underline;
    text-underline-offset: 2px;
  }
  .breadcrumb-link:hover {
    color: var(--color-primary-hover);
  }

  .loading {
    text-align: center;
    padding: var(--space-12);
    color: var(--color-text-muted);
  }
  .list-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    margin-bottom: var(--space-4);
  }
  .list-actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
  .list-header h2 {
    margin: 0;
  }

  .demo-section {
    text-align: center;
    margin-top: var(--space-4);
  }
  .btn-demo {
    font-size: var(--text-l);
    padding: var(--space-3) var(--space-6);
  }

  .language-select {
    font: inherit;
    font-size: var(--text-s);
    color: var(--color-text);
    background: var(--color-surface);
    border: var(--line-thin) solid var(--color-control);
    border-radius: var(--radius-m);
    padding: var(--space-1) var(--space-2);
  }

  .user-badge {
    overflow-wrap: anywhere;
    max-width: 100%;
    font-size: var(--text-s);
    font-weight: var(--weight-strong);
    color: var(--color-primary);
    background: var(--color-bg);
    border: var(--line-thin) solid var(--color-border);
    border-radius: var(--radius-m);
    padding: var(--space-1) var(--space-3);
  }
</style>
