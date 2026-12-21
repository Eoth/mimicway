<script>
  // Rhai script editor with a light completion of the language's keywords and Mimicway's native functions. Both lists
  // live in ../rhai-functions.js, whose functions also feed the help under the main script (RuleResponseSection.svelte).
  //
  // A plain <textarea> with a suggestion list, without following the caret's pixel position: the UI has no code
  // editor (CodeMirror, Monaco), and adding one for this alone would be out of proportion.
  //
  // Colors: the textarea's text is transparent over a colored copy of it (../rhai-highlight.js), a <pre> hidden from
  // assistive technologies that takes the same box, font and wrapping, and follows its scroll. Typing, selecting and
  // the caret stay those of the textarea. In forced colors the copy is hidden and the textarea shows its own text.
  //
  // Arrows work from the editor without moving the caret. Tab also reaches the scrollable list as a single stop.
  // Both controls refer to the same active option so the keyboard and assistive technology follow the same choice.
  import { tick, untrack } from 'svelte';
  import { filterRhaiSuggestions, tokenAtCursor, computeInsertSelection } from '../rhai-functions.js';
  import { highlightRhai } from '../rhai-highlight.js';
  import { t } from '../i18n.svelte.js';

  let { id, value = '', onInput = () => {}, rows = 5, placeholder = '', ariaDescribedby = undefined } = $props();

  let textareaEl = $state(null);
  let highlightEl = $state(null);
  let listbox = $state(null);
  let showSuggestions = $state(false);
  let pressing = false;
  let suggestions = $state([]);
  let activeIndex = $state(0);

  // Read once (untrack): each script slot passes a constant `id`, so an instance never sees it change.
  const listboxId = untrack(() => `${id}-rhai-suggestions`);
  const activeId = $derived(showSuggestions ? `${listboxId}-opt-${activeIndex}` : undefined);

  const pieces = $derived(highlightRhai(value));

  function followScroll() {
    if (!highlightEl || !textareaEl) return;
    highlightEl.scrollTop = textareaEl.scrollTop;
    highlightEl.scrollLeft = textareaEl.scrollLeft;
  }

  function openSuggestionsFor(text, cursorPos, { allowEmpty = false } = {}) {
    const { token } = tokenAtCursor(text, cursorPos);
    if (!token && !allowEmpty) {
      showSuggestions = false;
      return;
    }
    const matches = filterRhaiSuggestions(token);
    if (matches.length === 0) {
      showSuggestions = false;
      return;
    }
    suggestions = matches;
    showSuggestions = true;
    activate(0, true);
  }

  // Filtering can replace the whole list, even when the index stays at zero. Wait for the new options.
  async function activate(index, revealList = false) {
    activeIndex = index;
    await tick();
    const nearest = { block: 'nearest', inline: 'nearest' };
    if (revealList) listbox?.scrollIntoView?.(nearest);
    listbox?.children[activeIndex]?.scrollIntoView?.(nearest);
  }

  function handleInput(e) {
    const newValue = e.target.value;
    onInput(newValue);
    openSuggestionsFor(newValue, e.target.selectionStart);
  }

  function handleKeydown(e) {
    // Ctrl+Space opens the completion even before anything is typed (the whole list), or filtered by the word under
    // the caret.
    if (e.isComposing) return;
    if (e.currentTarget === textareaEl && e.ctrlKey && e.code === 'Space') {
      e.preventDefault();
      openSuggestionsFor(value, e.target.selectionStart, { allowEmpty: true });
      return;
    }
    if (!showSuggestions) return;
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      activate((activeIndex + 1) % suggestions.length);
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      activate((activeIndex - 1 + suggestions.length) % suggestions.length);
    } else if (e.key === 'Enter' || (e.currentTarget === listbox && e.key === ' ')) {
      e.preventDefault();
      selectSuggestion(suggestions[activeIndex]);
    } else if (e.key === 'Escape') {
      e.preventDefault();
      showSuggestions = false;
      textareaEl.focus();
    }
  }

  function handleBlur(event) {
    if (!pressing && event.relatedTarget !== textareaEl && event.relatedTarget !== listbox) showSuggestions = false;
  }

  // Keep the panel in place between mousedown (which moves focus) and mouseup (which picks the
  // click target). On touchscreens both events can follow pointerup. Tab still closes it on blur.
  function finishPress() {
    if (!pressing) return;
    pressing = false;
    if (document.activeElement !== textareaEl && document.activeElement !== listbox) showSuggestions = false;
  }

  async function selectSuggestion(fn) {
    const el = textareaEl;
    if (!el) return;
    const cursorPos = el.selectionStart;
    const { start } = tokenAtCursor(value, cursorPos);
    const newValue = value.slice(0, start) + fn.insertText + value.slice(cursorPos);
    const sel = computeInsertSelection(fn.insertText, fn);
    showSuggestions = false;
    onInput(newValue);
    // The textarea takes its text from the `value` prop (not bind:value): wait for the next tick before moving the
    // selection, or setSelectionRange would apply to the old content.
    await tick();
    el.focus();
    el.setSelectionRange(start + sel.start, start + sel.end);
  }
</script>

<svelte:window
  onmousedowncapture={() => (pressing = showSuggestions)}
  onmouseupcapture={finishPress}
  onpointercancel={finishPress}
  onblur={finishPress}
/>

<div class="rhai-layout">
  <div class="rhai-editor">
    <!-- A final line break shows no line in a <pre>: the space after it keeps the copy as tall as the text. -->
    <pre
      class="rhai-highlight"
      aria-hidden="true"
      bind:this={highlightEl}
      data-testid="rhai-script-editor-colors-{id}">{#each pieces as piece}{#if piece.kind}<span
            class="rhai-{piece.kind}">{piece.text}</span
          >{:else}{piece.text}{/if}{/each}{' '}</pre>
    <textarea
      bind:this={textareaEl}
      {id}
      {value}
      oninput={handleInput}
      onkeydown={handleKeydown}
      onblur={handleBlur}
      onscroll={followScroll}
      {rows}
      class="script-textarea"
      {placeholder}
      aria-describedby={ariaDescribedby}
      aria-autocomplete="list"
      aria-controls={showSuggestions ? listboxId : undefined}
      aria-activedescendant={activeId}
      data-testid="rhai-script-editor-textarea-{id}"></textarea>
  </div>
  {#if showSuggestions}
    <ul
      bind:this={listbox}
      class="rhai-suggestions"
      id={listboxId}
      role="listbox"
      tabindex="0"
      onkeydown={handleKeydown}
      onblur={handleBlur}
      aria-activedescendant={activeId}
      aria-label={t('Rhai keywords and functions')}
      data-testid="rhai-script-editor-suggestions-{id}"
    >
      {#each suggestions as fn, i (fn.name)}
        <li
          id="{listboxId}-opt-{i}"
          role="option"
          aria-selected={i === activeIndex}
          class="rhai-suggestion"
          onmousedown={(e) => {
            e.preventDefault();
            selectSuggestion(fn);
          }}
          onmousemove={() => (activeIndex = i)}
          data-testid="rhai-script-editor-suggestion-{id}-{fn.name}"
        >
          <code class="rhai-suggestion-sig">{fn.signature}</code>
          <span class="rhai-suggestion-desc">{fn.description}</span>
        </li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .rhai-editor {
    position: relative;
    border-radius: var(--radius-m);
    background: var(--color-bg);
  }

  /* The copy and the textarea share every property that places a character, and the copy changes only colors: a
     weight or a style could change the width of a character and move the colors off the text. */
  .rhai-highlight,
  .script-textarea {
    box-sizing: border-box;
    margin: 0;
    font-family: var(--font-code);
    font-size: var(--text-s);
    line-height: var(--leading-body);
    letter-spacing: normal;
    tab-size: 4;
    padding: var(--space-2);
    border: var(--line-thin) solid transparent;
    border-radius: var(--radius-m);
    white-space: pre-wrap;
    overflow-wrap: break-word;
    font-variant-ligatures: none;
    /* The scroll bar the textarea gets past its height narrows its lines: the copy keeps the same room for it. */
    scrollbar-gutter: stable;
  }

  .rhai-highlight {
    position: absolute;
    inset: 0;
    overflow: hidden;
    pointer-events: none;
    color: var(--color-text);
  }

  .script-textarea {
    position: relative;
    display: block;
    width: 100%;
    border-color: var(--color-control);
    background: transparent;
    color: transparent;
    caret-color: var(--color-text);
    resize: vertical;
  }

  .script-textarea::placeholder {
    color: var(--color-text-muted);
  }

  .rhai-keyword {
    color: var(--color-code-keyword);
  }

  .rhai-function {
    color: var(--color-code-function);
  }

  .rhai-string {
    color: var(--color-code-string);
  }

  .rhai-number {
    color: var(--color-code-number);
  }

  .rhai-comment {
    color: var(--color-code-comment);
  }

  /* Forced colors give the textarea's own text back its color: the copy would show it twice. */
  @media (forced-colors: active) {
    .rhai-highlight {
      display: none;
    }
  }

  .rhai-suggestions {
    margin: var(--space-1) 0 0;
    padding: var(--space-1);
    list-style: none;
    max-height: min(14rem, 50vh);
    overflow-y: auto;
    overflow-wrap: anywhere;
    background: var(--color-surface);
    border: var(--line-thin) solid var(--color-border);
    border-radius: var(--radius-m);
    box-shadow: var(--shadow-popover);
    box-sizing: border-box;
  }

  .rhai-suggestion {
    display: flex;
    flex-direction: column;
    gap: var(--space-0-5);
    padding: var(--space-1-5) var(--space-2);
    border-radius: var(--radius-m);
    cursor: pointer;
  }

  .rhai-suggestion[aria-selected='true'] {
    background: var(--color-selected);
    outline: var(--line-thick) solid var(--color-primary);
    outline-offset: calc(-1 * var(--line-thick));
  }

  .rhai-suggestion-sig {
    font-family: var(--font-code);
    font-size: var(--text-s);
    font-weight: var(--weight-strong);
    color: var(--color-primary);
  }

  .rhai-suggestion-desc {
    font-size: var(--text-s);
    color: var(--color-text-muted);
  }

  /* A second column keeps the form still. The editor sets the row height even for a long list. */
  @media (min-width: 64rem) {
    .rhai-layout {
      display: grid;
      grid-auto-flow: column;
      grid-auto-columns: minmax(0, 1fr);
      gap: var(--space-3);
    }

    .script-textarea {
      min-height: 14rem;
    }

    .rhai-suggestions {
      contain: size;
      margin: var(--space-1) 0;
      max-height: none;
    }
  }

  /* On small screens the list takes its own row so controls stay clear regardless of text wrapping. */
  @media (max-width: 30rem) {
    .rhai-suggestions {
      margin-inline: calc(-1 * var(--space-8));
      max-height: min(20rem, 60vh);
    }
  }
</style>
