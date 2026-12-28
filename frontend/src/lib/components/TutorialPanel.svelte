<script>
  // The tutorial: a region above the screen, which interprets the steps of a scenario (src/tutorial/first-mock.json)
  // and holds none of its own. Its button does what the step says, then shows the screen where the result stands, with
  // an outline around it; nothing covers the page. Loaded when it opens, and it leaves nothing behind once closed: no
  // timer, no observer, no listener.
  //
  // It changes one service only, the demo service it created: each action reads that service again first, and one that
  // is not the demo any more (removed, or another one under the same name) is left alone, and the tutorial starts over.
  import { onMount, tick } from 'svelte';
  import firstMock from '../../tutorial/first-mock.json';
  import { getServices, getService, createService, updateService, deleteService } from '../api.js';
  import { getApiBaseUrl } from '../runtime-config.js';
  import { buildServiceTestUrl } from '../service-url.js';
  import { setGroupExpanded } from '../group-expansion-state.svelte.js';
  import { t, tData, say, textOf, reasonOf } from '../i18n.svelte.js';
  import { tutorialProgress, saveTutorialProgress, turnTutorialOff } from '../tutorial-state.js';

  let {
    scenario = firstMock,
    // The group the demo service is created in: null, or a group of a user who may only create services there.
    groupName = null,
    // The code of a group in the address of its services.
    codeOf = () => '',
    // Reads the services again, after one was created, changed or deleted.
    onServicesChanged = async () => {},
    // Shows a screen: `list`, `service` or `logs`, the last two for the service given.
    onShow = () => {},
    onClose = () => {},
  } = $props();

  // The most of an answer that is shown: the panel is no viewer.
  const ANSWER_SHOWN = 2000;

  let index = $state(0);
  let service = $state(null);
  let done = $state(false);
  let busy = $state(false);
  let answer = $state(null);
  let error = $state(null);
  let notice = $state(null);
  // The question asked before closing, when there is a demo service to delete: '', 'close' or 'off'.
  let leaving = $state('');
  let heading = $state(null);
  let question = $state(null);

  let step = $derived(scenario.steps[index]);
  let last = $derived(index === scenario.steps.length - 1);
  let name = $derived(service?.name ?? scenario.service.name);
  let target = $derived((done ? step.done.target : step.target).replace('{service}', name));
  let outline = $derived(
    `[data-testid="${CSS.escape(target)}"] { outline: var(--line-thick) solid var(--color-primary); outline-offset: var(--space-1); }`,
  );

  const callAddress = (action) =>
    buildServiceTestUrl({
      name,
      listenPath: action.path,
      groupCode: codeOf(service?.group_name ?? null),
      baseUrl: getApiBaseUrl(),
    });

  export function focus() {
    heading?.focus();
  }

  const isDemo = (found) =>
    !found.real_target_url &&
    found.listen_path === scenario.service.listen_path &&
    scenario.service.rules.every((rule) => found.rules.some((r) => r.name === rule.name));

  /** The demo service as it is saved now, or null when it is not there any more. */
  async function readDemo(identity) {
    const all = await getServices();
    if (!all.some((s) => s.name === identity.name && (s.group_name ?? null) === (identity.group_name ?? null))) {
      return null;
    }
    const found = await getService(identity.name, identity.group_name ?? null);
    return isDemo(found) ? found : null;
  }

  function startOver() {
    index = 0;
    service = null;
    done = false;
    answer = null;
    notice = say('The demo service is not there any more: the tutorial starts again.');
    saveTutorialProgress(null);
  }

  const save = () => saveTutorialProgress(service && { step: step.id, service });

  function show(screen) {
    if (screen === 'list') setGroupExpanded(service?.group_name || '__ungrouped__', true);
    onShow(screen, service);
  }

  // What each kind of action does. An action that needs the demo service gets it as it is saved now.
  const ACTIONS = {
    'create-service': async () => {
      const taken = new Set((await getServices()).map((s) => s.name));
      let free = scenario.service.name;
      for (let n = 2; taken.has(free); n += 1) free = `${scenario.service.name}-${n}`;
      const created = await createService({ ...scenario.service, name: free, group_name: groupName });
      service = { name: created.name, group_name: created.group_name ?? null };
      await onServicesChanged();
    },
    call: async (action) => {
      const response = await fetch(callAddress(action), { method: action.method });
      const text = await response.text();
      answer = { status: response.status, text: text.slice(0, ANSWER_SHOWN) };
    },
    'add-rule': async (action, demo) => {
      const others = demo.rules.filter((rule) => rule.name !== action.rule.name);
      await updateService(demo.name, demo.group_name ?? null, { ...demo, rules: [action.rule, ...others] });
      await onServicesChanged();
    },
    'open-log': async () => onShow('logs', service),
  };

  async function act() {
    const { action, screen } = step;
    let demo = null;
    if (service) {
      demo = await readDemo(service);
      if (!demo) return startOver();
    }
    await ACTIONS[action.type](action, demo);
    done = true;
    save();
    if (action.type !== 'open-log') show(screen);
  }

  function next() {
    index += 1;
    done = false;
    answer = null;
    save();
    show(step.screen);
  }

  /** Runs `work` unless something else runs: what it throws is told in the panel. */
  async function run(work) {
    if (busy) return;
    busy = true;
    error = null;
    notice = null;
    try {
      await work();
    } catch (e) {
      error = say('Error: {0}', reasonOf(e));
    } finally {
      busy = false;
    }
  }

  const advance = () => {
    if (!done) return run(act);
    if (last) return leave('close');
    return run(async () => next());
  };

  // The outline says it to the eye; this brings the page, the keyboard and a screen reader there.
  const goToTarget = () =>
    run(async () => {
      if (!document.querySelector(`[data-testid="${CSS.escape(target)}"]`)) {
        if (done && step.action.type === 'open-log') onShow('logs', service);
        else show(step.screen);
        await tick();
      }
      const element = document.querySelector(`[data-testid="${CSS.escape(target)}"]`);
      const CONTROL = ':is(button, input, select, textarea):enabled, a[href], summary';
      element?.scrollIntoView({ block: 'center' });
      (element?.matches(CONTROL) ? element : element?.querySelector(CONTROL))?.focus({ preventScroll: true });
    });

  async function leave(how) {
    if (!service) return close(how);
    leaving = how;
    await tick();
    question?.focus();
  }

  async function stay() {
    leaving = '';
    await tick();
    focus();
  }

  function close(how) {
    if (how === 'off') turnTutorialOff();
    onClose(how);
  }

  const removeAndClose = () =>
    run(async () => {
      if (await readDemo(service)) await deleteService(service.name, service.group_name);
      saveTutorialProgress(null);
      onShow('list', null);
      await onServicesChanged();
      close(leaving);
    });

  onMount(() => {
    focus();
    const progress = tutorialProgress();
    const at = scenario.steps.findIndex((s) => s.id === progress?.step);
    if (at < 0) return;
    run(async () => {
      const demo = await readDemo(progress.service);
      if (!demo) return startOver();
      service = progress.service;
      index = at;
      // An action whose result is saved is not asked twice; a call is.
      const { type, rule } = scenario.steps[at].action;
      done = type === 'create-service' || (type === 'add-rule' && demo.rules.some((r) => r.name === rule.name));
    });
  });
</script>

<svelte:head>
  <svelte:element this={'style'}>{outline}</svelte:element>
</svelte:head>

<!-- data-a11y-state: each step is a screen of its own for the accessibility judge of the end-to-end tests. -->
<section
  class="tutorial"
  aria-labelledby="tutorial-heading"
  data-testid="tutorial-panel"
  data-a11y-state={leaving ? 'tutorial-closing' : `tutorial-${step.id}${done ? '-done' : ''}`}
>
  <div class="tutorial-header">
    <h2 id="tutorial-heading" tabindex="-1" bind:this={heading}>{t('Tutorial: a first mock')}</h2>
    <button
      type="button"
      class="btn btn-sm btn-outline"
      onclick={() => leave('close')}
      data-testid="tutorial-close-button"
    >
      {t('Close the tutorial')}
    </button>
  </div>

  <div aria-live="polite" data-testid="tutorial-step">
    {#if notice}<p class="callout" data-testid="tutorial-notice">{textOf(notice)}</p>{/if}
    <h3>{t('Step {0} of {1}: {2}', index + 1, scenario.steps.length, tData(step.title, name))}</h3>
    <p>{tData(step.text, name)}</p>
    {#if step.action.type === 'call'}
      <pre data-testid="tutorial-call">{step.action.method} {callAddress(step.action)}</pre>
    {/if}
    {#if answer}
      <p>{t('Answer, with the status {0}:', answer.status)}</p>
      <pre data-testid="tutorial-answer">{answer.text}</pre>
    {/if}
    {#if done}<p class="tutorial-done" data-testid="tutorial-done">{tData(step.done.text, name)}</p>{/if}
    {#if error}<p class="form-error" data-testid="tutorial-error">{textOf(error)}</p>{/if}
  </div>

  {#if leaving}
    <div class="tutorial-question">
      <p tabindex="-1" bind:this={question} data-testid="tutorial-question">
        {t('Delete the demo service “{0}”? Your other services stay as they are.', name)}
      </p>
      <div class="tutorial-actions">
        <button
          type="button"
          class="btn btn-primary"
          aria-disabled={busy}
          onclick={removeAndClose}
          data-testid="tutorial-delete-button"
        >
          {t('Delete it and close')}
        </button>
        <button type="button" class="btn btn-outline" onclick={() => close(leaving)} data-testid="tutorial-keep-button">
          {t('Keep it and close')}
        </button>
        <button type="button" class="btn btn-secondary" onclick={stay} data-testid="tutorial-stay-button">
          {t('Back to the tutorial')}
        </button>
      </div>
    </div>
  {:else}
    <!-- One button for the action then the next step, so that it keeps the focus; aria-disabled rather than disabled,
         which would drop it. -->
    <div class="tutorial-actions">
      <button
        type="button"
        class="btn btn-primary"
        aria-disabled={busy}
        onclick={advance}
        data-testid="tutorial-action-button"
      >
        {#if !done}{tData(step.action.label, name)}{:else if last}{t('Finish')}{:else}{t('Next step')}{/if}
      </button>
      <button type="button" class="btn btn-outline" onclick={goToTarget} data-testid="tutorial-show-button">
        {t('Show it on the page')}
      </button>
      <button type="button" class="btn btn-outline" onclick={() => leave('off')} data-testid="tutorial-off-button">
        {t('Never offer the tutorial again')}
      </button>
    </div>
  {/if}
</section>

<style>
  .tutorial {
    max-width: 57rem;
    margin: var(--space-6) auto 0;
    padding: var(--space-4) var(--space-6);
    background: var(--color-surface);
    border: var(--line-thick) solid var(--color-primary);
    border-radius: var(--radius-m);
  }
  @media (max-width: 60rem) {
    .tutorial {
      margin: var(--space-4) var(--space-3) 0;
      padding: var(--space-3) var(--space-4);
    }
  }
  .tutorial-header {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
  }
  .tutorial h2 {
    margin: 0;
    font-size: var(--text-xl);
  }
  .tutorial h3 {
    margin: var(--space-3) 0 var(--space-1);
    font-size: var(--text-l);
  }
  .tutorial p {
    margin: var(--space-2) 0;
  }
  .tutorial pre {
    margin: var(--space-2) 0;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .tutorial-done {
    font-weight: var(--weight-strong);
  }
  .tutorial-actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    margin-top: var(--space-3);
  }
</style>
