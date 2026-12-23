<script lang="ts">
  import Dialog from './Dialog.svelte';
  import type { SelectionMode } from '../state/commander.svelte';

  let {
    mode,
    onsubmit,
    onclose,
  }: {
    mode: SelectionMode;
    onsubmit: (pattern: string) => void;
    onclose: () => void;
  } = $props();

  let pattern = $state('*.*');
  const title = $derived(
    mode === 'extend' ? 'Add to selection' : 'Remove from selection',
  );
</script>

<Dialog {title} {onclose} onsubmit={() => onsubmit(pattern)}>
  <label
    >Glob pattern<input
      bind:value={pattern}
      required
      autocomplete="off"
      spellcheck="false"
    /></label
  >
  <p class="hint">Example: *.exe (case-insensitive)</p>
  {#snippet actions()}
    <button type="button" onclick={onclose}>Cancel</button><button
      class="primary"
      type="submit">{title}</button
    >
  {/snippet}
</Dialog>
