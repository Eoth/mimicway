<script>
  // A part of the rule form made of cards: the scenarios of the rule (ScenarioCards.svelte), its callbacks
  // (CallbackCards.svelte). Folded for a rule that has none, and loaded when opened; then the cards stay mounted, so
  // that folding loses nothing.
  import { untrack } from 'svelte';

  // `load()`: imports the component of the cards, which gets `usual`, the response of the rule as the form holds it.
  let { visible = true, init = [], load, title, help, usual = undefined, testid } = $props();

  let open = $state(untrack(() => init.length > 0));
  let cards = $state.raw(null);
  let editor = $state(null);
  $effect(() => {
    if (open) cards ??= load();
  });

  /** Of a rule that relays, the cards are out of sight: one that is not finished is left as it was. */
  export const getPayload = () => (editor && (visible || editor.isWhole()) ? editor.getPayload() : init);
  /** Why the cards cannot be saved, or null. */
  export const validate = () => editor?.validate() ?? null;
</script>

<!-- A field refused while folded: the browser can only say why on a field that is seen. -->
<details
  class="section"
  hidden={!visible}
  bind:open
  oninvalidcapture={(e) => (e.currentTarget.open = true)}
  data-testid={testid}
>
  <summary>{title}</summary>
  <p class="section-help">{help}</p>
  {#await cards then loaded}
    {#if loaded}<loaded.default bind:this={editor} {init} {usual} disabled={!visible} />{/if}
  {/await}
</details>

<style>
  summary {
    cursor: pointer;
    font-weight: var(--weight-strong);
  }
</style>
