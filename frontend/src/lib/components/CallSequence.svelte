<script>
  // The calls of one action of the application, drawn as a sequence from what the request log shows, with the same in a
  // table, and exported as a drawing (SVG) or as text. A call a mock answered is drawn dashed, one relayed solid. Loaded
  // when it is asked for; the server computes nothing for it.
  import { formatDateTimePrecise } from '../format-date.js';
  import { t, tCount } from '../i18n.svelte.js';
  import { save } from '../save-file.js';
  import { actionsOf, isImitation, isRelayed, layoutOf, servicesOf, visible } from '../sequence.js';

  // The choices are the caller's: reading the log again takes this off the page for a moment.
  let { logs, nameOf, pause = $bindable(), chosen = $bindable() } = $props();

  let drawing = $state(null);
  const uid = $props.id();

  const actions = $derived(actionsOf(logs, pause));
  // The latest one, until another is chosen and for as long as it is there.
  const action = $derived(actions.find(({ key }) => key === chosen) ?? actions[0]);
  const names = $derived([t('Your application'), ...servicesOf(action, nameOf)]);
  const layout = $derived(layoutOf(action, names, nameOf));
  const isTimed = $derived(logs.some((log) => !log.trace));

  const answeredBy = (log) => {
    if (log.mode === 'callback') return t('callback of the mock');
    // Its target may not have answered: the answer is then one of Mimicway, and its status says so.
    if (isRelayed(log)) return t('relayed to the real service');
    if (isImitation(log)) return t('mock');
    if (log.mode === 'refused') return t('Refused before the rules');
    if (log.mode === 'abandoned') return t('Left without an answer');
    return t('no answer of a rule');
  };
  const duration = (log) => (log.duration_ms === undefined ? '—' : t('{0} ms', log.duration_ms));
  const outcome = (log) => `${log.status || t('no status')} · ${duration(log)}`;
  const isFailure = (log) => !log.status || log.status >= 400;

  const nameOfAction = ({ calls, start, trace }) =>
    `${formatDateTimePrecise(start)} · ${tCount(calls.length, '{0} call', '{0} calls')}${trace ? ` · ${trace.slice(0, 8)}` : ''}`;

  // What the page gives the drawing by its style sheet, written in the file: it is read without the page.
  const DRAWN = [
    'fill',
    'stroke',
    'stroke-width',
    'stroke-dasharray',
    'font-family',
    'font-size',
    'font-weight',
    'text-anchor',
    'paint-order',
  ];

  function saveDrawing() {
    const copy = drawing.cloneNode(true);
    const [shown, copied] = [drawing, copy].map((root) => [root, ...root.querySelectorAll('*')]);
    shown.forEach((element, at) => {
      const style = getComputedStyle(element);
      for (const name of DRAWN) {
        const value = style.getPropertyValue(name);
        if (value) copied[at].setAttribute(name, value);
      }
      copied[at].removeAttribute('class');
    });
    copy.setAttribute('xmlns', 'http://www.w3.org/2000/svg');
    save(new XMLSerializer().serializeToString(copy), 'image/svg+xml', 'mimicway-sequence.svg');
  }

  function saveText() {
    const lines = action.calls.map(({ log, number, start }) =>
      [
        `${number}.`,
        formatDateTimePrecise(start),
        log.mode === 'callback' ? `${nameOf(log)} → ${log.target_url}` : `${names[0]} → ${nameOf(log)}`,
        `${log.method} ${log.path}`,
        outcome(log),
        answeredBy(log),
      ].join('  '),
    );
    save(`${nameOfAction(action)}\n${lines.map(visible).join('\n')}\n`, 'text/plain', 'mimicway-sequence.txt');
  }
</script>

<section class="sequence" aria-labelledby="{uid}-title" data-testid="call-sequence">
  <h3 id="{uid}-title">{t('The calls of one action')}</h3>
  <p class="field-hint">
    {t(
      'Calls with the same trace identifier (the traceparent header) are one action, and so are the others that follow one another closely.',
    )}
  </p>
  <div class="choices">
    <label for="{uid}-action">{t('Action')}</label>
    <select
      id="{uid}-action"
      value={action.key}
      onchange={(e) => (chosen = e.currentTarget.value)}
      data-testid="call-sequence-action"
    >
      {#each actions as one (one.key)}
        <option value={one.key}>{nameOfAction(one)}</option>
      {/each}
    </select>
    {#if isTimed}
      <label for="{uid}-pause">{t('A new action after')}</label>
      <select id="{uid}-pause" bind:value={pause} data-testid="call-sequence-pause">
        <option value={1000}>{t('1 second without a call')}</option>
        <option value={5000}>{t('5 seconds without a call')}</option>
        <option value={30000}>{t('30 seconds without a call')}</option>
      </select>
    {/if}
    <button type="button" class="btn btn-sm btn-outline" onclick={saveDrawing} data-testid="call-sequence-save-svg">
      {t('Save the drawing')}
    </button>
    <button type="button" class="btn btn-sm btn-outline" onclick={saveText} data-testid="call-sequence-save-text">
      {t('Save as text')}
    </button>
  </div>

  <!-- A drawing wider or taller than its box scrolls: focusable, so that the keyboard can scroll it too (WCAG 2.1.1). -->
  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <div class="scrolls" tabindex="0" role="group" aria-label={t('Drawing of the calls')}>
    <svg
      bind:this={drawing}
      role="img"
      aria-label={t('The calls in order; the table below says the same.')}
      width={layout.width}
      height={layout.height}
      viewBox="0 0 {layout.width} {layout.height}"
      data-testid="call-sequence-drawing"
    >
      <rect class="paper" width={layout.width} height={layout.height} />
      {#each layout.lanes as lane, at (at)}
        <line class="life" x1={lane.x} x2={lane.x} y1="30" y2={layout.height} />
        <text class="name" x={lane.x} y="20" text-anchor="middle"><title>{lane.whole}</title>{lane.name}</text>
      {/each}
      {#each layout.rows as { log, number, y, from, to, request } (number)}
        {const back = $derived(log.mode === 'callback')}
        <g class={['call', { mock: isImitation(log), real: isRelayed(log) }]} data-testid="call-sequence-call">
          <text class="request" x={from + 10} y={y - 6}>{request}</text>
          <line class="asked" x1={from} x2={to} y1={y} y2={y} />
          <path class="head" d={back ? `M${from} ${y}l8-4v8z` : `M${to} ${y}l-8-4v8z`} />
          <text class={['outcome', { failure: isFailure(log) }]} x={to - 10} y={y + 15} text-anchor="end">
            {outcome(log)}
          </text>
        </g>
      {/each}
    </svg>
  </div>

  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <div class="scrolls" tabindex="0" role="group" aria-label={t('Table of the calls')}>
    <table data-testid="call-sequence-table">
      <caption>{nameOfAction(action)}</caption>
      <thead>
        <tr>
          <th scope="col">{t('Order')}</th>
          <th scope="col">{t('Date/time')}</th>
          <th scope="col">{t('Service')}</th>
          <th scope="col">{t('Request')}</th>
          <th scope="col">{t('Answered by')}</th>
          <th scope="col">{t('Status')}</th>
          <th scope="col">{t('Duration')}</th>
        </tr>
      </thead>
      <tbody>
        {#each action.calls as { log, number, start } (number)}
          <tr>
            <td>{number}</td>
            <td>{formatDateTimePrecise(start)}</td>
            <th scope="row">{nameOf(log)}</th>
            <td><code>{log.method} {log.path}</code></td>
            <td>{answeredBy(log)}</td>
            <td>{log.status || t('no status')}</td>
            <td>{duration(log)}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
</section>

<style>
  .sequence {
    margin: var(--space-4) 0;
  }
  h3 {
    margin: 0;
    font-size: var(--text-l);
  }
  .choices {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
    margin: var(--space-3) 0;
  }
  select {
    max-width: 100%;
    padding: var(--space-1) var(--space-2);
    border: var(--line-thin) solid var(--color-control);
    border-radius: var(--radius-m);
    background: var(--color-bg);
    color: var(--color-text);
    font-size: var(--text-s);
  }
  .scrolls {
    max-height: 70vh;
    overflow: auto;
    background: var(--color-surface);
    border: var(--line-thin) solid var(--color-border);
    border-radius: var(--radius-m);
    margin-bottom: var(--space-3);
  }
  svg {
    display: block;
  }
  text {
    fill: var(--color-text);
    font-family: var(--font-code);
    font-size: var(--text-xs);
  }
  .request,
  .outcome {
    /* Over the lifelines it crosses. */
    paint-order: stroke;
    stroke: var(--color-surface);
    stroke-width: 4px;
  }
  .paper {
    fill: var(--color-surface);
  }
  .name {
    font-weight: var(--weight-heavy);
  }
  .life {
    stroke: var(--color-border);
  }
  .asked {
    stroke: var(--color-danger);
    stroke-width: 2px;
  }
  .head {
    fill: var(--color-danger);
  }
  .mock .asked {
    stroke: var(--color-mock);
    stroke-dasharray: 6 4;
  }
  .mock .head {
    fill: var(--color-mock);
  }
  .real .asked {
    stroke: var(--color-proxy);
  }
  .real .head {
    fill: var(--color-proxy);
  }
  .failure {
    fill: var(--color-danger-text);
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: var(--text-s);
  }
  caption {
    text-align: start;
    padding: var(--space-2);
  }
  th,
  td {
    text-align: start;
    padding: var(--space-1) var(--space-2);
    border-top: var(--line-thin) solid var(--color-border);
  }
</style>
