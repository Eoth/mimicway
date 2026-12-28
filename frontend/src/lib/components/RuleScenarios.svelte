<script>
  // The other answers of a rule, each under the name a request asks for (src/server/scenarios.rs), in the form of the
  // rule. Folded for a rule that has none, and loaded when opened; then the cards stay mounted, so that folding loses
  // nothing.
  import { untrack } from 'svelte';
  import { t } from '../i18n.svelte.js';

  // `usual()`: the response of the rule as the form holds it.
  let { visible = true, init = [], usual } = $props();

  let open = $state(untrack(() => init.length > 0));
  let cards = $state.raw(null);
  let editor = $state(null);
  $effect(() => {
    if (open) cards ??= import('./ScenarioCards.svelte');
  });

  /** Of a rule that relays, the cards are out of sight: one that is not finished is left as it was. */
  export const getPayload = () => (editor && (visible || editor.isWhole()) ? editor.getPayload() : init);
  /** Why the scenarios cannot be saved, or null. */
  export const validate = () => editor?.validate() ?? null;
</script>

<!-- A field refused while folded: the browser can only say why on a field that is seen. -->
<details
  class="section"
  hidden={!visible}
  bind:open
  oninvalidcapture={(e) => (e.currentTarget.open = true)}
  data-testid="rule-form-scenarios"
>
  <summary>{t('Scenarios (optional)')}</summary>
  <p class="section-help">
    {t('Other answers of this rule, for the requests that ask for one by its name. Tests can each have their own.')}
  </p>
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
